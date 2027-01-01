//! Implementation runs: what may be approved, and what the public snapshot says.
//! The snapshot is read field by field, so a newer service degrades safely.
use super::*;
use serde_json::json;

#[derive(Debug, PartialEq)]
pub enum TaskState {
    NotStarted,
    Implementing,
    WritingTests,
    WaitingImplement,
    WaitingTests,
    Done,
    Merged,
    /// A step this app does not know, as sent; empty when nothing was sent.
    Other(String),
}

#[derive(Debug, PartialEq)]
pub struct Question {
    pub id: String,
    pub kind: String,
    pub reason: String,
}

/// JavaScript counts UTF-16 units, as the service's limits do.
fn length(text: &str) -> usize {
    text.encode_utf16().count()
}

/// One `/bin/sh` line per nonblank line.
pub fn commands(text: &str) -> Vec<Value> {
    text.lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .map(|line| json!({"command":line}))
        .collect()
}

/// The check and setup lines, or `None` while the service would refuse them.
pub(super) fn command_lists(checks: &str, setup: &str) -> Option<(Vec<Value>, Vec<Value>)> {
    let (checks, setup) = (commands(checks), commands(setup));
    let fits = |command: &Value| {
        let line = field(command, "command");
        length(line) <= 8192 && !line.contains('\0')
    };
    let usable = !checks.is_empty()
        && checks.len() + setup.len() <= 32
        && checks.iter().chain(&setup).all(fits);
    usable.then_some((checks, setup))
}

/// Adds the optional parts of `implementation.create`.
pub(super) fn with_options(
    mut params: Value,
    setup: Vec<Value>,
    template: Option<(&str, u64)>,
) -> Value {
    if !setup.is_empty() {
        params["setup"] = Value::Array(setup);
    }
    if let Some((slug, version)) = template {
        params["template"] = slug.into();
        params["version"] = version.into();
    }
    params
}

/// `implementation.create` without its request key, or `None` while the service
/// would refuse it. `template` is an imported revision; else the built-in graph.
pub fn create_params(
    goal: &str,
    repository: &str,
    checks: &str,
    setup: &str,
    planning: Option<&str>,
    template: Option<(&str, u64)>,
) -> Option<Value> {
    let (checks, setup) = command_lists(checks, setup)?;
    if goal.trim().is_empty()
        || length(goal) > 32_768
        || !std::path::Path::new(repository).is_absolute()
    {
        return None;
    }
    let mut params = json!({"goal":goal,"repository":repository,"checks":checks});
    if let Some(planning) = planning {
        params["planning"] = planning.into();
    }
    Some(with_options(params, setup, template))
}

/// Text the service accepts as send-back comments or retry feedback.
pub fn valid_feedback(text: &str) -> bool {
    !text.trim().is_empty()
        && length(text) <= 4096
        && !text.chars().any(|c| {
            (c.is_control() && !matches!(c, '\n' | '\t'))
                || matches!(c, '\u{2028}' | '\u{2029}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}' | '\u{200e}' | '\u{200f}' | '\u{061c}')
        })
}

/// A check passes with exit code 0 and an explicit "not stopped".
pub fn passed(result: &Value) -> bool {
    result["code"].as_u64() == Some(0) && result.get("stopped") == Some(&Value::Null)
}

impl Snapshot {
    /// The offer on screen, identified by its commit and checks.
    pub fn offer(&self) -> Option<Ticket> {
        let offer = &self.implementation["offer"];
        let (commit, checks) = (field(offer, "commit"), field(offer, "checks"));
        if self.run.status != "waiting_approval"
            || self.implementation["status"] != "awaiting_approval"
            || !matches!(commit.len(), 40 | 64)
            || !commit.bytes().all(|c| c.is_ascii_hexdigit())
            || checks.is_empty()
        {
            return None;
        }
        Some(Ticket {
            id: self.id.clone(),
            seq: self.seq,
            hash: format!("{commit} {checks}"),
        })
    }

    /// The offer, only while every command of the run is shown to have passed.
    pub fn approvable(&self) -> Option<Ticket> {
        let offer = &self.implementation["offer"];
        let commands = list(&self.implementation["commands"]);
        if !commands.iter().any(|c| c["setup"] != true)
            || commands.iter().any(|c| field(c, "name").is_empty())
            || !self.missing_checks().is_empty()
            || !list(&offer["results"]).iter().all(passed)
            || !offer["omits"].is_array()
        {
            return None;
        }
        self.offer()
    }

    /// Commands of the run without a result in the offer.
    pub fn missing_checks(&self) -> Vec<String> {
        let results = list(&self.implementation["offer"]["results"]);
        list(&self.implementation["commands"])
            .iter()
            .map(|c| field(c, "name"))
            .filter(|name| !results.iter().any(|r| r["name"] == *name))
            .map(str::to_owned)
            .collect()
    }

    pub fn question(&self) -> Option<Question> {
        let question = &self.implementation["question"];
        let id = field(question, "id");
        (self.run.status == "waiting_approval" && !id.is_empty()).then(|| Question {
            id: id.into(),
            kind: field(question, "kind").into(),
            reason: field(question, "reason").into(),
        })
    }

    pub fn task_state(&self, id: &str) -> TaskState {
        let i = &self.implementation;
        let Some(unit) = list(&i["units"]).iter().find(|u| u["task"] == id) else {
            return match i["pending"].as_array() {
                Some(pending) if pending.iter().any(|p| p == id) => TaskState::NotStarted,
                Some(_) => TaskState::Merged,
                None => TaskState::Other(String::new()),
            };
        };
        let running = list(&i["agents"]).iter().any(|a| a["task"] == id);
        match (field(unit, "step"), running) {
            ("done", _) => TaskState::Done,
            ("implement", true) => TaskState::Implementing,
            ("implement", false) => TaskState::WaitingImplement,
            ("write_tests", true) => TaskState::WritingTests,
            ("write_tests", false) => TaskState::WaitingTests,
            (step, _) => TaskState::Other(step.into()),
        }
    }

    pub fn running_agents(&self) -> usize {
        list(&self.implementation["agents"])
            .iter()
            .filter(|a| {
                matches!(
                    field(a, "type"),
                    "breakdown" | "implement" | "write_tests" | "review"
                )
            })
            .count()
    }

    pub fn command_line(&self, name: &str) -> String {
        let Some(command) = list(&self.implementation["commands"])
            .iter()
            .find(|c| c["name"] == name)
        else {
            return String::new();
        };
        match command["command"].as_str() {
            Some(line) => line.into(),
            None => list(&command["argv"])
                .iter()
                .filter_map(Value::as_str)
                .collect::<Vec<_>>()
                .join(" "),
        }
    }

    /// Commits the offer does not contain, each with its phase if it was
    /// approved work. `None` when the service did not say.
    pub fn left_out(&self) -> Option<Vec<(String, Option<String>)>> {
        let approvals = list(&self.implementation["approvals"]);
        self.implementation["offer"]["omits"]
            .as_array()?
            .iter()
            .map(|commit| {
                let approved = approvals.iter().find(|a| a["commit"] == *commit);
                Some((
                    commit.as_str()?.to_owned(),
                    approved.map(|a| field(a, "phase").to_owned()),
                ))
            })
            .collect()
    }

    /// New files of this phase that were not merged, as (path, task, ignored),
    /// and whether the service's bounded reports may have cut the list.
    pub fn unmerged_files(&self) -> (Vec<(String, String, bool)>, bool) {
        let merges = list(&self.implementation["merges"]);
        let mut files = Vec::new();
        let mut cut = merges.len() >= 10;
        for merge in merges {
            for (key, ignored) in [("outOfScope", false), ("ignored", true)] {
                let entries = list(&merge[key]);
                cut |= entries.len() >= 200;
                for entry in entries {
                    let file = (
                        field(entry, "path").to_owned(),
                        field(entry, "task").to_owned(),
                        ignored,
                    );
                    if !files.contains(&file) {
                        files.push(file);
                    }
                }
            }
        }
        (files, cut)
    }

    /// Reviewers that reported nothing, by name.
    pub fn clean_reviewers(&self) -> Vec<&str> {
        let mut clean: Vec<&str> = self.implementation["reviews"]
            .as_object()
            .into_iter()
            .flatten()
            .filter(|(_, findings)| findings.as_array().is_some_and(Vec::is_empty))
            .map(|(reviewer, _)| reviewer.as_str())
            .collect();
        clean.sort_unstable();
        clean
    }

    /// A Planning run that an Implementation run can build.
    pub fn finished_planning(&self) -> bool {
        self.run.status == "completed"
            && self.run.template.planning
            && self.structured["proposal"].is_object()
    }

    pub(super) fn implementation_actions(&self) -> Vec<&'static str> {
        match self.run.status.as_str() {
            "running" | "waiting_approval" => vec!["runs.pause", "runs.cancel"],
            "paused" => vec!["runs.resume", "runs.cancel"],
            _ => vec![],
        }
    }

    pub(super) fn implementation_waiting_label(&self) -> &'static str {
        if self.question().is_some() {
            "workflows.implAsking"
        } else if self.offer().is_some() {
            "workflows.implWaitApproval"
        } else {
            "workflows.waitDecision"
        }
    }
}
