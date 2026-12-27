//! Local workflow service v1.
pub mod bridge;
#[cfg(test)]
mod bridge_tests;
pub mod document;
#[cfg(test)]
mod document_tests;
pub mod fix;
#[cfg(test)]
mod fix_tests;
pub mod implementation;
#[cfg(test)]
mod implementation_tests;
pub mod kinds;
#[cfg(test)]
mod kinds_tests;
mod local;
#[cfg(test)]
mod local_tests;
pub mod nesting;
#[cfg(test)]
mod nesting_tests;
pub mod next;
#[cfg(test)]
mod next_tests;
pub mod optimization;
#[cfg(test)]
mod optimization_tests;
pub mod options;
#[cfg(test)]
mod options_tests;
pub mod patch;
mod planning;
#[cfg(test)]
mod planning_tests;
pub mod read;
pub mod review;
#[cfg(test)]
mod review_tests;
pub mod sidebar;
#[cfg(test)]
mod sidebar_tests;
pub mod step;
#[cfg(test)]
mod step_tests;
mod times;
pub use planning::*;
use serde::Deserialize;
use serde_json::Value;
use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet};

/// Whether a workflow session has room for its progress rail beside the
/// conversation, at this pane width.
pub fn rail_fits(width: f32, rem: f32) -> bool {
    width >= (30. + RAIL_REMS) * rem
}

/// Width of that rail, in rems.
pub const RAIL_REMS: f32 = 16.;

#[derive(Clone, Default, Deserialize, PartialEq, serde::Serialize)]
pub struct Revision {
    pub slug: String,
    pub version: u64,
    #[serde(skip_serializing)]
    pub builtin: bool,
}

pub fn available_slug(slug: &str, catalog: &[Revision]) -> bool {
    slug.len() <= 64
        && slug.as_bytes().first().is_some_and(u8::is_ascii_lowercase)
        && slug
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'_' | b'-'))
        && !catalog.iter().any(|r| r.slug == slug)
}

pub fn draft_text(mut definition: Value, builtin: bool) -> Option<String> {
    if !builtin {
        definition["version"] = definition["version"].as_u64()?.checked_add(1)?.into();
    }
    serde_json::to_string_pretty(&definition).ok()
}

pub fn dirty(initial: &str, current: &str) -> bool {
    initial != current
}

pub fn parse_draft(text: &str) -> Result<Value, (usize, usize)> {
    serde_json::from_str(text).map_err(|e| (e.line(), e.column()))
}

#[derive(Clone, Deserialize)]
pub struct Summary {
    pub node: Option<String>,
    pub id: String,
    pub goal: String,
    pub status: String,
    /// The workflow's name; older services do not send it.
    #[serde(default, deserialize_with = "optional_text")]
    pub template: Option<String>,
    /// The optimization run this run builds a change for.
    #[serde(default, rename = "parentRunId", deserialize_with = "optional_text")]
    pub parent_run_id: Option<String>,
    /// The folder of its repository; older services do not send it.
    #[serde(default, deserialize_with = "optional_text")]
    pub root: Option<String>,
}

/// The service names the folder each run works in.
pub fn names_roots(runs: &[Summary]) -> bool {
    runs.iter().any(|run| run.root.is_some())
}

/// The service names the parents of change runs.
pub fn names_parents(runs: &[Summary]) -> bool {
    runs.iter().any(|run| run.parent_run_id.is_some())
}

/// The service names the run it waits for by its ID, which tells a person
/// nothing: say the goal of the listed run instead.
pub fn name_runs(what: &str, runs: &[Summary]) -> String {
    runs.iter()
        .filter(|run| !run.id.is_empty())
        .fold(what.to_owned(), |said, run| {
            let goal = read::plain_title(&run.goal);
            said.replace(&run.id, &format!("\u{201c}{goal}\u{201d}"))
        })
}

impl Summary {
    /// The run that builds a change of an optimization run: it says so, or an
    /// older service gave it such a goal.
    fn builds_change(&self, parents_named: bool) -> bool {
        self.parent_run_id.is_some()
            || !parents_named
                && self.template.as_deref() == Some("Implementation")
                && optimization::built_change(&self.goal).is_some()
    }

    /// Waiting for the user: a run another run drives never is.
    fn waits(&self, parents_named: bool) -> bool {
        self.status == "waiting_approval" && !self.builds_change(parents_named)
    }
}

/// The run to show on opening: one that waits for the user, else the newest,
/// which the service lists first.
pub fn default_run(runs: &[Summary]) -> Option<&Summary> {
    let named = names_parents(runs);
    runs.iter()
        .find(|run| run.waits(named))
        .or_else(|| runs.iter().find(|run| !run.builds_change(named)))
        .or_else(|| runs.first())
}

/// Runs that wait for the user, paused ones, running ones, then the rest. The service's
/// order holds inside each group.
pub fn order_runs(runs: &mut [Summary]) {
    let named = names_parents(runs);
    runs.sort_by_key(|run| match run.status.as_str() {
        "waiting_approval" if run.waits(named) => 0,
        "waiting_approval" => 2,
        "paused" => 1,
        "running" => 2,
        _ => 3,
    });
    // Change runs sit under their optimization, in the same order.
    let at: BTreeMap<String, usize> = runs
        .iter()
        .enumerate()
        .map(|(i, run)| (run.id.clone(), i))
        .collect();
    let mut key: BTreeMap<String, (usize, bool)> = BTreeMap::new();
    for (i, run) in runs.iter().enumerate() {
        let owner = run.parent_run_id.as_ref().and_then(|id| at.get(id));
        key.insert(
            run.id.clone(),
            owner.map_or((i, false), |owner| (*owner, true)),
        );
    }
    runs.sort_by_key(|run| key[&run.id]);
}

#[derive(Clone, Deserialize)]
pub struct Param {
    pub key: String,
    pub label: String,
    pub description: Option<String>,
    pub default: Value,
    pub r#type: String,
}

#[derive(Clone, Default, Deserialize)]
pub struct Template {
    #[serde(default)]
    pub roles: Value,
    pub params: Option<Vec<Param>>,
    #[serde(default)]
    pub repository: Value,
    #[serde(default)]
    pub planning: bool,
    /// Set on the closed Implementation graph. Loose, so unknown shapes load.
    #[serde(default)]
    pub implementation: Value,
    /// The workflow's own name, when the service sends it.
    #[serde(default, deserialize_with = "optional_text")]
    pub name: Option<String>,
    /// Set on the closed benchmark optimization graph.
    #[serde(default)]
    pub optimization: Value,
    /// Set on draft reviews.
    #[serde(default)]
    pub review: Value,
    /// The revision's number, when the run's copy carries it.
    #[serde(default)]
    pub version: Value,
    pub entry: String,
    pub nodes: Vec<Node>,
    pub limits: Limits,
}

#[derive(Clone, Default, Deserialize)]
pub struct Limits {
    #[serde(rename = "maxAttemptsPerNode")]
    pub attempts: u64,
    #[serde(default, rename = "maxTransitions")]
    pub transitions: Option<u64>,
}

#[derive(Clone, Deserialize)]
pub struct Node {
    #[serde(default)]
    pub roles: Value,
    pub id: String,
    #[serde(default, deserialize_with = "optional_text")]
    pub input: Option<String>,
    #[serde(default, deserialize_with = "optional_text")]
    pub label: Option<String>,
    #[serde(default)]
    pub r#type: String,
    #[serde(default, deserialize_with = "optional_text")]
    pub body: Option<String>,
    #[serde(rename = "maxRounds")]
    pub max_rounds: Option<u64>,
    #[serde(default)]
    pub questions: Value,
    #[serde(default)]
    pub branches: Value,
    #[serde(default)]
    pub max: Value,
    #[serde(default, deserialize_with = "routes")]
    pub next: BTreeMap<String, String>,
    /// The artifact an agent's step writes.
    #[serde(default, deserialize_with = "optional_text")]
    pub output: Option<String>,
}

fn optional_text<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Option<String>, D::Error> {
    Ok(Value::deserialize(d)?.as_str().map(str::to_owned))
}

fn routes<'de, D: serde::Deserializer<'de>>(d: D) -> Result<BTreeMap<String, String>, D::Error> {
    Ok(match Value::deserialize(d)? {
        Value::String(exit) => BTreeMap::from([("skip".into(), exit)]),
        Value::Object(routes) => routes
            .into_iter()
            .filter_map(|(k, v)| Some((k, v.as_str()?.into())))
            .collect(),
        _ => BTreeMap::new(),
    })
}

/// A step's id as words: "diagram-second-pass" is "Diagram second pass".
pub fn step_words(id: &str) -> String {
    let words = id.replace(['-', '_'], " ");
    let mut letters = words.chars();
    letters.next().map_or_else(String::new, |first| {
        first.to_uppercase().chain(letters).collect()
    })
}

impl Node {
    /// The template's label, else the id as words.
    pub fn name(&self) -> Cow<'_, str> {
        match &self.label {
            Some(label) => label.into(),
            None => step_words(&self.id).into(),
        }
    }

    /// Where this step goes when it succeeds or is approved.
    fn ahead(&self) -> Option<&String> {
        self.body.as_ref().or_else(|| {
            [
                "success",
                "approved",
                "confirmed",
                "clean",
                "publish",
                "launch",
            ]
            .iter()
            .find_map(|key| self.next.get(*key))
        })
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Repository {
    pub root: String,
    pub branch: String,
    #[serde(default)]
    pub base: String,
    pub base_ref: Option<String>,
    pub head: String,
    pub common_dir: Option<String>,
}

impl Repository {
    pub fn other_common_dir(&self) -> Option<&str> {
        self.common_dir.as_deref().filter(|dir| {
            std::path::Path::new(dir) != std::path::Path::new(&self.root).join(".git")
        })
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Publication {
    pub host: String,
    pub repo: String,
    pub remote: String,
    pub branch: String,
    pub head: String,
    pub base: String,
    pub title: String,
    pub draft: bool,
    pub commits: u64,
    pub review: String,
    pub body_sha256: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Ticket {
    pub id: String,
    pub seq: u64,
    pub hash: String,
}

#[derive(Deserialize)]
pub struct Run {
    pub repository: Option<Repository>,
    #[serde(default)]
    pub rounds: BTreeMap<String, u64>,
    /// Steps taken so far, against the template's most.
    #[serde(default)]
    pub transitions: u64,
    pub goal: String,
    pub status: String,
    pub node: String,
    pub template: Template,
}

/// See [`Snapshot::after_retry`].
#[derive(Debug, PartialEq, Eq)]
pub enum AfterRetry {
    Wait,
    Continue,
    Forget,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Snapshot {
    /// Public state of an Implementation run, read field by field.
    #[serde(default)]
    pub implementation: Value,
    /// Public state of a benchmark optimization run, read field by field.
    #[serde(default)]
    pub optimization: Value,
    /// The service's clock, and when each step worked, both sent by
    /// `runs.get` alone. The clock moves at every read: it is no change.
    #[serde(default)]
    pub now: Value,
    #[serde(default)]
    pub times: Value,
    /// What the run waits for, and remote folders its checks left behind.
    /// Sent by `runs.get` alone, and changing without a new `seq`.
    #[serde(default)]
    pub waiting: Value,
    #[serde(default)]
    pub leftovers: Value,
    /// This service is known to name a change run's parent.
    #[serde(skip)]
    pub parents_named: bool,
    /// The pinned branch of a Local review.
    #[serde(default)]
    pub local_review: Value,
    /// The fix runs of a Local review, oldest first.
    #[serde(default)]
    pub fixes: Value,
    #[serde(default)]
    pub pull_request: Value,
    #[serde(default)]
    pub review: Value,
    #[serde(default)]
    pub posting: Value,
    pub progress: Option<String>,
    pub publication: Option<Publication>,
    pub publication_hash: Option<String>,
    pub publication_body: Option<String>,
    #[serde(default)]
    pub pushed: bool,
    #[serde(default)]
    pub structured: Value,
    #[serde(default)]
    pub questions: Vec<String>,
    #[serde(default)]
    pub history: Vec<Value>,
    #[serde(default)]
    pub notes: Vec<Value>,
    pub feedback: Option<String>,
    pub retry_reason: Option<String>,
    #[serde(default)]
    pub activity: BTreeMap<String, Value>,
    #[serde(default)]
    pub fanouts: BTreeMap<String, Value>,
    #[serde(default)]
    pub automatic: bool,
    #[serde(default)]
    pub pausing: bool,
    pub next_turns: Option<u64>,
    #[serde(default)]
    pub estimate: Value,
    pub id: String,
    pub seq: u64,
    pub run: Run,
    pub attempt: Option<String>,
    pub attempts: BTreeMap<String, u64>,
    pub artifacts: BTreeMap<String, String>,
    pub reason: Option<String>,
}

#[derive(Clone, Deserialize)]
pub struct Event {
    pub seq: u64,
    pub kind: String,
}

impl Template {
    pub fn topic_model(&self, gate: &Node, level: &str) -> Option<&str> {
        let next = gate.next.get("confirmed")?;
        let research = self.nodes.iter().find(|n| n.id == *next)?;
        let role = research.roles[level].as_str()?;
        self.roles[role]["model"].as_str()
    }

    pub fn needs_repository(&self) -> bool {
        self.repository == true || self.repository == "read"
    }

    pub fn phases(&self) -> impl Iterator<Item = &Node> {
        self.nodes.iter().filter(|node| !node.next.is_empty())
    }

    pub fn main_path(&self) -> Vec<Cow<'_, str>> {
        let path = self.path_from(&self.entry);
        path.into_iter().map(Node::name).collect()
    }

    /// The steps from `from`, while each one succeeds or is approved.
    fn path_from<'a>(&'a self, from: &'a str) -> Vec<&'a Node> {
        let mut path = Vec::new();
        let mut seen = BTreeSet::new();
        let mut at = from;
        while let Some(node) = self.phases().find(|n| n.id == at) {
            if !seen.insert(&node.id) {
                break;
            }
            path.push(node);
            let Some(next) = node.ahead() else {
                break;
            };
            at = next;
        }
        path
    }
}

impl Snapshot {
    /// Whether nothing works on the run until the person asks for its next step.
    pub fn awaits_step(&self) -> bool {
        let working = self.attempt.is_some()
            || self.automatic
            || self.pausing
            || self.running_agents() > 0
            || self.fanouts.values().any(|group| {
                list(&group["items"])
                    .iter()
                    .any(|job| job["status"] == "running")
            });
        self.run.status == "running"
            && !working
            && self
                .actions()
                .iter()
                .any(|action| matches!(*action, "runs.step" | "runs.continue"))
    }

    pub fn accepts(&self, incoming: &Self) -> bool {
        self.id == incoming.id && self.seq <= incoming.seq
    }

    pub fn ticket(&self) -> Option<Ticket> {
        let node = self.current()?;
        if self.run.status != "waiting_approval"
            || self.attempt.is_some()
            || node.r#type != "approval"
            || node.id != "open-pr"
            || node.next.get("publish")? != "publish"
            || self.publication.as_ref()?.host != "github.com"
        {
            return None;
        }
        self.publication_body.as_ref()?;
        Some(Ticket {
            id: self.id.clone(),
            seq: self.seq,
            hash: self.publication_hash.clone()?,
        })
    }

    pub fn pull_request(&self) -> Option<(u64, String)> {
        let p = self.publication.as_ref()?;
        let (owner, repo) = p.repo.split_once('/')?;
        if self.run.status != "completed"
            || p.host != "github.com"
            || [owner, repo].iter().any(|s| {
                matches!(*s, "" | "." | "..")
                    || !s
                        .bytes()
                        .all(|c| c.is_ascii_alphanumeric() || b"._-".contains(&c))
            })
        {
            return None;
        }
        let result: Value = serde_json::from_str(self.artifacts.get("publish")?).ok()?;
        let n = result["number"].as_u64()?;
        let url = format!("https://github.com/{}/pull/{n}", p.repo);
        (n > 0 && result["url"] == url).then_some((n, url))
    }

    pub fn waiting_label(&self) -> &'static str {
        if self.builds_change() {
            return "workflows.optChildWaiting";
        }
        if !self.optimization.is_null() {
            return self.optimization_waiting_label();
        }
        if !self.implementation.is_null() {
            return self.implementation_waiting_label();
        }
        match self.current().map(|n| n.r#type.as_str()) {
            _ if !self.questions.is_empty() => "workflows.waitAnswers",
            Some("items") => "workflows.waitTopics",
            _ if self.ticket().is_some() => "workflows.waitPublish",
            _ => "workflows.waitDecision",
        }
    }

    pub fn requires_note(&self) -> bool {
        self.takes_note()
            && self
                .current()
                .is_some_and(|n| n.next.contains_key("approved") || n.next.contains_key("publish"))
    }

    /// An approval that can be sent back with a note. Where nothing else can
    /// be approved there, the note is the person's choice.
    pub fn takes_note(&self) -> bool {
        self.spent_rework().is_none()
            && self
                .current()
                .is_some_and(|n| n.r#type == "approval" && n.next.contains_key("rework"))
    }

    /// How many tries the step that changes asked for here go back to had,
    /// once it has none left: no changes can be asked for then.
    pub fn spent_rework(&self) -> Option<u64> {
        let node = self.current()?;
        if !matches!(node.r#type.as_str(), "approval" | "") {
            return None;
        }
        let back = self.node(node.next.get("rework")?)?;
        let tried = self.attempts.get(&back.id).copied()?;
        let spent = tried >= self.run.template.limits.attempts;
        (matches!(back.r#type.as_str(), "agent" | "") && spent).then_some(tried)
    }

    /// Whether a reviewer that asks for changes leads to the current step.
    pub fn changes_were_requested(&self) -> bool {
        let mut nodes = self.run.template.nodes.iter();
        nodes.any(|n| n.next.get("changes_requested") == Some(&self.run.node))
    }

    pub fn actions(&self) -> Vec<&str> {
        // Only the optimization run that owns it may drive it.
        if self.builds_change() {
            return vec![];
        }
        // Both drive themselves: only pause, resume and cancel.
        if !self.implementation.is_null() || !self.optimization.is_null() {
            return self.implementation_actions();
        }
        let mut actions = Vec::new();
        let node = self.current();
        let kind = node.map_or("", |n| n.r#type.as_str());
        if self.reviewing()
            && let Some(actions) = self.review_actions(kind)
        {
            return actions;
        }
        if self.next_turns.is_some()
            && self.publication.is_none()
            && matches!(kind, "agent" | "fanout" | "items")
        {
            return self.planning_actions(kind);
        }
        match self.run.status.as_str() {
            "paused" if kind == "publish" && self.reason.is_some() && self.attempt.is_none() => {
                actions.push("runs.publish")
            }
            "running" if !matches!(kind, "agent" | "") => {}
            "running" | "waiting_approval" if self.attempt.is_none() => {
                if let Some(node) = self.current() {
                    if self.run.status == "waiting_approval" {
                        match kind {
                            "loop" => actions.extend(["continue", "skip"]),
                            "approval" | "" if node.next.contains_key("publish") => {
                                if self.ticket().is_some() {
                                    actions.push("publish");
                                    // Newer services take the text back.
                                    if node.next.contains_key("rework")
                                        && self.spent_rework().is_none()
                                    {
                                        actions.push("rework");
                                    }
                                }
                                if node.next.contains_key("rejected") {
                                    actions.push("rejected");
                                }
                            }
                            "approval" | "" => {
                                let spent = self.spent_rework().is_some();
                                actions.extend(node.next.keys().map(String::as_str).filter(|k| {
                                    matches!(*k, "approved" | "rejected" | "rework" | "cancel")
                                        && !(spent && *k == "rework")
                                }))
                            }
                            _ => {}
                        }
                    } else if self.attempts.get(&node.id).copied().unwrap_or(0)
                        < self.run.template.limits.attempts
                    {
                        // Going on alone stops where the person decides.
                        actions.extend(["runs.step", "runs.continue"]);
                    }
                }
                actions.push("runs.pause");
            }
            "paused" if self.reason.as_deref() == Some("operator pause") => {
                actions.push("runs.resume");
            }
            "paused"
                if self.next_turns.is_none()
                    && self.held_agent().is_some()
                    && self.spent_tries().is_none() =>
            {
                actions.push("runs.retry");
            }
            "running" | "waiting_approval" | "paused" => {}
            _ => return actions,
        }
        if !actions.contains(&"cancel") {
            actions.push("runs.cancel");
        }
        actions
    }

    /// The agent step a run is held at, where `runs.retry` takes it but for its
    /// tries. With `nextTurns` its own rules offer that.
    fn held_agent(&self) -> Option<&Node> {
        let most = self.run.template.limits.transitions;
        let held = self.run.status == "paused"
            && self
                .reason
                .as_deref()
                .is_some_and(|r| r != "operator pause")
            && self.attempt.is_none()
            && self.questions.is_empty()
            && most.is_none_or(|most| self.run.transitions < most);
        self.current()
            .filter(|node| held && matches!(node.r#type.as_str(), "" | "agent"))
    }

    /// How many tries such a step had, once it has none left.
    pub fn spent_tries(&self) -> Option<u64> {
        let tried = self.attempts.get(&self.held_agent()?.id).copied();
        tried.filter(|tried| *tried >= self.run.template.limits.attempts)
    }

    /// What is owed to a run whose step `node` the person had tried again:
    /// going on once it passed, and nothing where the run stopped, needs the
    /// person, or someone else took it on.
    pub fn after_retry(&self, node: &str) -> AfterRetry {
        if self.run.status != "running" || self.automatic || self.pausing {
            return AfterRetry::Forget;
        }
        if self.run.node == node {
            return AfterRetry::Wait;
        }
        if self.attempt.is_some() {
            AfterRetry::Forget
        } else if self.awaits_step() && self.actions().contains(&"runs.continue") {
            AfterRetry::Continue
        } else {
            AfterRetry::Wait
        }
    }

    pub fn current_phase(&self, node: &Node) -> bool {
        if self.run.node == node.id {
            return true;
        }
        if node.r#type != "loop" || !self.run.rounds.contains_key(&node.id) {
            return false;
        }
        // Match the service's loop region: do not cross the header or exit.
        let mut todo: Vec<_> = node.body.iter().collect();
        let mut seen = BTreeSet::new();
        while let Some(id) = todo.pop() {
            if id == &node.id || Some(id) == node.next.get("skip") || !seen.insert(id) {
                continue;
            }
            if id == &self.run.node {
                return true;
            }
            if let Some(step) = self.run.template.nodes.iter().find(|n| n.id == *id) {
                todo.extend(step.next.values().chain(&step.body));
            }
        }
        false
    }

    pub fn current(&self) -> Option<&Node> {
        self.run
            .template
            .nodes
            .iter()
            .find(|n| n.id == self.run.node)
    }

    fn node(&self, id: &str) -> Option<&Node> {
        self.run.template.nodes.iter().find(|n| n.id == id)
    }

    // Replay actual routes, not array positions: branches can skip nodes or loop.
    // Each event comes with the step that was current and the step that
    // answered it, a loop's body; `None` for one no route takes.
    fn replay<'a, 'e>(
        &'a self,
        events: &'e [Event],
    ) -> impl Iterator<Item = (Option<(&'a str, &'a str)>, &'e Event)> {
        let mut at = &self.run.template.entry;
        events
            .iter()
            .take_while(|e| e.seq <= self.seq)
            .map(move |event| {
                let taken = self.node(at).and_then(|n| {
                    // Entering a loop automatically starts its body unless exhausted.
                    if let Some(body) = &n.body
                        && event.kind != "skip"
                    {
                        if event.kind == "continue" {
                            return Some((body, at.as_str()));
                        }
                        let next = self.node(body)?.next.get(&event.kind)?;
                        return Some((next, body.as_str()));
                    }
                    if event.kind == "joined" && n.r#type == "fanout" {
                        let failed = self.fanouts.get(&n.id).is_some_and(|group| {
                            list(&group["items"])
                                .iter()
                                .any(|item| item["status"] == "failed")
                        });
                        let route = if failed { "degraded" } else { "success" };
                        return Some((n.next.get(route)?, at.as_str()));
                    }
                    let route = if event.kind == "pr-created" {
                        "success"
                    } else {
                        &event.kind
                    };
                    Some((n.next.get(route)?, at.as_str()))
                });
                let step = taken.map(|(next, step)| {
                    let was = at.as_str();
                    at = next;
                    (was, step)
                });
                (step, event)
            })
    }

    /// Each event in order: the step's name where one took it, and its kind.
    pub fn history_lines<'e>(&self, events: &'e [Event]) -> Vec<(Option<String>, &'e str)> {
        self.replay(events)
            .map(|(taken, event)| {
                let step = taken.and_then(|(_, step)| Some(literal(&self.node(step)?.name())));
                (step, event.kind.as_str())
            })
            .collect()
    }

    pub fn done(&self, events: &[Event]) -> BTreeSet<&str> {
        let mut done = BTreeSet::new();
        for (node, step) in self.replay(events).filter_map(|(taken, _)| taken) {
            done.insert(node);
            done.insert(step);
        }
        // Command receipts precede event replay. An attempted step that the
        // run has already left is complete, even during this gap.
        for step in self.run.template.phases() {
            if self.attempts.get(&step.id).is_some_and(|&n| n > 0) {
                done.insert(step.id.as_str());
            }
        }
        if self.review["batch"].as_u64().is_some_and(|n| n > 0) {
            done.insert("choose");
        }
        // A review only completes through its gate, by finishing or posting.
        if self.reviewing() && self.run.status == "completed" {
            done.insert("review");
        }
        done.remove(self.run.node.as_str());
        done
    }

    /// Whether every step of the run is an agent's or a person's: not one that
    /// plans, builds, reviews a branch, measures or publishes.
    pub fn of_agent_steps(&self) -> bool {
        !self.run.template.planning
            && self
                .run
                .template
                .phases()
                .all(|n| matches!(n.r#type.as_str(), "" | "agent" | "approval" | "loop"))
    }

    /// The result of such a run, and what was said of it: what the last agent
    /// step made or, when that step reviews, the text it read and its verdict.
    pub fn result(&self, events: &[Event]) -> Option<(&str, Option<&str>)> {
        let agent = |node: &&Node| matches!(node.r#type.as_str(), "" | "agent");
        let ran = self
            .replay(events)
            .filter_map(|(taken, _)| self.node(taken?.1))
            .filter(agent)
            .last()
            // The events may not be read yet.
            .or_else(|| {
                let tried = |n: &&Node| self.attempts.get(&n.id).is_some_and(|&n| n > 0);
                self.run
                    .template
                    .phases()
                    .filter(agent)
                    .filter(tried)
                    .last()
            })?;
        let made = |name: &Option<String>| {
            let found = self.artifacts.get_key_value(name.as_deref()?)?;
            Some(found.0.as_str())
        };
        let output = made(&ran.output);
        // Only a review stands behind what it read; a writer's text is its own.
        let read = ran.next.contains_key("changes_requested");
        match made(&ran.input).filter(|_| read || output.is_none()) {
            Some(input) => Some((input, output)),
            None => Some((output?, None)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_wait_names_the_run_it_waits_for_by_its_goal() {
        let runs: Vec<Summary> = serde_json::from_value(serde_json::json!([
            {"id":"94057d6f-23c7","goal":"Sum in one pass\nsecond line","status":"running"},
            {"id":"","goal":"No id","status":"running"}]))
        .unwrap();
        assert_eq!(
            name_runs(
                "waits: agent turn of run 94057d6f-23c7 runs there (and 3 more)",
                &runs
            ),
            "waits: agent turn of run \u{201c}Sum in one pass\u{201d} runs there (and 3 more)"
        );
        // A run that is not listed keeps what the service wrote.
        assert_eq!(name_runs("turn of run ffff", &runs), "turn of run ffff");
    }
    use serde_json::json;

    #[test]
    fn the_progress_rail_yields_to_the_conversation_in_a_narrow_pane() {
        // 30 rem of conversation and 16 rem of rail, at any interface size.
        for (width, rem, fits) in [
            (1200., 16., true),
            (736., 16., true),
            (735., 16., false),
            (400., 16., false),
            (900., 24., false),
            (1104., 24., true),
        ] {
            assert_eq!(rail_fits(width, rem), fits, "{width} at {rem}");
        }
    }

    #[test]
    fn fork_names_are_unique_lowercase_ascii_slugs() {
        let catalog = serde_json::from_value::<Vec<Revision>>(json!([
            {"slug":"taken","builtin":true,"version":1}
        ]))
        .unwrap();
        for slug in ["", "taken", "-a", "0a", "aB", "a b", "á", &"a".repeat(65)] {
            assert!(!available_slug(slug, &catalog), "{slug}");
        }
        for slug in ["a", "a_1-b", &"z".repeat(64)] {
            assert!(available_slug(slug, &catalog));
        }
        assert_eq!(json!(catalog[0]), json!({"slug":"taken","version":1}));
    }

    #[test]
    fn draft_round_trips_unknown_fields_and_tracks_unpublished_text() {
        let mut definition = json!({"version":4,"extra":[null,{"version":7,"name":"ñ"}]});
        let original = draft_text(definition.clone(), true).unwrap();
        assert_eq!(parse_draft(&original).unwrap(), definition);
        let draft = draft_text(definition.clone(), false).unwrap();
        definition["version"] = json!(5);
        assert_eq!(parse_draft(&draft).unwrap(), definition);
        assert!(draft.contains("\n  \"version\": 5"));
        assert!(!dirty(&draft, &draft));
        assert!(dirty(&draft, &original));
        assert!(dirty(&draft, "{"));
        assert_eq!(parse_draft("{\n  ?"), Err((2, 3)));
    }

    #[test]
    fn loop_path_and_decisions() {
        let mut s = snapshot();
        s.run.template.nodes = serde_json::from_value(json!([
            {"id":"draft","type":"loop","label":"Rounds","body":"review","next":"open-pr","maxRounds":2},
            {"id":"review","next":{"clean":"open-pr","findings":"draft"}},
            {"id":"open-pr","next":{"publish":"publish","rejected":"end"}},
            {"id":"publish","type":"publish","next":{"success":"end"}}
        ])).unwrap();
        s.run.node = "review".into();
        s.run.rounds.insert("draft".into(), 1);
        let header = &s.run.template.nodes[0];
        assert!(s.current_phase(header));
        s.run.node = "open-pr".into();
        assert!(!s.current_phase(header));
        s.run.node = "draft".into();
        assert_eq!(
            s.run.template.main_path(),
            ["Rounds", "Review", "Open pr", "Publish"]
        );
        assert_eq!(
            s.actions(),
            ["continue", "skip", "runs.pause", "runs.cancel"]
        );
    }

    #[test]
    fn publication_is_bound_to_gate_and_exact_github_url() {
        let mut s = snapshot();
        s.run.node = "open-pr".into();
        s.run.template.nodes = serde_json::from_value(json!([
            {"id":"open-pr","type":"approval","next":{"publish":"publish","rejected":"end"}},
            {"id":"publish","type":"publish","next":{"success":"end"}}
        ]))
        .unwrap();
        assert!(!s.actions().contains(&"publish"));
        s.publication = Some(serde_json::from_value(json!({
            "host":"github.com","repo":"a/b","branch":"topic","head":"abc","remote":"origin",
            "base":"main","commits":2,"review":"clean","draft":true,"title":"PR","bodySha256":"abc"
        })).unwrap());
        s.publication_body = Some("text".into());
        s.publication_hash = Some("first".into());
        let shown = s.ticket().unwrap();
        assert!(s.actions().contains(&"publish"));
        s.seq += 1;
        assert_ne!(s.ticket().unwrap(), shown);
        s.seq -= 1;
        s.publication_hash = Some("other".into());
        assert_ne!(s.ticket().unwrap(), shown);
        s.run.status = "paused".into();
        s.run.node = "publish".into();
        s.reason = Some("held".into());
        assert_eq!(s.actions(), ["runs.publish", "runs.cancel"]);
        assert!(s.ticket().is_none());
        s.run.status = "completed".into();
        for url in [
            "https://github.com/a/b/pull/9",
            "http://github.com/a/b/pull/9",
            "https://github.com/x/b/pull/9",
            "https://github.com/a/b/pull/10",
            "https://github.com/a/b/pull/9?",
        ] {
            s.artifacts
                .insert("publish".into(), json!({"number":9,"url":url}).to_string());
            assert_eq!(
                s.pull_request().is_some(),
                url == "https://github.com/a/b/pull/9"
            );
        }
    }

    #[test]
    fn a_step_without_a_label_is_named_by_its_id_in_words() {
        let node = |value| serde_json::from_value::<Node>(value).unwrap();
        for (id, name) in [
            ("clarify", "Clarify"),
            ("diagram-second-pass", "Diagram second pass"),
            ("write_the-tests", "Write the tests"),
            ("", ""),
        ] {
            assert_eq!(node(serde_json::json!({"id": id})).name(), name);
        }
        let labelled = serde_json::json!({"id":"open-pr","label":"open the-PR_now"});
        assert_eq!(node(labelled).name(), "open the-PR_now");
    }

    #[test]
    fn a_run_waits_for_the_next_step_only_while_nothing_works_on_it() {
        let run = |change: &dyn Fn(&mut serde_json::Value)| {
            let mut value = serde_json::json!({"id":"a","seq":3,"attempts":{},"artifacts":{},
                "nextTurns":1,"estimate":{"turns":3,"parallel":1},
                "run":{"goal":"g","status":"running","node":"draft","template":{
                    "entry":"draft","planning":true,"limits":{"maxAttemptsPerNode":3},"nodes":[
                    {"id":"draft","type":"agent","next":{"success":"end"}},{"id":"end"}]}}});
            change(&mut value);
            serde_json::from_value::<Snapshot>(value).unwrap()
        };
        assert!(run(&|_| {}).awaits_step());
        // A step offered alone, without a price to go on by itself.
        assert!(run(&|v| v["estimate"] = serde_json::Value::Null).awaits_step());
        let template = run(&|v| {
            v.as_object_mut().unwrap().remove("nextTurns");
        });
        assert!(template.awaits_step());
        for (what, value) in [
            ("an attempt", ("attempt", serde_json::json!("x"))),
            ("going on by itself", ("automatic", serde_json::json!(true))),
            ("pausing", ("pausing", serde_json::json!(true))),
            (
                "a task at work",
                (
                    "fanouts",
                    serde_json::json!({"draft":{"items":[{"status":"running"}]}}),
                ),
            ),
        ] {
            assert!(
                !run(&|v| v[value.0] = value.1.clone()).awaits_step(),
                "{what}"
            );
        }
        for status in ["paused", "waiting_approval", "completed"] {
            assert!(
                !run(&|v| v["run"]["status"] = serde_json::json!(status)).awaits_step(),
                "{status}"
            );
        }
    }

    #[test]
    fn only_show_nonstandard_common_directory() {
        let mut repo:Repository=serde_json::from_value(json!({"root":"/work","head":"a","branch":"topic","base":"main","commonDir":"/work/.git"})).unwrap();
        assert_eq!(repo.other_common_dir(), None);
        repo.common_dir = Some("/primary/.git".into());
        assert_eq!(repo.other_common_dir(), Some("/primary/.git"));
    }

    fn snapshot() -> Snapshot {
        serde_json::from_value(json!({
            "id":"a","seq":3,"attempts":{"draft":1},"artifacts":{"plan":"text"},
            "run":{"goal":"draft","status":"waiting_approval","node":"gate","template":{
                "entry":"draft","limits":{"maxAttemptsPerNode":2},"nodes":[
                    {"id":"draft","next":{"success":"gate"}},
                    {"id":"gate","input":"plan","next":{"cancel":"end","rework":"draft"}},
                    {"id":"end"}
                ]
            }}
        }))
        .unwrap()
    }

    #[test]
    fn a_review_path_goes_past_the_gate_that_launches_the_reviewers() {
        let t: Template = serde_json::from_value(serde_json::json!({"entry":"choose",
            "limits":{"maxAttemptsPerNode":1},"nodes":[
            {"id":"choose","type":"review-gate","next":{"launch":"reviewers"}},
            {"id":"reviewers","type":"fanout","next":{"success":"review"}},
            {"id":"review","type":"review-gate","next":{"choose":"choose","finish":"finish"}},
            {"id":"finish","type":"terminal"}]}))
        .unwrap();
        assert_eq!(t.main_path(), ["Choose", "Reviewers", "Review"]);
    }

    #[test]
    fn main_path_follows_success_and_approval_not_branch_or_node_order() {
        let mut t = snapshot().run.template;
        t.nodes = serde_json::from_value(json!([
            {"id":"end"}, {"id":"draft","next":{"success":"gate"}},
            {"id":"gate","next":{"approved":"implement","rejected":"end"}},
            {"id":"implement","next":{"success":"review"}},
            {"id":"fix","next":{"success":"review"}},
            {"id":"review","next":{"success":"end","changes_requested":"fix"}}
        ]))
        .unwrap();
        assert_eq!(t.main_path(), ["Draft", "Gate", "Implement", "Review"]);
        t.nodes = serde_json::from_value(json!([
            {"id":"draft","next":{"success":"measure"}},
            {"id":"measure","next":{"success":"optimize"}},
            {"id":"optimize","next":{"success":"end"}}, {"id":"end"}
        ]))
        .unwrap();
        assert_eq!(t.main_path(), ["Draft", "Measure", "Optimize"]);
        t.nodes[2].next.insert("success".into(), "measure".into());
        assert_eq!(t.main_path(), ["Draft", "Measure", "Optimize"]);
    }

    #[test]
    fn decisions_and_controls_follow_the_snapshot() {
        let mut s = snapshot();
        assert_eq!(s.actions(), ["cancel", "rework", "runs.pause"]);
        s.run.template.nodes[1].next.remove("cancel");
        assert_eq!(s.actions(), ["rework", "runs.pause", "runs.cancel"]);
        s.run.status = "running".into();
        s.run.node = "draft".into();
        assert_eq!(
            s.actions(),
            ["runs.step", "runs.continue", "runs.pause", "runs.cancel"]
        );
        s.attempt = Some("active".into());
        assert_eq!(s.actions(), ["runs.cancel"]);
        s.attempt = None;
        s.attempts.insert("draft".into(), 2);
        assert_eq!(s.actions(), ["runs.pause", "runs.cancel"]);
        s.run.status = "paused".into();
        assert_eq!(s.actions(), ["runs.cancel"]);
        s.reason = Some("operator pause".into());
        assert_eq!(s.actions(), ["runs.resume", "runs.cancel"]);
        s.run.status = "completed".into();
        assert!(s.actions().is_empty());
    }

    #[test]
    fn only_completed_transitions_count_and_rework_is_current() {
        let mut s = snapshot();
        let events: Vec<Event> = serde_json::from_value(json!([
            {"seq":3,"kind":"success"},{"seq":4,"kind":"rework"}
        ]))
        .unwrap();
        assert_eq!(s.done(&events), BTreeSet::from(["draft"]));
        s.seq = 4;
        s.run.node = "draft".into();
        assert_eq!(s.done(&events), BTreeSet::from(["gate"]));
    }

    #[test]
    fn reject_stale_or_unrelated_receipts() {
        let s = snapshot();
        let mut next = snapshot();
        next.seq = 2;
        assert!(!s.accepts(&next));
        next.seq = 4;
        assert!(s.accepts(&next));
        next.id = "b".into();
        assert!(!s.accepts(&next));
    }
}
