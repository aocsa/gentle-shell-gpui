use super::*;
use serde_json::{Value, json};

fn raw() -> Value {
    json!({"id":"a","seq":4,"attempts":{},"artifacts":{},
    "run":{"goal":" Review\n  add ","status":"waiting_approval","node":"review","template":{
        "review":true,"repository":"read","entry":"choose","params":[],
        "roles":{"reviewer_tests":{"label":"Reviewer: Tests + CI"},"reviewer_design":{}},
        "limits":{"maxAttemptsPerNode":3},
        "nodes":[{"id":"choose","type":"review-gate"},{"id":"reviewers","type":"fanout"},
            {"id":"review","type":"review-gate"},{"id":"finish","type":"terminal"}]}},
    "localReview":{"branch":"feature","baseRef":"refs/heads/main","base":"b".repeat(40),
        "baseHead":"c".repeat(40),"head":"a".repeat(40),"commits":2,"files":10,"additions":12,"deletions":1,
        "withheld":[{"path":"moved.txt","oldPath":"keys.txt","reason":"looks like a secret"},
            {"path":"we`ird","reason":"binary"}]}})
}

fn run(change: impl FnOnce(&mut Value)) -> Snapshot {
    let mut value = raw();
    change(&mut value);
    serde_json::from_value(value).unwrap()
}

#[test]
fn a_local_review_uses_the_review_gates_and_can_never_be_posted() {
    let s = run(|_| {});
    assert!(s.local() && s.reviewing() && s.run.template.local_review());
    assert!(s.gate("review") && !s.gate("choose"));
    assert_eq!(s.actions(), ["runs.cancel"]);
    // Even a payload shaped like the service's cannot be approved.
    let payload = json!({"event":"COMMENT","viewer":null,"target":{},"marker":"m","body":"m","comments":[],"hash":"h"});
    assert_eq!(s.post_ticket(&payload, "COMMENT"), None);
    let pull = run(|v| {
        v["run"]["template"]["repository"] = json!("pull-request");
        v.as_object_mut().unwrap().remove("localReview");
    });
    assert!(!pull.local() && pull.reviewing() && pull.gate("review"));
    for change in [
        |v: &mut Value| v["run"]["template"]["review"] = Value::Null,
        |v: &mut Value| v["run"]["template"]["repository"] = json!(true),
    ] {
        let other = run(|v| {
            change(v);
            v.as_object_mut().unwrap().remove("localReview");
        });
        assert!(!other.local() && !other.reviewing() && !other.gate("review"));
    }
}

fn comments() -> Value {
    json!([
        {"severity":"major","title":"Subtracts","body":"add() subtracts.\u{1b}[2J","user":false,
         "roles":["reviewer_tests","reviewer_design"],
         "placement":{"kind":"line","file":"src/app.py","side":"RIGHT","line":2,"start_line":2}},
        {"severity":"nit","title":"Range","body":"Two\nlines\u{202e}","user":true,"roles":["user"],
         "placement":{"kind":"line","file":"a\nb","side":"LEFT","line":5,"start_line":3}},
        {"severity":"minor","title":"File","body":"c","user":false,"roles":["reviewer_design"],
         "placement":{"kind":"file","file":"x"}},
        {"severity":"minor","title":"Whole","body":"d","user":false,"roles":["reviewer_design"],
         "placement":{"kind":"general"}}
    ])
}

// Written from `report` in the CLI (packages/cli/save.ts), which also escapes
// control characters over the whole text.
#[test]
fn the_report_is_the_command_line_review_md() {
    let coverage = json!({"items":[
        {"role":"reviewer_tests","section":1,"count":2,"files":["src/app.py","docs/notes.md"],
         "missing":["docs/notes.md"],"problems":["Invalid summary","Finding 2: no"]},
        {"role":"reviewer_design","section":1,"count":0,"files":["x"],"missing":[],"problems":[]}],
        "unaccounted":["docs/notes.md","y"]});
    let (a, b) = ("a".repeat(40), "b".repeat(40));
    let expected = format!(
        "# Local review: Review add\n\n\
         Branch `feature` at `{a}` against `main` (merge base `{b}`).\n\
         2 commits, 10 files, +12 -1.\n\
         Uncommitted, staged and untracked changes are not included. Nothing was posted.\n\n\
         ## Not shown to reviewers\n\n\
         - `moved.txt` (was `keys.txt`) — looks like a secret\n\
         - `` we`ird `` — binary\n\n\
         ## Coverage\n\n\
         - reviewer_tests, section 1: 2 findings in `src/app.py`, `docs/notes.md`; not accounted for: `docs/notes.md`\n  \
         - Problem: Invalid summary\n  - Problem: Finding 2: no\n\
         - reviewer_design, section 1: 0 findings in `x`\n\n\
         Accounted for by no reviewer: `docs/notes.md`, `y`.\n\n\
         ## Comments (4)\n\n\
         ### 1. major: Subtracts\n\n\
         `src/app.py`, RIGHT line 2\nReviewer: Tests + CI, reviewer_design\n\n\
         add() subtracts.\\u001b[2J\n\n\
         ### 2. nit: Range\n\n\
         `\"a\\nb\"`, LEFT lines 3–5\nAdded or edited by you\n\n\
         Two\nlines\\u202e\n\n\
         ### 3. minor: File\n\n`x`\nReviewer: reviewer_design\n\nc\n\n\
         ### 4. minor: Whole\n\nGeneral\nReviewer: reviewer_design\n\nd\n"
    );
    assert_eq!(
        run(|_| {}).local_report(&comments(), &coverage).unwrap(),
        expected
    );
}

#[test]
fn an_empty_review_still_reports_and_an_unreadable_one_does_not() {
    let s = run(|v| {
        v["localReview"]["commits"] = json!(1);
        v["localReview"]["files"] = json!(1);
        v["localReview"]["withheld"] = json!([]);
        v["run"]["goal"] = json!("g");
    });
    let none = json!({"items":[],"unaccounted":[]});
    let report = s.local_report(&json!([]), &none).unwrap();
    assert!(report.contains("1 commit, 1 file, +12 -1."), "{report}");
    assert!(
        report.ends_with(
            "## Not shown to reviewers\n\nNone.\n\n## Coverage\n\nNo reviewers ran.\n\n## Comments (0)\n\nNone.\n"
        ),
        "{report}"
    );
    assert_eq!(s.local_report(&json!({}), &none), None);
    assert_eq!(s.local_report(&json!([]), &json!({})), None);
    let unpinned = run(|v| _ = v.as_object_mut().unwrap().remove("localReview"));
    assert_eq!(unpinned.local_report(&json!([]), &none), None);
}

#[test]
fn a_report_can_be_saved_under_its_name() {
    assert!(export_path("review.md"));
    for other in ["Review.md", "a/review.md", "notes.md"] {
        assert!(!export_path(other), "{other}");
    }
}
