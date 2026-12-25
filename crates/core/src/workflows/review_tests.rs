use super::review::*;
use super::*;

#[test]
fn review_labels_sections_and_anchors() {
    let roles = json!({"reviewer_docs":{"label":"Reviewer: Comments & docs"}});
    assert_eq!(role_label(&roles, "reviewer_docs"), "Comments & docs");
    assert_eq!(role_label(&roles, "reviewer_unknown"), "unknown");
    assert_eq!(
        location(
            &json!({"line":5,"start_line":5,"side":"RIGHT"}),
            "Line",
            "Lines",
            "(removed line)"
        ),
        "Line 5"
    );
    assert_eq!(
        location(
            &json!({"line":8,"start_line":5,"side":"LEFT"}),
            "Line",
            "Lines",
            "(removed line)"
        ),
        "Lines 5–8 (removed line)"
    );
    assert_eq!(
        section_files(&json!({"files":[{"path":"join.py"},{"path":"README.md"}]})),
        "join.py, README.md"
    );
    assert_eq!(
        draft_parts("Try\n```suggestion\na\nb\n```\nEnd"),
        [
            DraftPart::Text("Try".into()),
            DraftPart::Suggestion("a\nb".into()),
            DraftPart::Text("End".into())
        ]
    );
    assert_eq!(
        draft_parts("```suggestion\nx"),
        [DraftPart::Text("```suggestion\nx".into())]
    );
}

#[test]
fn localized_review_costs() {
    let catalog = crate::locale::Catalog::builtin();
    for (lang, n, expected, start) in [
        ("en", 1, "1 agent turn now, up to 6 more", "Start · 1 turn"),
        (
            "es",
            1,
            "1 turno de agente ahora, hasta 6 más",
            "Iniciar · 1 turno",
        ),
        (
            "en",
            2,
            "2 agent turns now, up to 6 more",
            "Start · 2 turns",
        ),
        (
            "es",
            2,
            "2 turnos de agente ahora, hasta 6 más",
            "Iniciar · 2 turnos",
        ),
    ] {
        let plan = json!({"turns":n,"maxFollowing":6});
        let (cost, launch) = turn_keys(&plan);
        assert_eq!(turns(catalog.text(lang, cost), &plan).unwrap(), expected);
        assert_eq!(turns(catalog.text(lang, launch), &plan).unwrap(), start);
    }
}

#[test]
fn references_and_same_pull_links() {
    let url = "https://github.com/a/b/pull/7";
    assert!(valid_pull("a/b#7") && valid_pull(url));
    for bad in [
        "a/b#01",
        "-a/b#1",
        "a/..#1",
        "a/b.git#1",
        "a/b#2147483648",
        "https://github.com/a/b#1",
    ] {
        assert!(!valid_pull(bad));
    }
    let p = json!({"repo":"a/b","number":7,"url":url});
    assert!(safe_link(&p, url));
    assert!(safe_link(&p, &format!("{url}#discussion_r2")));
    assert!(!safe_link(&p, &format!("{url}#discussion_r2/..")));
    assert!(!safe_link(&p, "https://github.com/a/x/pull/7"));
}

#[test]
fn choices_and_turn_text() {
    let custom = json!({"key":"custom","brief":" "});
    assert!(selection("r", vec![custom], &Default::default(), true).is_none());
    let r = json!({"key":"a","model":"p/m","effort":"low"});
    assert_eq!(
        selection("r", vec![r.clone()], &["a".into()].into(), false).unwrap(),
        json!({"id":"r","reviewers":[r],"exclude":["a"],"sectioned":false})
    );
    assert_eq!(
        turns("{n} + {m}", &json!({"turns":2,"maxFollowing":6})).unwrap(),
        "2 + 6"
    );
}

#[test]
fn filters_conflicts_and_suggestions() {
    let c = json!({"id":2,"revision":3,"state":"draft","placement":{"file":"z","line":4,"side":"RIGHT"},"body":"```suggestion\nnew\n```"});
    let rows = json!([c,{"state":"deleted"},{"state":"draft","placement":{"file":"a"}}]);
    assert_eq!(comments(&rows, false)[1], &c);
    assert_eq!(comments(&rows, true).len(), 1);
    assert_eq!(conflict(&json!({"id":2,"revision":2}), &rows), Some(&c));
    let diff = json!([{"path":"z","hunks":[{"lines":[{"old":4,"text":"gone"},{"new":4,"text":"before"}]}]}]);
    assert_eq!(
        excerpt(&diff, &c).unwrap().1,
        vec![("before".into(), "new".into())]
    );
}

#[test]
fn confirmation_requires_matching_revision_and_event() {
    let mut s = run("review", "waiting_approval");
    s.posting = Value::Null;
    s.pull_request = json!({"repo":"a/b","number":7,"viewer":"me","ownPullRequest":true});
    let p = json!({"target":s.pull_request,"viewer":"me","event":"COMMENT","hash":"h","comments":[],"body":"marker","marker":"marker"});
    let t = s.post_ticket(&p, "COMMENT").unwrap();
    assert!(s.post_ticket(&p, "APPROVE").is_none());
    s.seq += 1;
    assert_ne!(s.post_ticket(&p, "COMMENT").unwrap(), t);
}
use serde_json::json;

fn run(node: &str, status: &str) -> Snapshot {
    serde_json::from_value(json!({
        "id":"a","seq":3,"artifacts":{},"attempts":{},"reason":"held",
        "posting":(node=="review").then(||json!({"phase":"pending"})),
        "run":{"template":{"repository":"pull-request","entry":node,"limits":{"maxAttemptsPerNode":3},
        "nodes":[{"id":node,"type":if node=="review"{"review-gate"}else{"pull-request"}}]},
        "goal":"Review","node":node,"status":status}
    })).unwrap()
}

#[test]
fn reviewer_launch_completes_choice() {
    let mut s = run("review", "waiting_approval");
    s.run.template =
        serde_json::from_value(json!({"entry":"choose","limits":{"maxAttemptsPerNode":2},
        "nodes":[{"id":"choose","type":"review-gate","next":{"launch":"reviewers"}}]}))
        .unwrap();
    s.review = json!({"batch":1,"skipped":["critic-round: no input, no turn"]});
    assert!(s.done(&[]).contains("choose"));
    assert!(s.skipped("critic-round"));
    assert!(!s.skipped("critic"));
}

#[test]
fn service_read_and_held_post_actions() {
    assert_eq!(
        run("pull-request", "running").actions(),
        ["runs.step", "runs.cancel"]
    );
    assert_eq!(
        run("pull-request", "paused").actions(),
        ["runs.retry", "runs.cancel"]
    );
    assert_eq!(
        run("review", "paused").actions(),
        ["review.reconcile", "runs.cancel"]
    );
}

#[test]
fn drafts_are_shown_by_severity_then_file_and_line() {
    let row = |id: u64, severity: &str, file: &str, line: Value| json!({"id":id,"state":"draft","severity":severity,"placement":{"file":file,"line":line}});
    let rows = json!([
        row(1, "nit", "a", json!(1)),
        row(2, "minor", "b", json!(2)),
        row(3, "later", "a", json!(1)),
        row(4, "blocking", "z", json!(9)),
        row(5, "minor", "a", json!(7)),
        row(6, "major", "a", json!(1)),
        row(7, "minor", "a", json!(3)),
        row(8, "minor", "a", Value::Null),
        row(9, "minor", "", Value::Null),
        {"id":10,"state":"draft","placement":{"file":"a","line":0}},
    ]);
    let ids = comments(&rows, false)
        .iter()
        .map(|c| c["id"].as_u64().unwrap())
        .collect::<Vec<_>>();
    assert_eq!(ids, [4, 6, 9, 8, 7, 5, 2, 1, 10, 3]);
}

#[test]
fn an_empty_suggestion_deletes_and_a_blank_one_replaces() {
    assert_eq!(
        draft_parts("Drop it.\n```suggestion\n```"),
        [DraftPart::Text("Drop it.".into()), DraftPart::Deletion]
    );
    assert_eq!(
        draft_parts("```suggestion\n\n```"),
        [DraftPart::Suggestion(String::new())]
    );
}

#[test]
fn what_the_user_named_is_said_when_the_catalog_proposals_are_sent() {
    let proposed = json!(["yarn.lock", "vendor/lib.py"]);
    let params = |exclude: &[&str]| json!({"id":"r","exclude":exclude});
    let named = |names: &[&str]| names.iter().map(|n| n.to_string()).collect::<BTreeSet<_>>();
    let said = |exclude: &[&str], names: &[&str]| {
        with_user_exclude(params(exclude), &proposed, &named(names))["userExclude"].clone()
    };
    // Only the catalog's proposals: the user named nothing.
    assert_eq!(said(&["vendor/lib.py", "yarn.lock"], &[]), json!([]));
    assert_eq!(
        said(&["docs/a.md", "yarn.lock"], &["docs/a.md"]),
        json!(["docs/a.md"])
    );
    // Put back and excluded again by hand: named. A name no longer excluded is not.
    assert_eq!(
        said(&["yarn.lock"], &["yarn.lock", "gone.md"]),
        json!(["yarn.lock"])
    );
    // No proposal is sent, so every exclusion is the user's already.
    assert_eq!(said(&["docs/a.md"], &["docs/a.md"]), Value::Null);
    assert_eq!(said(&[], &[]), Value::Null);
    let mut without = params(&["docs/a.md"]);
    without = with_user_exclude(without, &Value::Null, &named(&["docs/a.md"]));
    assert_eq!(without, params(&["docs/a.md"]));
}

#[test]
fn a_name_excludes_everything_under_it() {
    let names: BTreeSet<String> = ["docs", "src/old/", "a.rs"].map(str::to_owned).into();
    for (path, by) in [
        ("docs/a.md", Some("docs")),
        ("docs/deep/b.md", Some("docs")),
        ("src/old/x.py", Some("src/old/")),
        // The name itself is excluded by its own entry, not covered by another.
        ("docs", None),
        ("a.rs", None),
        ("docsx/a.md", None),
        ("src/a.rs", None),
    ] {
        assert_eq!(covering(&names, path), by, "{path}");
    }
}

#[test]
fn a_pull_link_is_found_in_a_sentence() {
    let link = Some("https://github.com/a/b/pull/7".to_owned());
    for text in [
        "https://github.com/a/b/pull/7",
        "can you review this PR https://github.com/a/b/pull/7?",
        "see (https://github.com/a/b/pull/7/files#diff-1), please",
    ] {
        assert_eq!(super::review::pull_link(text), link, "{text}");
    }
    for text in [
        "",
        "add retries",
        "https://github.com/a/b/issues/7",
        "https://github.com/a/b/pull/x",
        "https://example.com/a/b/pull/7",
    ] {
        assert_eq!(super::review::pull_link(text), None, "{text}");
    }
}
