use super::*;
use crate::profiles::{ModelChoice, THINKING_LEVELS};
use serde_json::json;

/// The kinds of code a reviewer reads, as the service names them and in the
/// order they are shown and sent.
pub const KINDS: [&str; 3] = ["production", "tests", "benchmark"];

/// What one kind holds of the files the reviewers get.
#[derive(Debug, PartialEq, Eq)]
pub struct Share {
    pub kind: &'static str,
    pub lines: u64,
    pub files: usize,
    /// Of all the changed lines; `None` when no line changed.
    pub percent: Option<u64>,
}

/// Whether `exclude` leaves a catalog file out: by its name or its old one,
/// or by a folder above either.
fn left_out(exclude: &BTreeSet<String>, file: &Value) -> bool {
    [field(file, "path"), field(file, "oldPath")]
        .into_iter()
        .filter(|name| !name.is_empty())
        .any(|name| exclude.contains(name) || covering(exclude, name).is_some())
}

/// The kinds of the catalog's `files` that `exclude` leaves in, each with its
/// lines and files. The percentages add up to 100.
pub fn in_scope(files: &Value, exclude: &BTreeSet<String>) -> Vec<Share> {
    let mut shares = KINDS.map(|kind| Share {
        kind,
        lines: 0,
        files: 0,
        percent: None,
    });
    for file in list(files) {
        let its = shares.iter_mut().find(|share| file["kind"] == share.kind);
        if let Some(share) = its.filter(|_| !left_out(exclude, file)) {
            share.files += 1;
            share.lines += file["lines"].as_u64().unwrap_or(0);
        }
    }
    let mut shares: Vec<Share> = shares.into_iter().filter(|s| s.files > 0).collect();
    let total: u64 = shares.iter().map(|share| share.lines).sum();
    if total == 0 {
        return shares;
    }
    // Largest remainder: what rounding down leaves over goes to the shares
    // that lost the most, the first of equals.
    for share in &mut shares {
        share.percent = Some(share.lines * 100 / total);
    }
    let given: u64 = shares.iter().filter_map(|share| share.percent).sum();
    let mut order: Vec<usize> = (0..shares.len()).collect();
    order.sort_by_key(|&i| std::cmp::Reverse(shares[i].lines * 100 % total));
    for i in order.into_iter().take((100 - given) as usize) {
        shares[i].percent = shares[i].percent.map(|percent| percent + 1);
    }
    shares
}

/// The `kinds` a reviewer is sent with, from the kinds in scope and those
/// taken from it; `None` while it reads every kind in scope. With none of its
/// own in scope it still says which it reads.
pub fn narrowed(scope: &[&str], off: &BTreeSet<&str>) -> Option<Vec<&'static str>> {
    if !scope.iter().any(|kind| off.contains(kind)) {
        return None;
    }
    let reads = |kind: &&str| !off.contains(*kind);
    let mut kinds: Vec<_> = KINDS
        .into_iter()
        .filter(|kind| scope.contains(kind) && reads(kind))
        .collect();
    if kinds.is_empty() {
        kinds = KINDS.into_iter().filter(reads).collect();
    }
    Some(kinds)
}

/// `effort` on a model that takes `supported`: itself, else the nearest lower
/// one it takes, else the lowest.
pub fn effort_taken<'a>(effort: &'a str, supported: &[&'static str]) -> &'a str {
    let Some(at) = THINKING_LEVELS.iter().position(|level| *level == effort) else {
        return effort;
    };
    if supported.contains(&effort) {
        return effort;
    }
    let lower = THINKING_LEVELS[..at]
        .iter()
        .rev()
        .find(|level| supported.contains(level));
    lower.or(supported.first()).copied().unwrap_or(effort)
}

/// What `models.list` answered, as the model menu lists models; `None` when
/// it is not a list. One whose name is not its provider's is left out.
pub fn listed_models(answer: &Value) -> Option<Vec<ModelChoice>> {
    let models = answer["models"].as_array()?.iter().filter_map(|model| {
        let provider = field(model, "provider");
        let id = field(model, "model")
            .strip_prefix(provider)?
            .strip_prefix('/')?;
        let efforts = list(&model["efforts"]);
        Some(ModelChoice {
            provider: provider.to_owned(),
            id: id.to_owned(),
            name: literal(field(model, "name")),
            thinking_levels: THINKING_LEVELS
                .into_iter()
                .filter(|level| efforts.iter().any(|effort| effort == level))
                .collect(),
        })
    });
    Some(models.collect())
}

/// The first link to a GitHub pull request in a text, without what follows its number.
pub fn pull_link(text: &str) -> Option<String> {
    text.split_whitespace().find_map(|word| {
        let link = &word[word.find("https://github.com/")?..];
        let (repo, rest) = link.split_once("/pull/")?;
        let number: String = rest.chars().take_while(char::is_ascii_digit).collect();
        let link = format!("{repo}/pull/{number}");
        valid_pull(&link).then_some(link)
    })
}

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

/// Says which exclusions the user named, when the catalog's proposals are sent
/// with them. Without it the service counts every exclusion as the user's.
pub fn with_user_exclude(mut params: Value, proposed: &Value, named: &BTreeSet<String>) -> Value {
    let proposed = list(proposed);
    let exclude = list(&params["exclude"]);
    if exclude.iter().any(|path| proposed.contains(path)) {
        let user = |path: &&Value| path.as_str().is_some_and(|p| named.contains(p));
        let user: Vec<Value> = exclude.iter().filter(user).cloned().collect();
        params["userExclude"] = user.into();
    }
    params
}

/// The excluded name above `path` that takes it along: a name excludes the file
/// and everything under it.
pub fn covering<'a>(exclude: &'a BTreeSet<String>, path: &str) -> Option<&'a str> {
    // Only the folders above it can, each written with or without its slash.
    path.match_indices('/').find_map(|(at, _)| {
        let slashed = &path[..=at];
        exclude
            .get(&path[..at])
            .or_else(|| exclude.get(slashed).filter(|_| slashed != path))
            .map(String::as_str)
    })
}

pub fn turn_keys(plan: &Value) -> (&'static str, &'static str) {
    if plan["turns"] == 1 {
        ("workflows.prTurn", "workflows.launchOne")
    } else {
        ("workflows.prTurns", "workflows.launch")
    }
}

pub fn section_files(section: &Value) -> String {
    list(&section["files"])
        .iter()
        .map(|f| {
            let path = literal(field(f, "path"));
            let ranges = list(&f["ranges"])
                .iter()
                .filter_map(Value::as_str)
                .map(literal)
                .collect::<Vec<_>>()
                .join(", ");
            if ranges.is_empty() {
                path
            } else {
                format!("{path} {ranges}")
            }
        })
        .collect::<Vec<_>>()
        .join(", ")
}

pub fn role_label(roles: &Value, key: &str) -> String {
    let label = field(&roles[key], "label");
    if label.is_empty() {
        return literal(key.trim_start_matches("reviewer_")).replace('_', " ");
    }
    literal(label.trim_start_matches("Reviewer: "))
}

pub fn location(p: &Value, one: &str, many: &str, removed: &str) -> String {
    let Some(end) = p["line"].as_u64() else {
        return String::new();
    };
    let start = p["start_line"].as_u64().unwrap_or(end);
    let place = if start == end {
        format!("{one} {end}")
    } else {
        format!("{many} {start}–{end}")
    };
    if p["side"] == "LEFT" {
        format!("{place} {removed}")
    } else {
        place
    }
}

#[derive(Debug, PartialEq)]
pub enum DraftPart {
    Text(String),
    Suggestion(String),
    /// An empty suggestion: the commented lines go.
    Deletion,
}

pub fn draft_parts(body: &str) -> Vec<DraftPart> {
    let mut parts = vec![];
    let mut lines = body.lines();
    let mut prose = vec![];
    while let Some(line) = lines.next() {
        if line != "```suggestion" {
            prose.push(line);
            continue;
        }
        let mut code = vec![];
        loop {
            match lines.next() {
                Some("```") => {
                    if !prose.is_empty() {
                        parts.push(DraftPart::Text(prose.join("\n")));
                        prose.clear();
                    }
                    // No line at all deletes; one blank line replaces.
                    parts.push(if code.is_empty() {
                        DraftPart::Deletion
                    } else {
                        DraftPart::Suggestion(code.join("\n"))
                    });
                    break;
                }
                Some(row) => code.push(row),
                None => {
                    prose.push(line);
                    prose.extend(code);
                    break;
                }
            }
        }
    }
    if !prose.is_empty() {
        parts.push(DraftPart::Text(prose.join("\n")));
    }
    parts
}

pub fn turns(pattern: &str, plan: &Value) -> Option<String> {
    Some(
        pattern
            .replace("{n}", &plan["turns"].as_u64()?.to_string())
            .replace("{m}", &plan["maxFollowing"].as_u64()?.to_string()),
    )
}

/// The drafts to show, worst first. Only the display: ids and the order the
/// service posts and reports them in stay its own.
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
        let severity = ["blocking", "major", "minor", "nit"]
            .iter()
            .position(|known| c["severity"] == *known)
            .unwrap_or(4);
        (
            severity,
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

/// The hunk holding a comment's range, with the range's first and last rows.
fn span<'a>(diff: &'a Value, c: &Value) -> Option<(&'a [Value], usize, usize)> {
    let p = &c["placement"];
    let end = p["line"].as_u64()?;
    let start = p["start_line"].as_u64().unwrap_or(end);
    let side = side(c);
    let file = list(diff).iter().find(|f| f["path"] == p["file"])?;
    for h in list(&file["hunks"]) {
        let lines = list(&h["lines"]);
        let Some(first) = lines.iter().position(|l| l[side] == start) else {
            continue;
        };
        let last = lines.iter().rposition(|l| l[side] == end)?;
        return (first <= last).then_some((lines, first, last));
    }
    None
}

fn side(c: &Value) -> &'static str {
    if c["placement"]["side"] == "LEFT" {
        "old"
    } else {
        "new"
    }
}

/// The lines a comment covers, when the diff holds them.
pub fn covered_lines(diff: &Value, c: &Value) -> Option<String> {
    let (lines, first, last) = span(diff, c)?;
    Some(
        lines[first..=last]
            .iter()
            .filter(|l| l[side(c)].is_number())
            .map(|l| field(l, "text"))
            .collect::<Vec<_>>()
            .join("\n"),
    )
}

pub fn excerpt(diff: &Value, c: &Value) -> Option<(String, Vec<(String, String)>)> {
    let (lines, first, last) = span(diff, c)?;
    let before = covered_lines(diff, c)?;
    let changes = draft_parts(field(c, "body"))
        .into_iter()
        .filter_map(|part| match part {
            DraftPart::Suggestion(after) => Some((before.clone(), after)),
            DraftPart::Text(_) | DraftPart::Deletion => None,
        })
        .collect();
    let context = lines[first.saturating_sub(3)..(last + 4).min(lines.len())]
        .iter()
        .map(|l| {
            let sign = match field(l, "kind") {
                "added" => "+",
                "removed" => "-",
                _ => " ",
            };
            format!(
                "{sign} {:>6} {}",
                l["new"].as_u64().or(l["old"].as_u64()).unwrap_or_default(),
                field(l, "text")
            )
        })
        .collect::<Vec<_>>()
        .join("\n");
    Some((context, changes))
}

impl Snapshot {
    pub fn skipped(&self, id: &str) -> bool {
        list(&self.review["skipped"])
            .iter()
            .filter_map(Value::as_str)
            .any(|row| row.split(':').next() == Some(id))
    }

    pub fn gate(&self, name: &str) -> bool {
        self.reviewing()
            && self.run.status == "waiting_approval"
            && self
                .current()
                .is_some_and(|n| n.r#type == "review-gate" && n.id == name)
            && self.attempt.is_none()
            && self.posting.is_null()
    }

    pub fn post_ticket(&self, payload: &Value, event: &str) -> Option<Ticket> {
        let p = &self.pull_request;
        if self.local()
            || !self.gate("review")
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
