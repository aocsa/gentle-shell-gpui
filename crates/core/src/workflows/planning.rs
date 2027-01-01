use super::document::holds_nothing;
use super::*;

pub fn literal(s: &str) -> String {
    s.replace(
        |c: char| {
            (c.is_control() && !matches!(c, '\n' | '\t'))
                || matches!(c, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
        },
        "�",
    )
}

pub fn complete(values: &[String], count: usize) -> bool {
    values.len() == count
        && count > 0
        && values
            .iter()
            .all(|v| !v.trim().is_empty() && v.encode_utf16().count() <= 4096)
}

pub fn valid_topics(names: &[String], max: usize) -> bool {
    let mut seen = BTreeSet::new();
    (1..=max).contains(&names.len())
        && names.iter().all(|n| {
            !n.trim().is_empty() && n.encode_utf16().count() <= 256 && seen.insert(n.trim())
        })
}

pub fn activity(calls: &Value) -> Option<(&str, &str, usize, usize)> {
    let calls = calls.as_array()?.iter().flat_map(list);
    let count = |name: &str| calls.clone().filter(|v| v["name"] == name).count();
    let last = calls.clone().next_back()?;
    Some((
        field(last, "name"),
        field(last, "path"),
        count("repo_read"),
        count("repo_search"),
    ))
}

/// The latest reads, listings and searches agents reported, newest first: the
/// call, and the pattern or path it names.
pub fn recent_calls(calls: &Value, max: usize) -> Vec<(&str, &str)> {
    list(calls)
        .iter()
        .flat_map(list)
        .rev()
        .filter(|call| !field(call, "name").is_empty())
        .take(max)
        .map(|call| {
            let what = ["pattern", "query", "path"]
                .into_iter()
                .map(|key| field(call, key))
                .find(|what| !what.is_empty())
                .unwrap_or_default();
            (field(call, "name"), what)
        })
        .collect()
}

pub fn list(v: &Value) -> &[Value] {
    v.as_array().map_or(&[], Vec::as_slice)
}

pub fn field<'a>(v: &'a Value, key: &str) -> &'a str {
    v[key].as_str().unwrap_or_default()
}

impl Snapshot {
    pub(super) fn planning_actions(&self, kind: &str) -> Vec<&'static str> {
        let mut result = vec![];
        let ready =
            self.next_turns.unwrap_or_default() > 0 && kind != "items" && self.questions.is_empty();
        let idle = self.attempt.is_none() && !self.automatic && !self.pausing;
        match self.run.status.as_str() {
            "running" | "waiting_approval" => {
                if idle && self.run.status == "waiting_approval" {
                    if !self.questions.is_empty() {
                        result.push("answers.submit");
                    } else if kind == "items" {
                        result.extend(["confirmed", "rejected"]);
                    }
                } else if idle && ready {
                    if self.estimate().is_some() {
                        result.push("runs.continue");
                    }
                    result.push("runs.step");
                }
                if !self.pausing
                    && (self.attempt.is_none()
                        || self.automatic
                        || kind == "fanout"
                        || !self.activity.is_empty())
                {
                    result.push("runs.pause");
                }
            }
            "paused" if idle && self.reason.as_deref() == Some("operator pause") => {
                result.push("runs.resume")
            }
            "paused" => {
                if ready
                    && idle
                    && self.reason.is_some()
                    && self.attempts.get(&self.run.node).copied().unwrap_or(0)
                        < self.run.template.limits.attempts
                {
                    result.push("runs.retry");
                }
            }
            _ => return result,
        }
        result.push("runs.cancel");
        result
    }

    pub fn estimate(&self) -> Option<(u64, u64)> {
        Some((
            self.estimate["turns"].as_u64()?,
            self.estimate["parallel"].as_u64()?,
        ))
    }

    pub fn sections(&self) -> &[Value] {
        list(&self.structured["proposal"]["sections"])
    }

    // Match planningFiles, retaining original bytes for export, not display text.
    pub fn planning_files(&self) -> Option<BTreeMap<String, String>> {
        let mut request = format!("# Task statement\n\n{}\n", self.run.goal);
        for (i, pair) in self.history.iter().enumerate() {
            let n = i + 1;
            request.push_str(&format!(
                "\n### {n}. Asked\n\n{}\n\n### {n}. Answered\n\n{}\n",
                field(pair, "question"),
                field(pair, "answer")
            ));
        }
        let mut files = BTreeMap::from([("request.md".into(), request)]);
        if let Some(a) = self.artifacts.get("architecture") {
            files.insert("architecture.md".into(), a.clone());
        }
        let mut diagrams = vec![];
        for (group, jobs) in &self.fanouts {
            for job in list(&jobs["items"])
                .iter()
                .filter(|j| j["status"] == "done")
            {
                let body = field(job, "artifact");
                match group.as_str() {
                    "research" => {
                        files.insert(format!("research/{}.md", field(job, "slug")), body.into());
                    }
                    "design" if job["role"] == "api_designer" => {
                        files.insert("api.md".into(), body.into());
                    }
                    "design" => diagrams.push(body),
                    _ => {}
                }
            }
        }
        if let Some(extra) = self.artifacts.get("additional") {
            diagrams.push(extra);
        }
        for batch in diagrams {
            let map: BTreeMap<String, String> = serde_json::from_str(batch).ok()?;
            for (key, body) in map {
                let name = key.strip_prefix(".ai-helper/planning/diagrams/")?;
                files.insert(format!("diagrams/{name}"), body);
            }
        }
        Some(files)
    }

    /// Where the artifact `name` of a Planning run is read, given its
    /// [`Self::planning_files`].
    pub fn planning_read(&self, name: &str, files: &BTreeMap<String, String>) -> Read {
        let Some(body) = self.artifacts.get(name).filter(|body| !holds_nothing(body)) else {
            return Read::Nowhere;
        };
        if files.contains_key(name) || files.contains_key(&format!("{name}.md")) {
            return Read::Itself;
        }
        // The proposal's sections say it, and are listed for themselves.
        if name == "proposal" && !self.sections().is_empty() {
            return Read::Nowhere;
        }
        // Diagrams the proposal already draws.
        let drawn = |(key, body): (&String, &String)| {
            let name = key.strip_prefix(".ai-helper/planning/diagrams/");
            name.is_some_and(|name| files.get(&format!("diagrams/{name}")) == Some(body))
        };
        if let Ok(map) = serde_json::from_str::<BTreeMap<String, String>>(body)
            && !map.is_empty()
            && map.iter().all(drawn)
        {
            return Read::Diagrams;
        }
        // The files its step wrote.
        let written = |(file, body): &(&String, &String)| {
            *file != "request.md" && !holds_nothing(body) && self.output_step(file) == Some(name)
        };
        match files.iter().find(written) {
            Some((file, _)) => Read::File(file.clone()),
            None => Read::Itself,
        }
    }

    pub fn export(&self) -> Option<BTreeMap<String, String>> {
        if !self.run.template.planning || self.sections().is_empty() {
            return None;
        }
        let mut files = self.planning_files()?;
        let sections = self.structured["proposal"]["files"].as_object()?;
        if sections.is_empty() {
            return None;
        }
        for (key, body) in sections {
            let name = key.strip_prefix(".ai-helper/planning/proposal/sections/")?;
            files.insert(format!("proposal/sections/{name}"), body.as_str()?.into());
        }
        files.keys().all(|p| export_path(p)).then_some(files)
    }
}

/// Where a Planning artifact is read.
#[derive(Debug, PartialEq)]
pub enum Read {
    /// As an output of its own name.
    Itself,
    /// In a file its step wrote.
    File(String),
    /// With the diagrams of the proposal.
    Diagrams,
    /// Nowhere, or only as what another result already is.
    Nowhere,
}

pub fn export_path(path: &str) -> bool {
    let slug = |s: &str| {
        !s.is_empty()
            && s.bytes()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'-')
    };
    let numbered = |s: &str| {
        s.as_bytes()
            .get(..2)
            .is_some_and(|n| n.iter().all(u8::is_ascii_digit))
            && s.get(2..)
                .and_then(|s| s.strip_prefix('-'))
                .is_some_and(slug)
    };
    match path.rsplit_once('/') {
        None => matches!(
            path,
            "architecture.md" | "api.md" | "request.md" | "review.md"
        ),
        Some(("research", name)) => name.strip_suffix(".md").is_some_and(slug),
        Some(("diagrams", name)) => name.strip_suffix(".json").is_some_and(numbered),
        Some(("proposal/sections", name)) => name.strip_suffix(".md").is_some_and(numbered),
        _ => false,
    }
}
