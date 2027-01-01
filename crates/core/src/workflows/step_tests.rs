use super::step::*;
use super::*;
use serde_json::{Value, json};

fn at(node: Value, change: impl FnOnce(&mut Value)) -> Snapshot {
    let mut value = json!({"id":"run-7","seq":9,"attempts":{},"artifacts":{},
    "run":{"goal":"Add the retry","status":"waiting_approval","node":node["id"],
        "template":{"entry":node["id"],"planning":true,"limits":{"maxAttemptsPerNode":3},
            "nodes":[node,{"id":"end","type":"terminal"}]}},
    "nextTurns":0});
    change(&mut value);
    serde_json::from_value(value).unwrap()
}

fn plan(change: impl FnOnce(&mut Value)) -> Snapshot {
    let next = json!({"approved":"end","rework":"proposal","rejected":"end"});
    at(json!({"id":"accept","type":"approval","next":next}), change)
}

fn asked(questions: Value) -> Snapshot {
    let node = json!({"id":"clarify","type":"agent","next":{"success":"end"}});
    at(node, |v| v["questions"] = questions)
}

fn building(state: Value) -> Snapshot {
    at(json!({"id":"implement","type":"implementation"}), |v| {
        v["implementation"] = state;
    })
}

fn offering(commit: &str) -> Snapshot {
    building(json!({"status":"awaiting_approval",
        "offer":{"commit":commit.repeat(40),"checks":"c1","results":[],"omits":[]}}))
}

fn takes(s: &Snapshot) -> Option<Takes> {
    s.waiting_step().map(|step| step.takes)
}

fn id(s: &Snapshot) -> String {
    s.waiting_step().unwrap().id
}

#[test]
fn a_waiting_step_says_what_it_takes() {
    assert_eq!(
        takes(&asked(json!(["Why?", "Where?"]))),
        Some(Takes::Answers(2))
    );
    assert_eq!(takes(&plan(|_| {})), Some(Takes::Decision { notes: true }));
    let topics = json!({"id":"topics","type":"items","max":4,"next":{"confirmed":"end"}});
    let topics = at(topics, |v| {
        v["structured"] = json!({"list":{"items":[{"name":"API","complexity":"simple"}]}});
    });
    assert_eq!(takes(&topics), Some(Takes::Topics(4)));
    assert_eq!(takes(&offering("a")), Some(Takes::Note));
    let stuck = |kind| {
        building(json!({"status":"asking","question":{"id":"q1","kind":kind,"reason":"No"}}))
    };
    assert_eq!(takes(&stuck("agent")), Some(Takes::Note));
    // The service itself is asked nothing a note could answer.
    assert_eq!(takes(&stuck("service")), Some(Takes::Nothing));
    // Nothing waits in a run that works, or that is over.
    assert_eq!(
        takes(&plan(|v| v["run"]["status"] = json!("running"))),
        None
    );
    assert_eq!(
        takes(&plan(|v| v["run"]["status"] = json!("completed"))),
        None
    );
}

/// The gate of a text to publish, of a service that takes it back or not.
fn publishing(rework: bool, hash: &str) -> Snapshot {
    let mut next = json!({"publish":"publish","rejected":"cancelled"});
    if rework {
        next["rework"] = json!("prepare");
    }
    at(json!({"id":"open-pr","type":"approval","next":next}), |v| {
        v.as_object_mut().unwrap().remove("nextTurns");
        v["run"]["template"]["planning"] = json!(false);
        v["run"]["template"]["nodes"]
            .as_array_mut()
            .unwrap()
            .push(json!({"id":"publish","type":"publish","next":{"success":"end"}}));
        v["publicationHash"] = json!(hash.repeat(64));
        v["publicationBody"] = json!("Body");
        v["publication"] = json!({"host":"github.com","repo":"o/r","remote":"origin",
            "branch":"f","head":"a".repeat(40),"base":"main","title":"T","draft":false,
            "commits":1,"review":"passed","body_sha256":"b","bodySha256":"b"});
    })
}

#[test]
fn a_text_to_publish_can_be_sent_back_where_the_service_takes_it() {
    let s = publishing(true, "a");
    assert_eq!(s.actions()[..2], ["publish", "rework"], "{:?}", s.actions());
    assert!(s.requires_note());
    assert_eq!(takes(&s), Some(Takes::Note));
    assert_ne!(id(&s), id(&publishing(true, "b")));
    // The chat is told that publishing is the person's.
    let guide = s.waiting_step().unwrap().guide();
    assert!(guide.contains("publishing is not yours"), "{guide}");
    let old = publishing(false, "a");
    assert!(!old.actions().contains(&"rework") && !old.requires_note());
    assert_eq!(takes(&old), Some(Takes::Nothing));
}

/// The gate of a text whose reviewer asked for changes.
fn reviewed() -> Snapshot {
    let next = json!({"rework":"implement","cancel":"cancelled"});
    at(
        json!({"id":"needs_attention","type":"approval","next":next}),
        |v| {
            v["run"]["template"]["planning"] = json!(false);
            v["run"]["template"]["nodes"]
                .as_array_mut()
                .unwrap()
                .push(json!({"id":"review","type":"agent",
                    "next":{"success":"end","changes_requested":"needs_attention"}}));
        },
    )
}

#[test]
fn a_reviewed_text_takes_a_note_it_does_not_require() {
    let s = reviewed();
    assert_eq!(takes(&s), Some(Takes::Note));
    assert!(s.takes_note() && !s.requires_note());
    assert!(s.changes_were_requested());
    let guide = s.waiting_step().unwrap().guide();
    assert!(guide.contains("\"note\""), "{guide}");
    // Where a note is required it is taken too, and no reviewer led here.
    assert!(plan(|_| {}).takes_note() && !plan(|_| {}).changes_were_requested());
    assert!(!publishing(false, "a").takes_note());
}

#[test]
fn a_step_is_the_same_until_it_is_another_one() {
    let first = id(&asked(json!(["Why?"])));
    assert_eq!(first, id(&asked(json!(["Why?"]))));
    assert!(first.starts_with("clarify-"), "{first}");
    assert_ne!(first, id(&asked(json!(["Why not?"]))));
    // The same gate after a rework, or in another run, is another step.
    let gate = id(&plan(|_| {}));
    assert_eq!(gate, id(&plan(|v| v["seq"] = json!(12))));
    assert_ne!(
        gate,
        id(&plan(|v| v["notes"] = json!([{"note":"Shorter"}])))
    );
    assert_ne!(gate, id(&plan(|v| v["id"] = json!("run-8"))));
    assert_ne!(id(&offering("a")), id(&offering("b")));
}

#[test]
fn the_chat_is_told_how_to_propose_what_the_step_takes() {
    let step = asked(json!(["Why?", "Where?"])).waiting_step().unwrap();
    let said = step.guide();
    assert!(said.contains("exactly 2"), "{said}");
    // What it shows as an example is a proposal the app reads.
    let (_, example) = proposed(&said).unwrap();
    assert_eq!(example.step, step.id);
    assert_eq!(example.answers.len(), 2);
    // A change of code is approved by the person, where it is read.
    let said = offering("a").waiting_step().unwrap().guide();
    assert!(
        said.contains("\"note\"") && !said.contains("\"approve\""),
        "{said}"
    );
    let said = plan(|_| {}).waiting_step().unwrap().guide();
    assert!(said.contains("\"approve\""), "{said}");
}

fn reply(body: &str) -> String {
    format!("I would keep it small.\n\n```run-answer\n{body}\n```\n\nShall I go on?")
}

#[test]
fn a_proposal_is_read_out_of_the_reply() {
    let text = reply(r#"{"step":"clarify-1","answers":["  2, as today ",""]}"#);
    let (rest, found) = proposed(&text).unwrap();
    assert_eq!(rest, "I would keep it small.\n\nShall I go on?");
    assert_eq!(found.step, "clarify-1");
    assert_eq!(found.answers, ["2, as today", ""]);
    let text = reply(
        r#"{"step":"s","topics":[{"name":"API","complex":true},{"name":"Store"}],
        "note":"Shorter","approve":true,"pick":["p1"],"reviewers":["tests"],"summary":"Good"}"#,
    );
    let (_, found) = proposed(&text).unwrap();
    assert_eq!(
        found.topics,
        [("API".to_owned(), true), ("Store".to_owned(), false)]
    );
    assert_eq!((found.note.as_str(), found.approve), ("Shorter", true));
    assert_eq!(found.pick, ["p1"]);
    assert_eq!(found.reviewers, ["tests"]);
    assert_eq!(found.summary, "Good");
    // The last one counts, and none of them is shown as text.
    let two = [
        reply(r#"{"step":"a","note":"x"}"#),
        reply(r#"{"step":"b","note":"y"}"#),
    ];
    let two = two.join("\n");
    let (rest, found) = proposed(&two).unwrap();
    assert_eq!(found.step, "b");
    assert!(!rest.contains(FENCE), "{rest}");
}

#[test]
fn what_is_no_proposal_stays_in_the_reply() {
    for text in [
        "No block at all.",
        "```json\n{\"step\":\"a\",\"note\":\"x\"}\n```",
        // Not closed, not JSON, no step, nothing in it.
        "```run-answer\n{\"step\":\"a\",\"note\":\"x\"}",
        "```run-answer\nstep: a\n```",
        "```run-answer\n{\"note\":\"x\"}\n```",
        "```run-answer\n{\"step\":\"a\"}\n```",
        // Shown inside another block, as an example.
        "````md\n```run-answer\n{\"step\":\"a\",\"note\":\"x\"}\n```\n````",
    ] {
        assert_eq!(proposed(text), None, "{text}");
    }
    let huge = reply(&format!(
        r#"{{"step":"a","note":"{}"}}"#,
        "x".repeat(70_000)
    ));
    assert_eq!(proposed(&huge), None);
}

#[test]
fn an_edit_says_what_it_does_to_which_comment() {
    let text = reply(
        r#"{"step":"s","comments":[{"id":7,"delete":true},{"id":5,"body":" Say why "},
        {"file":"a.rs","line":3,"title":"T","body":"B"},{"title":"No body"},{"id":4},
        {"id":3,"severity":"huge"}]}"#,
    );
    let (_, found) = proposed(&text).unwrap();
    assert_eq!(
        found.comments,
        [
            Edit::Delete(7),
            Edit::Change {
                comment: 5,
                title: None,
                body: Some("Say why".into()),
                severity: None
            },
            Edit::Add {
                file: "a.rs".into(),
                line: Some(3),
                title: "T".into(),
                body: "B".into(),
                severity: "minor".into()
            },
        ]
    );
}

/// A run with no `nextTurns`, held at an agent step.
fn held(change: impl FnOnce(&mut Value)) -> Snapshot {
    let node = json!({"id":"implement","type":"agent","next":{"success":"review"}});
    at(node, |v| {
        v.as_object_mut().unwrap().remove("nextTurns");
        v["run"]["template"]["planning"] = json!(false);
        v["run"]["template"]["nodes"]
            .as_array_mut()
            .unwrap()
            .push(json!({"id":"review","type":"agent","next":{"success":"end"}}));
        v["run"]["template"]["limits"]["maxTransitions"] = json!(10);
        v["run"]["status"] = json!("paused");
        v["run"]["transitions"] = json!(2);
        v["reason"] = json!("unverified turn");
        v["attempts"] = json!({"implement":1});
        change(v);
    })
}

#[test]
fn a_held_agent_step_can_be_tried_again_as_the_service_takes_it() {
    let s = held(|_| {});
    assert_eq!(s.actions(), ["runs.retry", "runs.cancel"]);
    assert_eq!(s.spent_tries(), None);
    let without = |change: fn(&mut Value)| {
        let s = held(change);
        assert!(!s.actions().contains(&"runs.retry"), "{:?}", s.actions());
        s.spent_tries()
    };
    // Out of tries, and only then, the step says how many it had.
    assert_eq!(without(|v| v["attempts"] = json!({"implement":3})), Some(3));
    for change in [
        |v: &mut Value| v["reason"] = json!("operator pause"),
        |v: &mut Value| v["reason"] = Value::Null,
        |v: &mut Value| v["questions"] = json!(["Why?"]),
        |v: &mut Value| v["run"]["transitions"] = json!(10),
        |v: &mut Value| v["attempt"] = json!("x"),
        |v: &mut Value| v["run"]["status"] = json!("running"),
        |v: &mut Value| v["run"]["template"]["nodes"][0]["type"] = json!("approval"),
    ] {
        assert_eq!(without(change), None);
    }
}

#[test]
fn a_retried_step_is_followed_only_once_it_has_passed() {
    let after = |change: fn(&mut Value)| {
        held(|v| {
            v["run"]["status"] = json!("running");
            v.as_object_mut().unwrap().remove("reason");
            change(v);
        })
        .after_retry("implement")
    };
    let passed = |v: &mut Value| v["run"]["node"] = json!("review");
    assert_eq!(after(passed), AfterRetry::Continue);
    // Still at work, or not yet moved on.
    assert_eq!(after(|v| v["attempt"] = json!("x")), AfterRetry::Wait);
    assert_eq!(after(|_| {}), AfterRetry::Wait);
    for change in [
        // Another took it on from there.
        |v: &mut Value| {
            v["run"]["node"] = json!("review");
            v["attempt"] = json!("y");
        },
        |v: &mut Value| v["automatic"] = json!(true),
        |v: &mut Value| v["pausing"] = json!(true),
        // Held again, the person's turn, or over.
        |v: &mut Value| v["run"]["status"] = json!("paused"),
        |v: &mut Value| v["run"]["status"] = json!("waiting_approval"),
        |v: &mut Value| v["run"]["status"] = json!("completed"),
        |v: &mut Value| v["run"]["status"] = json!("cancelled"),
    ] {
        assert_eq!(after(change), AfterRetry::Forget);
    }
}

fn reviewing() -> Snapshot {
    at(json!({"id":"review","type":"review-gate"}), |v| {
        v["run"]["template"]["review"] = json!(true);
        v["run"]["template"]["planning"] = json!(false);
        v["localReview"] = json!({"branch":"f","baseRef":"refs/heads/main"});
    })
}

fn row(id: u64, revision: u64, body: &str) -> Value {
    json!({"id":id,"revision":revision,"state":"draft","title":"T","body":body})
}

#[test]
fn a_review_step_is_named_by_the_revisions_of_its_comments() {
    let step = reviewing().waiting_step().unwrap();
    let about = |rows: Value| step.clone().about(&rows).id;
    let first = about(json!([row(1, 1, "a"), row(2, 1, "b")]));
    assert!(first.starts_with("review-"), "{first}");
    assert_eq!(first, about(json!([row(2, 1, "b"), row(1, 1, "a")])));
    assert_ne!(first, about(json!([row(1, 2, "a"), row(2, 1, "b")])));
    assert_ne!(first, about(json!([row(1, 1, "a")])));
    // Another step is not named by any comment.
    let gate = plan(|_| {}).waiting_step().unwrap();
    assert_eq!(gate.clone().about(&json!([row(1, 1, "a")])), gate);
}

#[test]
fn what_is_left_of_the_changes_to_comments_is_told_from_the_comments() {
    let edits = [
        Edit::Change {
            comment: 1,
            title: None,
            body: Some("new".into()),
            severity: None,
        },
        Edit::Delete(2),
        Edit::Add {
            file: String::new(),
            line: None,
            title: "T".into(),
            body: "added".into(),
            severity: "minor".into(),
        },
    ];
    let then = revisions(&json!([row(1, 1, "a"), row(2, 1, "b")]));
    let left = |made: &[usize], rows: Value| {
        let made = made.iter().copied().collect();
        unmade(&edits, &made, &then, &rows)
    };
    let same = || json!([row(1, 1, "a"), row(2, 1, "b")]);
    assert_eq!(left(&[], same()), Some(vec![0, 1, 2]));
    assert_eq!(left(&[1], same()), Some(vec![0, 2]));
    // One whose answer was lost shows in the comments.
    let mut gone = row(2, 2, "b");
    gone["state"] = json!("deleted");
    let rows = json!([row(1, 2, "new"), gone, row(3, 1, "added")]);
    assert_eq!(left(&[], rows), Some(vec![]));
    // Anything else changed is someone else's.
    assert_eq!(left(&[], json!([row(1, 2, "mine"), row(2, 1, "b")])), None);
    let other = json!([row(1, 1, "a"), row(2, 1, "b"), row(3, 1, "other")]);
    assert_eq!(left(&[], other), None);
}

#[test]
fn changes_are_not_offered_back_to_a_step_out_of_tries() {
    let gate = |tries: u64| {
        let mut s = publishing(true, "a");
        s.run.template.nodes.push(
            serde_json::from_value(json!({"id":"prepare","type":"agent",
                "next":{"success":"open-pr"}}))
            .unwrap(),
        );
        s.attempts.insert("prepare".into(), tries);
        s
    };
    assert!(gate(2).actions().contains(&"rework"));
    let spent = gate(3);
    assert_eq!(spent.spent_rework(), Some(3));
    assert_eq!(
        spent.actions(),
        ["publish", "rejected", "runs.pause", "runs.cancel"]
    );
    assert!(!spent.takes_note() && !spent.requires_note());
    assert_eq!(takes(&spent), Some(Takes::Nothing));
}
