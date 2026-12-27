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

#[test]
fn kinds_count_the_files_in_scope_and_percentages_add_to_a_hundred() {
    let files = json!([
        {"path":"a.rs","kind":"production","lines":1},
        {"path":"tests/b.rs","kind":"tests","lines":1},
        {"path":"benches/c.rs","kind":"benchmark","lines":1},
        {"path":"vendor/d.rs","kind":"production","lines":90},
        {"path":"new.rs","oldPath":"old.rs","kind":"production","lines":7},
        {"path":"gen.lock","kind":"production","lines":500},
        {"path":"e","kind":"unheard-of","lines":9}
    ]);
    // A folder, an old name and the file itself leave their files out.
    let exclude = ["vendor", "old.rs", "gen.lock"].map(String::from).into();
    let shares = in_scope(&files, &exclude);
    assert_eq!(
        shares,
        [
            Share {
                kind: "production",
                lines: 1,
                files: 1,
                percent: Some(34)
            },
            Share {
                kind: "tests",
                lines: 1,
                files: 1,
                percent: Some(33)
            },
            Share {
                kind: "benchmark",
                lines: 1,
                files: 1,
                percent: Some(33)
            },
        ]
    );
    // Without a changed line there is no share to say.
    let renamed = json!([{"path":"a","kind":"tests","lines":0}]);
    assert_eq!(in_scope(&renamed, &Default::default())[0].percent, None);
    assert_eq!(in_scope(&Value::Null, &Default::default()), []);
}

#[test]
fn only_a_reviewer_that_reads_less_than_the_scope_names_its_kinds() {
    let off = |kinds: &[&'static str]| kinds.iter().copied().collect::<BTreeSet<_>>();
    let scope = ["production", "tests"];
    assert_eq!(narrowed(&scope, &off(&[])), None);
    // A kind that is not in scope takes nothing away.
    assert_eq!(narrowed(&scope, &off(&["benchmark"])), None);
    assert_eq!(narrowed(&scope, &off(&["tests"])), Some(vec!["production"]));
    // Nothing of its kinds is in scope: it still says which it reads.
    assert_eq!(
        narrowed(&["production"], &off(&["production"])),
        Some(vec!["tests", "benchmark"])
    );
    // An older engine lists no files.
    assert_eq!(narrowed(&[], &off(&["tests"])), None);
}

#[test]
fn an_effort_a_model_does_not_take_goes_down_to_the_nearest_one() {
    let codex = ["minimal", "low", "medium"];
    assert_eq!(effort_taken("high", &codex), "medium");
    assert_eq!(effort_taken("max", &codex), "medium");
    assert_eq!(effort_taken("low", &codex), "low");
    // Down, not up.
    assert_eq!(effort_taken("medium", &["low", "high"]), "low");
    // With nothing lower, the lowest it takes.
    assert_eq!(effort_taken("off", &["high", "max"]), "high");
    // No choice stays none, and a model that lists no effort changes nothing.
    assert_eq!(effort_taken("", &codex), "");
    assert_eq!(effort_taken("high", &[]), "high");
}

#[test]
fn the_engines_models_are_read_as_a_menu_lists_them() {
    let answer = json!({"models":[
        {"model":"openrouter/anthropic/claude","provider":"openrouter","name":"Claude",
            "efforts":["low","bogus","max"]},
        {"model":"other/x","provider":"openrouter","name":"Wrong provider","efforts":[]}
    ]});
    let models = listed_models(&answer).unwrap();
    assert_eq!(models.len(), 1);
    assert_eq!(models[0].id, "anthropic/claude");
    assert_eq!(models[0].route_id(), "openrouter/anthropic/claude");
    assert_eq!(models[0].thinking_levels, ["low", "max"]);
    assert!(listed_models(&json!({})).is_none());
}
