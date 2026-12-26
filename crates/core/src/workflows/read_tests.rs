use super::*;
use serde_json::json;

fn run(change: impl FnOnce(&mut serde_json::Value)) -> Snapshot {
    let mut run = json!({"id":"a","seq":1,"attempts":{},"artifacts":{},
        "run":{"goal":"Goal","status":"running","node":"a",
            "template":{"entry":"a","limits":{"maxAttemptsPerNode":1},"nodes":[]}}});
    change(&mut run);
    serde_json::from_value(run).unwrap()
}

#[test]
fn a_title_is_read_without_markdown_marks() {
    for (written, shown) in [
        (
            "# Architecture: faster `find` in the B-tree",
            "Architecture: faster find in the B-tree",
        ),
        (
            "\n\n## **Retry** the _upload_ once\nMore",
            "Retry the upload once",
        ),
        ("Make *group_sum* faster", "Make group_sum faster"),
        (
            "Keep `__init__` and lower_bound as they are",
            "Keep __init__ and lower_bound as they are",
        ),
        ("Fix __init__ now", "Fix __init__ now"),
        ("Check src/*.ts and lib/*.ts", "Check src/*.ts and lib/*.ts"),
        ("Why is 2 * 3 * 4 slow", "Why is 2 * 3 * 4 slow"),
        ("***All*** of it (**bold**).", "All of it (bold)."),
        ("#12 is broken", "#12 is broken"),
        ("", ""),
    ] {
        assert_eq!(plain_title(written), shown, "{written:?}");
    }
}

#[test]
fn only_a_pull_requests_copy_is_a_store_folder() {
    let id = "bdeae438-0fa0-4dfb-a99d-f1fa20dac784";
    for (folder, store) in [
        (format!("/var/gw/pr-{id}"), true),
        (format!(r"C:\gw\pr-{id}\"), true),
        (format!("pr-{id}"), true),
        ("/srv/pr-tools".into(), false),
        ("/srv/pr-".into(), false),
        (format!("/srv/{id}"), false),
    ] {
        assert_eq!(is_pr_store(&folder), store, "{folder}");
    }
}

#[test]
fn a_pull_request_review_knows_its_repository() {
    let review = |repo: serde_json::Value| {
        run(|run| {
            run["run"]["template"]["repository"] = json!("pull-request");
            run["pullRequest"] = json!({"repo":repo,"number":13});
        })
    };
    assert_eq!(
        review(json!("aocsa/btree\u{202e}"))
            .pull_repository()
            .as_deref(),
        Some("aocsa/btree\u{fffd}")
    );
    assert_eq!(review(json!("")).pull_repository(), None);
    assert_eq!(run(|_| {}).pull_repository(), None);
}

#[test]
fn a_phase_line_of_the_progress_is_plain() {
    let s = run(|run| {
        run["run"]["status"] = json!("completed");
        run["run"]["template"]["implementation"] = json!(true);
        run["implementation"] = json!({"phases":[{"id":"one","title":"# Faster `find`"}]});
    });
    let labels: Vec<_> = s.steps(&[]).into_iter().map(|step| step.label).collect();
    assert_eq!(labels, [sidebar::Label::Name("Faster find".into())]);
}

#[test]
fn a_single_phase_named_like_its_run_is_not_said_twice() {
    let phases = |goal: &str, titles: &[&str]| {
        run(|run| {
            run["run"]["goal"] = json!(goal);
            let phases: Vec<_> = titles.iter().map(|t| json!({"title":t})).collect();
            run["implementation"] = json!({"phases":phases});
        })
    };
    let one = phases("# Faster `find`\nAll of it", &["# Faster `find`"]);
    assert_eq!(one.phase_title(0), None);
    assert_eq!(
        phases("Faster find", &["Store"]).phase_title(0).as_deref(),
        Some("Store")
    );
    let two = phases("Faster find", &["Faster `find`", "More"]);
    assert_eq!(two.phase_title(0).as_deref(), Some("Faster find"));
    assert_eq!(two.phase_title(2), None);
}
