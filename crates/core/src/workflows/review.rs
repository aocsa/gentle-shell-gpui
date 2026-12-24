use super::*;
use serde_json::json;

pub fn valid_pull(raw: &str) -> bool {
    let parts = match raw.strip_prefix("https://github.com/") {
        Some(url) => url.split_once("/pull/"),
        None => raw.split_once('#'),
    };
    let Some((repo, number)) = parts else {
        return false;
    };
    let Some((owner, name)) = repo.split_once('/') else {
        return false;
    };
    !owner.is_empty()
        && owner.len() <= 39
        && !owner.starts_with('-')
        && !owner.ends_with('-')
        && owner
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || c == b'-')
        && name.len() <= 100
        && !name.trim_matches('.').is_empty()
        && !name.starts_with('-')
        && !name.to_ascii_lowercase().ends_with(".git")
        && name
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || b"._-".contains(&c))
        && !number.starts_with('0')
        && number.bytes().all(|c| c.is_ascii_digit())
        && number.parse::<i32>().is_ok()
}

pub fn safe_link(p: &Value, url: &str) -> bool {
    let base = format!(
        "https://github.com/{}/pull/{}",
        field(p, "repo"),
        p["number"]
    );
    if !valid_pull(&base) || p["url"] != base {
        return false;
    }
    url == base
        || url.strip_prefix(&base).is_some_and(|tail| {
            ["#pullrequestreview-", "#discussion_r"]
                .iter()
                .any(|prefix| {
                    tail.strip_prefix(prefix)
                        .is_some_and(|id| !id.is_empty() && id.bytes().all(|c| c.is_ascii_digit()))
                })
        })
}

pub fn selection(
    id: &str,
    reviewers: Vec<Value>,
    exclude: &BTreeSet<String>,
    sectioned: bool,
) -> Option<Value> {
    if reviewers.is_empty()
        || reviewers
            .iter()
            .any(|r| r["key"] == "custom" && field(r, "brief").trim().is_empty())
    {
        return None;
    }
    Some(json!({"id":id,"reviewers":reviewers,"exclude":exclude,"sectioned":sectioned}))
}

pub fn turns(pattern: &str, plan: &Value) -> Option<String> {
    Some(
        pattern
            .replace("{n}", &plan["turns"].as_u64()?.to_string())
            .replace("{m}", &plan["maxFollowing"].as_u64()?.to_string()),
    )
}

pub fn comments(rows: &Value, removed: bool) -> Vec<&Value> {
    let mut result: Vec<_> = list(rows)
        .iter()
        .filter(|c| {
            matches!(
                field(c, "state"),
                "draft" | "defended" | "challenged" | "posted"
            ) != removed
        })
        .collect();
    result.sort_by_key(|c| {
        (
            field(&c["placement"], "file"),
            c["placement"]["line"].as_u64(),
        )
    });
    result
}

pub fn conflict<'a>(original: &Value, rows: &'a Value) -> Option<&'a Value> {
    list(rows)
        .iter()
        .find(|c| c["id"] == original["id"] && c["revision"] != original["revision"])
}

pub fn excerpt(diff: &Value, c: &Value) -> Option<(String, Vec<(String, String)>)> {
    let p = &c["placement"];
    let end = p["line"].as_u64()?;
    let start = p["start_line"].as_u64().unwrap_or(end);
    let side = if p["side"] == "LEFT" { "old" } else { "new" };
    let file = list(diff).iter().find(|f| f["path"] == p["file"])?;
    for h in list(&file["hunks"]) {
        let lines = list(&h["lines"]);
        let Some(first) = lines.iter().position(|l| l[side] == start) else {
            continue;
        };
        let last = lines.iter().rposition(|l| l[side] == end)?;
        let before = lines
            .get(first..=last)?
            .iter()
            .filter(|l| l[side].is_number())
            .map(|l| field(l, "text"))
            .collect::<Vec<_>>()
            .join("\n");
        let mut changes = vec![];
        let mut body = field(c, "body").lines();
        while body.any(|l| l == "```suggestion") {
            let after = body
                .by_ref()
                .take_while(|l| *l != "```")
                .collect::<Vec<_>>()
                .join("\n");
            changes.push((before.clone(), after));
        }
        let context = lines[first.saturating_sub(3)..(last + 4).min(lines.len())]
            .iter()
            .map(|l| {
                let sign = match field(l, "kind") {
                    "added" => "+",
                    "removed" => "-",
                    _ => " ",
                };
                format!(
                    "{sign} {} {}",
                    l["new"].as_u64().or(l["old"].as_u64()).unwrap_or_default(),
                    field(l, "text")
                )
            })
            .collect::<Vec<_>>()
            .join("\n");
        return Some((context, changes));
    }
    None
}

impl Snapshot {
    pub fn gate(&self, name: &str) -> bool {
        self.run.template.repository == "pull-request"
            && self.run.status == "waiting_approval"
            && self
                .current()
                .is_some_and(|n| n.r#type == "review-gate" && n.id == name)
            && self.attempt.is_none()
            && self.posting.is_null()
    }

    pub fn post_ticket(&self, payload: &Value, event: &str) -> Option<Ticket> {
        let p = &self.pull_request;
        if !self.gate("review")
            || payload["event"] != event
            || !matches!(event, "COMMENT" | "APPROVE" | "REQUEST_CHANGES")
            || (event != "COMMENT" && p["ownPullRequest"] != false)
            || payload["viewer"] != p["viewer"]
            || payload["target"]["repo"] != p["repo"]
            || payload["target"]["number"] != p["number"]
            || !payload["body"]
                .as_str()?
                .contains(payload["marker"].as_str()?)
            || !payload["comments"].is_array()
        {
            return None;
        }
        Some(Ticket {
            id: self.id.clone(),
            seq: self.seq,
            hash: payload["hash"].as_str()?.to_owned(),
        })
    }

    pub(super) fn review_actions(&self, kind: &str) -> Option<Vec<&'static str>> {
        let paused = self.run.status == "paused";
        if !matches!(
            self.run.status.as_str(),
            "running" | "waiting_approval" | "paused"
        ) {
            return Some(vec![]);
        }
        let mut actions = vec![];
        if !self.posting.is_null() {
            if paused && self.attempt.is_none() {
                actions.push("review.reconcile");
            }
        } else if kind == "pull-request" {
            if self.attempt.is_none()
                && self.attempts.get(&self.run.node).copied().unwrap_or(0)
                    < self.run.template.limits.attempts
            {
                actions.push(if paused { "runs.retry" } else { "runs.step" });
            }
        } else if kind != "review-gate" {
            return None;
        }
        actions.push("runs.cancel");
        Some(actions)
    }
}
