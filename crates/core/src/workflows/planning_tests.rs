use super::*;
use serde_json::json;

#[test]
fn joined_steps_done_until_proposal_is_revised() {
    let mut s = run();
    let path = [
        "clarify",
        "topics-confirm",
        "research",
        "architect",
        "design",
        "diagram-second-pass",
        "proposal",
        "accept",
    ];
    s.run.template.entry = "clarify".into();
    s.run.node = "accept".into();
    s.run.template.nodes = path
        .windows(2)
        .map(|pair| {
            let kind = match pair[0] {
                "research" | "design" => "fanout",
                "topics-confirm" => "items",
                _ => "agent",
            };
            let route = if kind == "items" {
                "confirmed"
            } else {
                "success"
            };
            serde_json::from_value(json!({"id":pair[0],"type":kind,"next":{(route):pair[1]}}))
                .unwrap()
        })
        .collect();
    s.run.template.nodes.push(
        serde_json::from_value(
            json!({"id":"accept","type":"approval","next":{"rework":"proposal"}}),
        )
        .unwrap(),
    );
    let kinds = "created continue-run questions answered continue-run success confirmed continue-run item-start item-start item-end item-end joined started success started item-start item-start item-end item-end joined started success started success rework";
    let events: Vec<_> = kinds
        .split_whitespace()
        .enumerate()
        .map(|(i, k)| Event {
            seq: i as u64 + 1,
            kind: k.into(),
        })
        .collect();
    s.seq = 25;
    assert_eq!(s.done(&events), path[..7].iter().copied().collect());
    s.seq += 1;
    s.run.node = "proposal".into();
    assert!(!s.done(&events).contains("proposal"));
    assert!(s.done(&events).contains("accept"));

    // A degraded design skips the second diagram pass.
    s.run.template.nodes[4]
        .next
        .insert("degraded".into(), "proposal".into());
    s.fanouts.insert(
        "design".into(),
        json!({"items":[{"status":"done"},{"status":"failed"}]}),
    );
    s.run.node = "accept".into();
    s.seq = 23;
    let done = s.done(&events);
    assert!(done.contains("proposal"));
    assert!(!done.contains("diagram-second-pass"));
}

fn run() -> Snapshot {
    serde_json::from_value(json!({
        "id":"x","seq":2,"attempts":{},"artifacts":{},"nextTurns":2,
        "estimate":{"turns":5,"parallel":2},
        "run":{"goal":"plan","node":"research","status":"running",
        "repository":{"root":"/src","head":"abc","branch":""},
        "template":{"entry":"research","repository":"read","planning":true,
        "limits":{"maxAttemptsPerNode":2},"nodes":[
            {"id":"research","type":"fanout","input":"topics","next":{"success":"design"}},
            {"id":"design","type":"fanout","branches":[{"output":"api"}]},
            {"id":"future","type":"new","input":{},"next":true}
        ]}}
    }))
    .unwrap()
}

#[test]
fn read_repository_and_parallel_controls() {
    let mut s = run();
    assert_eq!(
        s.actions(),
        ["runs.continue", "runs.step", "runs.pause", "runs.cancel"]
    );
    s.run.status = "paused".into();
    s.reason = Some("timeout".into());
    assert_eq!(s.actions(), ["runs.retry", "runs.cancel"]);
    s.run.node = "future".into();
    assert_eq!(s.actions(), ["runs.cancel"]);
}

#[test]
fn planning_validation_activity_and_export() {
    let mut s = run();
    assert_eq!(s.estimate(), Some((5, 2)));
    assert!(!complete(&["yes".into(), " ".into()], 2));
    assert!(complete(&["yes\nnow".into()], 1));
    assert!(!valid_topics(&[" API ".into(), "API".into()], 4));
    assert!(!valid_topics(&["  ".into()], 4));
    assert!(!valid_topics(&["x".into(), "y".into()], 1));
    assert!(valid_topics(&["x,y".into()], 1));
    let calls = json!([[{"name":"repo_search"},{"name":"repo_read","path":"a"}]]);
    assert_eq!(activity(&calls), Some(("repo_read", "a", 1, 1)));
    assert_eq!(literal("a\u{1b}\u{202e}b"), "a��b");
    let path = ".ai-helper/planning/proposal/sections/01-plan.md";
    s.structured = json!({"proposal":{"sections":[{"path":path}],"files":{(path):"body"}}});
    s.artifacts.insert("architecture".into(), "design".into());
    s.history
        .push(json!({"question":"Why?", "answer":"Because"}));
    let graphs = json!({".ai-helper/planning/diagrams/01-map.json":"{}"});
    s.fanouts.insert(
        "design".into(),
        json!({"items":[
            {"status":"done","role":"diagram","artifact":graphs.to_string()},
            {"status":"done","role":"api_designer","artifact":"api"}
        ]}),
    );
    s.fanouts.insert(
        "research".into(),
        json!({"items":[
            {"status":"done","slug":"first","artifact":"notes"},
            {"status":"failed","slug":"second"}
        ]}),
    );
    let files = s.export().unwrap();
    assert_eq!(files.len(), 6);
    assert_eq!(files["diagrams/01-map.json"], "{}");
    assert_eq!(files["architecture.md"], "design");
    assert_eq!(files["api.md"], "api");
    assert_eq!(files["research/first.md"], "notes");
    assert_eq!(files["proposal/sections/01-plan.md"], "body");
    assert_eq!(
        files["request.md"],
        "# Task statement\n\nplan\n\n### 1. Asked\n\nWhy?\n\n### 1. Answered\n\nBecause\n"
    );
    for bad in ["../secret", "01-../evil.md", "/tmp/x", "01-a.json"] {
        s.structured["proposal"]["files"][format!(".ai-helper/planning/proposal/sections/{bad}")] =
            json!("bad");
        assert!(s.export().is_none());
        s.structured["proposal"]["files"] = json!({(path):"body"});
    }
}

/// Each entry of a Planning run's results, and where it can be read.
#[test]
fn an_artifact_of_a_planning_run_is_read_in_one_place_or_not_listed() {
    let value = serde_json::json!({"id":"x","seq":2,"attempts":{},
        "artifacts":{"architecture":"# A","proposal":"{}","research":"joined","topics":"[1]",
            "draft":"words","empty":" \n","none":"{}",
            "diagrams":"{\".ai-helper/planning/diagrams/01-a.json\":\"{}\"}",
            "additional":"{\".ai-helper/planning/diagrams/02-b.json\":\"{}\"}"},
        "structured":{"proposal":{"sections":[{"title":"One","body":"b"}]}},
        "fanouts":{"research":{"items":[{"status":"done","slug":"api","artifact":"notes"}]}},
        "run":{"goal":"g","status":"completed","node":"end","template":{
            "entry":"research","planning":true,"limits":{"maxAttemptsPerNode":3},"nodes":[
            {"id":"research","type":"fanout","next":{"success":"end"}},{"id":"end"}]}}});
    let run: Snapshot = serde_json::from_value(value).unwrap();
    let files = run.planning_files().unwrap();
    let read = |name: &str| run.planning_read(name, &files);
    assert_eq!(read("architecture"), Read::Itself);
    assert_eq!(read("topics"), Read::Itself);
    assert_eq!(read("draft"), Read::Itself);
    assert_eq!(read("research"), Read::File("research/api.md".into()));
    // Only what `additional` holds reaches the proposal's diagrams.
    assert_eq!(read("additional"), Read::Diagrams);
    assert_eq!(read("diagrams"), Read::Itself);
    assert_eq!(read("proposal"), Read::Nowhere);
    assert_eq!(read("empty"), Read::Nowhere);
    assert_eq!(read("none"), Read::Nowhere);
    assert_eq!(read("gone"), Read::Nowhere);
}
