use super::*;
use crate::workflows::sidebar::Label;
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

#[test]
fn what_must_be_fixed_comes_first_then_the_notes_as_sent() {
    let s = run(|run| {
        run["implementation"] = json!({"reviews":{
            "legibility":[{"severity":"note"},{"severity":"blocking"}],
            "race":[{"severity":"blocking"},{}],
            "gpu":7}});
    });
    let order: Vec<_> = s
        .findings()
        .into_iter()
        .map(|(by, n, f)| format!("{by}-{n}-{}", must_fix(f)))
        .collect();
    assert_eq!(
        order,
        [
            "legibility-1-true",
            "race-0-true",
            "legibility-0-false",
            "race-1-false"
        ]
    );
}

#[test]
fn a_reviewer_is_named_in_words_where_the_app_knows_it() {
    for (sent, key) in [
        ("legibility", Some("workflows.read.legibility")),
        ("duplication", Some("workflows.read.duplication")),
        ("frugality", Some("workflows.read.frugality")),
        ("race", Some("workflows.read.race")),
        ("gpu", Some("workflows.read.gpu")),
        ("security", None),
    ] {
        assert_eq!(reviewer_key(sent), key, "{sent}");
    }
}

#[test]
fn a_finding_is_copied_as_markdown() {
    assert_eq!(
        finding_markdown("Note", "", "`src/a`", "GPU", "Slow", "Suggested fix", ""),
        "**Note**\n\n`src/a` · GPU\n\nSlow"
    );
    assert_eq!(
        finding_markdown(
            "Must fix",
            "Races",
            "a.rs:4",
            "Race",
            "Two writers",
            "Fix",
            "Lock"
        ),
        "**Must fix** — Races\n\n`a.rs:4` · Race\n\nTwo writers\n\n**Fix**\n\nLock"
    );
}

#[test]
fn only_checks_named_by_the_engine_go_unnamed() {
    for (name, automatic) in [
        ("check-1", true),
        ("setup-12", true),
        ("check-", false),
        ("check-1a", false),
        ("lint", false),
    ] {
        assert_eq!(automatic_check(name), automatic, "{name}");
    }
}

#[test]
fn build_litter_is_told_from_a_persons_files() {
    // (path, whether git ignores it, litter)
    for (path, ignored, litter) in [
        ("src/__pycache__/a.cpython-312.pyc", false, true),
        (".pytest_cache/v/cache", false, true),
        ("web/node_modules/x/index.js", false, true),
        (".mypy_cache/x", false, true),
        (".ruff_cache/x", false, true),
        ("lib/a.pyc", false, true),
        ("target/debug/app", true, true),
        ("dist/app.js", true, true),
        ("build/", true, true),
        // Source folders are named so too.
        ("src/build/plan.rs", false, false),
        ("tools/dist/x.py", false, false),
        ("target/a.o", false, false),
        ("src/builder.rs", true, false),
        ("targets/a", true, false),
        ("src/new.rs", true, false),
    ] {
        assert_eq!(is_litter(path, ignored), litter, "{path} {ignored}");
    }
}

#[test]
fn only_reports_that_say_something_are_read() {
    let s = run(|run| {
        run["implementation"] = json!({"reports":[{"task":"a","text":"Did it."},
            {"task":"b","text":"  "},{"task":"c"},7]});
    });
    assert_eq!(s.reports(), [("a", "Did it.")]);
    assert!(run(|_| {}).reports().is_empty());
}

#[test]
fn a_failure_is_told_by_its_first_meaningful_line() {
    for (written, line, more) in [
        ("The disk is full", "The disk is full", false),
        ("  The disk is full\n", "The disk is full", false),
        ("\n{\n  \"error\": \"full\"\n}", "\"error\": \"full\"", true),
        ("Overloaded\n at send", "Overloaded", true),
        ("---", "---", false),
        ("", "", false),
    ] {
        assert_eq!(first_line(written), (line.to_owned(), more), "{written:?}");
    }
    let (line, more) = first_line(&"é".repeat(500));
    assert_eq!((line.chars().count(), more), (201, true));
    assert!(line.ends_with('…'));
}

#[test]
fn a_model_is_named_without_its_provider() {
    assert_eq!(model_name("anthropic/claude-opus-5-5"), "claude-opus-5-5");
    assert_eq!(model_name("open/meta/llama"), "meta/llama");
    assert_eq!(model_name("claude-opus-5-5"), "claude-opus-5-5");
}

#[test]
fn an_agent_that_gave_up_is_read_out_of_the_reason() {
    let why = "Return valid JSON without duplicate keys";
    for (reason, who) in [
        (
            "review:frugality did not finish 3 times: ",
            Who::Reviewer("frugality"),
        ),
        (
            "change p1 won but is not clean: review:race did not finish 3 times: ",
            Who::Reviewer("race"),
        ),
        (
            "won but is not clean: api did not finish 3 times: ",
            Who::Task("api"),
        ),
        ("implement:api did not finish 3 times: ", Who::Task("api")),
        ("write_tests:api did not finish 3 times: ", Who::Task("api")),
        ("repair:api did not finish 3 times: ", Who::Task("api")),
        ("breakdown did not finish 3 times: ", Who::Breakdown),
        ("@breakdown did not finish 3 times: ", Who::Breakdown),
        ("repair:@integration did not finish 3 times: ", Who::Other),
        ("measure:now did not finish 3 times: ", Who::Other),
    ] {
        let said = format!("{reason}{why}");
        let expected = GaveUp { who, times: 3, why };
        assert_eq!(gave_up(&said), Some(expected), "{said}");
    }
    // Anything worded otherwise stays as it is.
    for reason in [
        "not clean after 5 review rounds",
        "agent did not finish",
        "the last agent did not finish 3 times: x",
        "review:race did not finish 3 times",
        "review:race did not finish many times: x",
        "review:race did not finish 3 times: ",
        "review: did not finish 3 times: x",
        "it won but is not clean: review:race did not finish 3 times: x",
        "",
    ] {
        assert_eq!(gave_up(reason), None, "{reason}");
    }
}

#[test]
fn a_review_is_unfinished_only_where_nothing_blocking_is_open() {
    let reason = "won but is not clean: review:race did not finish 3 times: x";
    assert!(unfinished_review(reason, &json!([])));
    assert!(unfinished_review(reason, &Value::Null));
    assert!(!unfinished_review(reason, &json!([{"reviewer":"race"}])));
    assert!(!unfinished_review(
        "won but is not clean: race: a: b",
        &json!([])
    ));
}

#[test]
fn the_result_of_agent_steps_is_the_last_text_or_what_its_review_read() {
    let text = |routes: &[&str], artifacts: &[&str]| {
        let events: Vec<Event> = routes
            .iter()
            .enumerate()
            .map(|(n, kind)| Event {
                seq: n as u64 + 1,
                kind: (*kind).into(),
            })
            .collect();
        let s = run(|run| {
            run["seq"] = json!(20);
            run["attempts"] = json!({"draft":1,"write":1,"review":1});
            for name in artifacts {
                run["artifacts"][name] = json!("x");
            }
            run["run"]["template"] = json!({"entry":"draft","limits":{"maxAttemptsPerNode":3},
                "nodes":[
                {"id":"draft","type":"agent","output":"first","next":{"success":"write"}},
                {"id":"write","type":"agent","input":"first","output":"text",
                    "next":{"success":"review"}},
                {"id":"review","type":"agent","input":"text","output":"notes",
                    "next":{"success":"end","changes_requested":"write"}},
                {"id":"end","type":"terminal"}]});
        });
        assert!(s.of_agent_steps());
        s.result(&events)
            .map(|(result, by)| (result.to_owned(), by.map(str::to_owned)))
    };
    let found = |result: &str, by: Option<&str>| Some((result.into(), by.map(str::to_owned)));
    let routes = ["success", "success", "success"];
    let all = ["first", "text", "notes"];
    assert_eq!(text(&routes, &all), found("text", Some("notes")));
    // Ended before its review: the newest text, not the one it was made from.
    assert_eq!(text(&routes[..2], &all[..2]), found("text", None));
    assert_eq!(text(&routes[..1], &all[..1]), found("first", None));
    // No events yet: the last step the run says it tried.
    assert_eq!(text(&[], &all), found("text", Some("notes")));
    assert_eq!(text(&routes, &[]), None);
    // A run that plans, builds, measures or publishes is another kind.
    for kind in [
        "publish",
        "fanout",
        "implementation",
        "optimization",
        "review-gate",
    ] {
        let s = run(|run| {
            run["run"]["template"]["nodes"] =
                json!([{"id":"a","type":kind,"next":{"success":"end"}}]);
        });
        assert!(!s.of_agent_steps(), "{kind}");
    }
}

#[test]
fn the_only_phase_named_after_a_long_goal_is_never_cut_in_a_word() {
    // As the engine names it: the goal's first line, cut at 256.
    let goal = "Make every upload retry twice when the network drops. ".repeat(6);
    let title: String = goal.chars().take(256).collect();
    assert!(
        !title.ends_with(' ') && goal.as_bytes()[256] != b' ',
        "{title}"
    );
    let built = |goal: &str, titles: &[&str]| {
        run(|run| {
            run["run"]["goal"] = json!(goal);
            run["run"]["status"] = json!("completed");
            let phases: Vec<_> = titles.iter().map(|t| json!({"title":t})).collect();
            run["implementation"] = json!({"status":"completed","phase":0,"phases":phases});
        })
    };
    let names = |s: &Snapshot| -> Vec<String> {
        let steps = s.steps(&[]).into_iter();
        steps
            .map(|step| match step.label {
                Label::Name(name) => name,
                Label::Key(key) => key.into(),
            })
            .collect()
    };
    let one = built(&format!("{goal}\n\nMore about it."), &[&title]);
    // The line under the goal does not say it again.
    assert_eq!(one.phase_title(0), None);
    let [name] = names(&one).try_into().unwrap();
    let cut = name.strip_suffix('…').expect(&name);
    assert!(
        goal.starts_with(cut) && goal[cut.len()..].starts_with([' ', '.']),
        "{name}"
    );
    assert!(cut.len() > 240, "{name}");
    // A title that is its own, or one of several phases, stays as it is.
    assert_eq!(names(&built(&goal, &["Store"])), ["Store"]);
    assert_eq!(
        built(&goal, &["Store"]).phase_title(0).as_deref(),
        Some("Store")
    );
    let two = built(&goal, &[&title, "More"]);
    assert_eq!(names(&two)[0], title);
    assert_eq!(two.phase_title(0).as_deref(), Some(title.as_str()));
    // A short goal is its own name, whole.
    assert_eq!(
        names(&built("Faster find", &["Faster find"])),
        ["Faster find"]
    );
    // Not cut inside a word, even where there is no other to keep.
    let word = "x".repeat(300);
    assert_eq!(
        names(&built(&word, &[&word[..256]])),
        std::slice::from_ref(&word)
    );
}

#[test]
fn an_answer_that_could_not_be_read_is_known_by_its_reason() {
    for reason in [
        "unverified turn",
        "invalid JSON",
        "invalid result",
        "Not JSON: it could not be read",
        "Duplicate key \"name\" in the JSON",
        "planning result: expected an object",
        "Expected path research/NN-slug.md",
    ] {
        assert!(unreadable_answer(reason), "{reason}");
    }
    for reason in [
        "operator pause",
        "timeout",
        "The agent ran out of time; its answer was not kept. Retry to run it again",
        "Review failed or invalid; material is unverified",
        "invalid resulting state",
        "",
    ] {
        assert!(!unreadable_answer(reason), "{reason}");
    }
}
