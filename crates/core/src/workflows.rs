//! Local workflow service v1.
use serde::Deserialize;
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Deserialize, PartialEq, serde::Serialize)]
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

#[derive(Deserialize)]
pub struct Summary {
    pub id: String,
    pub goal: String,
    pub status: String,
}

#[derive(Deserialize)]
pub struct Template {
    pub entry: String,
    pub nodes: Vec<Node>,
    pub limits: Limits,
}

#[derive(Deserialize)]
pub struct Limits {
    #[serde(rename = "maxAttemptsPerNode")]
    pub attempts: u64,
}

#[derive(Deserialize)]
pub struct Node {
    pub id: String,
    pub input: Option<String>,
    #[serde(default)]
    pub next: BTreeMap<String, String>,
}

#[derive(Deserialize)]
pub struct Run {
    pub goal: String,
    pub status: String,
    pub node: String,
    pub template: Template,
}

#[derive(Deserialize)]
pub struct Snapshot {
    pub id: String,
    pub seq: u64,
    pub run: Run,
    pub attempt: Option<String>,
    pub attempts: BTreeMap<String, u64>,
    pub artifacts: BTreeMap<String, String>,
    pub reason: Option<String>,
}

#[derive(Deserialize)]
pub struct Event {
    pub seq: u64,
    pub kind: String,
}

impl Template {
    pub fn phases(&self) -> impl Iterator<Item = &Node> {
        self.nodes.iter().filter(|node| !node.next.is_empty())
    }

    pub fn main_path(&self) -> Vec<&str> {
        let mut path = Vec::new();
        let mut at = &self.entry;
        while let Some(node) = self.phases().find(|n| n.id == *at) {
            if path.contains(&node.id.as_str()) {
                break;
            }
            path.push(node.id.as_str());
            let Some(next) = node
                .next
                .get("success")
                .or_else(|| node.next.get("approved"))
            else {
                break;
            };
            at = next;
        }
        path
    }
}

impl Snapshot {
    pub fn accepts(&self, incoming: &Self) -> bool {
        self.id == incoming.id && self.seq <= incoming.seq
    }

    pub fn actions(&self) -> Vec<&str> {
        let mut actions = Vec::new();
        match self.run.status.as_str() {
            "running" | "waiting_approval" if self.attempt.is_none() => {
                if let Some(node) = self.current() {
                    if self.run.status == "waiting_approval" {
                        actions.extend(node.next.keys().map(String::as_str));
                    } else if self.attempts.get(&node.id).copied().unwrap_or(0)
                        < self.run.template.limits.attempts
                    {
                        actions.push("runs.step");
                    }
                }
                actions.push("runs.pause");
            }
            "paused" if self.reason.as_deref() == Some("operator pause") => {
                actions.push("runs.resume");
            }
            "running" | "waiting_approval" | "paused" => {}
            _ => return actions,
        }
        if !actions.contains(&"cancel") {
            actions.push("runs.cancel");
        }
        actions
    }

    pub fn current(&self) -> Option<&Node> {
        self.run
            .template
            .nodes
            .iter()
            .find(|n| n.id == self.run.node)
    }

    // Replay actual routes, not array positions: branches can skip nodes or loop.
    pub fn done(&self, events: &[Event]) -> BTreeSet<&str> {
        let mut done = BTreeSet::new();
        let mut at = &self.run.template.entry;
        for event in events.iter().take_while(|e| e.seq <= self.seq) {
            if let Some(next) = self
                .run
                .template
                .nodes
                .iter()
                .find(|n| n.id == *at)
                .and_then(|n| n.next.get(&event.kind))
            {
                done.insert(at.as_str());
                at = next;
            }
        }
        done.remove(self.run.node.as_str());
        done
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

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
        assert_eq!(t.main_path(), ["draft", "gate", "implement", "review"]);
        t.nodes = serde_json::from_value(json!([
            {"id":"draft","next":{"success":"measure"}},
            {"id":"measure","next":{"success":"optimize"}},
            {"id":"optimize","next":{"success":"end"}}, {"id":"end"}
        ]))
        .unwrap();
        assert_eq!(t.main_path(), ["draft", "measure", "optimize"]);
        t.nodes[2].next.insert("success".into(), "measure".into());
        assert_eq!(t.main_path(), ["draft", "measure", "optimize"]);
    }

    #[test]
    fn decisions_and_controls_follow_the_snapshot() {
        let mut s = snapshot();
        assert_eq!(s.actions(), ["cancel", "rework", "runs.pause"]);
        s.run.template.nodes[1].next.remove("cancel");
        assert_eq!(s.actions(), ["rework", "runs.pause", "runs.cancel"]);
        s.run.status = "running".into();
        s.run.node = "draft".into();
        assert_eq!(s.actions(), ["runs.step", "runs.pause", "runs.cancel"]);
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
