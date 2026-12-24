use super::*;
use serde_json::json;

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
