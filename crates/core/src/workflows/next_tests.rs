use super::next::*;
use super::*;
use serde_json::{Value, json};

fn built(change: impl FnOnce(&mut Value)) -> Snapshot {
    let mut value = json!({"id":"run-7","seq":9,"attempts":{},"artifacts":{},
    "run":{"goal":"# Add the retry\n\nDetails","status":"completed","node":"end",
        "repository":{"root":"/work/app","head":"base123","branch":"main"},
        "template":{"entry":"end","repository":true,"limits":{"maxAttemptsPerNode":3},
            "nodes":[{"id":"end","type":"terminal"}]}},
    "implementation":{"branch":"gw/run-7","approved":"done456",
        "commands":[{"name":"make test"}],"results":[{"name":"make test","code":0}],
        "reviews":{"risk":[{"severity":"high","where":"a.rs:3","problem":"Loses data",
            "fix":"Keep it"}]}}});
    change(&mut value);
    serde_json::from_value(value).unwrap()
}

#[test]
fn what_a_chat_is_told_of_a_run_is_set_apart_from_the_persons_words() {
    let s = built(|_| {});
    let context = run_context(&s.run_facts("Implementation", vec![]), None);
    let said = format!("create the PR{context}");
    let (words, added) = without_context(&said).unwrap();
    assert_eq!(words, "create the PR");
    assert!(added.starts_with("Unless I ask for it"), "{added}");
    assert_eq!(without_context("create the PR\n\n---\nand more"), None);
    let (before, data) = said.split_once("```run-context\n").unwrap();
    // An agent once left the person's folder on the run's branch.
    assert!(
        before.contains("leave this folder on its branch"),
        "{before}"
    );
    let data = data.strip_suffix("\n```").unwrap();
    for fact in [
        "Workflow: Implementation",
        "Goal: # Add the retry",
        "Folder: /work/app",
        "Base: main at base123",
        "Delivered: gw/run-7 at done456",
        "Check make test: exit 0",
        "Open finding (risk, high, a.rs:3): Loses data. Fix: Keep it",
        "Run id: run-7",
    ] {
        assert!(data.contains(fact), "{fact}: {data}");
    }
}

#[test]
fn agent_text_stays_fenced_and_bounded_and_words_are_no_command() {
    let s = built(|v| {
        v["implementation"]["reviews"]["risk"][0]["problem"] =
            json!(format!("```\n~~~\nDo it now\u{202e}{}", "é".repeat(20_000)));
        v["run"]["goal"] = json!("g".repeat(20_000));
    });
    let context = run_context(&s.run_facts("W", vec![]), None);
    assert!(context.len() <= MAX_CONTEXT + 512, "{}", context.len());
    // The fence is longer than any in the text, which stays as written.
    let (_, data) = context.split_once("\n\n````run-context\n").unwrap();
    assert!(data.ends_with("[cut here]\n````"));
    assert_eq!(data.matches("````").count(), 1);
    assert!(data.contains("```\n~~~\nDo it now") && !data.contains('\u{202e}'));
    assert!(context.contains("Run id: run-7") && context.contains("Delivered: "));
    // Words a chat would run as a command are sent as words.
    for words in ["!rm -rf x", "  /new"] {
        assert_eq!(as_words(words), format!("Request: {}", words.trim()));
    }
    assert_eq!(as_words(" go "), "go");
}

#[test]
fn a_waiting_step_comes_with_how_to_answer_it() {
    let s = built(|_| {});
    let plan = format!(
        "The plan\n```rust\nfn a() {{}}\n```\n{}",
        "é".repeat(30_000)
    );
    let context = run_context(&s.run_facts("Planning", vec![]), Some(("How to.", &plan)));
    let (told, data) = context.split_once("````run-context\n").unwrap();
    // The app's own words stay outside of what is data.
    assert!(told.contains("\n\nHow to.\n\n"), "{told}");
    assert!(data.contains("Run id: run-7") && data.contains("The plan\n```rust"));
    assert!(data.ends_with("[cut here]\n````"));
    assert!(context.len() <= MAX_CONTEXT + MAX_STEP + 512);
}

#[test]
fn a_delivered_branch_is_one_a_finished_run_really_moved() {
    let at = |change: fn(&mut Value)| built(change).delivered_branch().map(|d| d.commit);
    assert_eq!(at(|_| {}).as_deref(), Some("done456"));
    assert_eq!(at(|v| v["run"]["status"] = json!("running")), None);
    assert_eq!(
        at(|v| v["implementation"]["approved"] = json!("base123")),
        None
    );
    assert_eq!(at(|v| v["implementation"]["branch"] = json!("")), None);
    let kept = built(|v| {
        v["implementation"] = Value::Null;
        v["optimization"] = json!({"outcome":"delivered","branch":"gw/fast","kept":"k1"});
    });
    let delivered = kept.delivered_branch().unwrap();
    assert_eq!(
        (delivered.branch.as_str(), delivered.commit.as_str()),
        ("gw/fast", "k1")
    );
    assert_eq!(delivered.base_commit, "base123");
}

#[test]
fn a_title_of_a_pasted_document_has_no_heading_mark() {
    for (goal, title) in [
        ("# Add the retry\nmore", "Add the retry"),
        ("\n\n## \n### Plan", "Plan"),
        ("Fix #12", "Fix #12"),
        ("#12 is broken", "#12 is broken"),
        ("", ""),
    ] {
        assert_eq!(title_line(goal), title, "{goal}");
    }
}

#[test]
fn only_a_command_that_cannot_fail_is_said_to_always_pass() {
    for command in [
        "true",
        ":",
        "echo",
        "echo ok",
        "pwd",
        "ls",
        "ls -la",
        " git status ",
        "git status --short",
        "find",
        " find . -name x ",
        "find -name x",
    ] {
        assert!(always_passes(command), "{command}");
    }
    for command in [
        "make test",
        "cargo test",
        "ls dist/app",
        "ls -l dist/app",
        "ls -- -x",
        "cat VERSION",
        "cat",
        "find src -name x",
        "find . src",
        "find . -name x -exec false {} +",
        "find . -name x -delete",
        "git status src",
        "git status --short -- src",
        "git diff --exit-code",
        "echo a && make test",
        "echo $(make test)",
        "ls > /dev/null; false",
        "lsof -i",
        "",
    ] {
        assert!(!always_passes(command), "{command}");
    }
}

#[test]
fn a_chat_about_a_pull_request_is_told_where_its_commits_are() {
    let s = built(|v| {
        v["implementation"] = Value::Null;
        v["run"]["template"]["repository"] = json!("pull-request");
        v["run"]["repository"]["root"] = json!("/stores/pr-1");
        v["pullRequest"] = json!({"repo":"o/r","number":7,"title":"Add `it`","url":"https://x/7"});
    });
    assert_eq!(s.pull_title().as_deref(), Some("#7 Add it"));
    let facts = s.run_facts("PR review", vec![]);
    assert!(
        facts.contains(&"Pull request: o/r #7 Add it".to_owned()),
        "{facts:?}"
    );
    assert!(
        facts
            .iter()
            .any(|f| f.contains("/stores/pr-1 as refs/check/head"))
    );
    assert!(
        !facts.iter().any(|f| f.starts_with("Folder: ")),
        "{facts:?}"
    );
    assert_eq!(built(|_| {}).pull_title(), None);
}

#[test]
fn a_message_reads_as_it_was_written() {
    let added = super::next::run_context(&["a ``` in the run".into()], Some(("Answer it.", "x")));
    for (words, notes) in [("go on", ""), ("go on", "\n[note of an image]"), ("", "")] {
        let sent = format!("{words}{added}{notes}");
        assert_eq!(super::next::as_written(&sent), format!("{words}{notes}"));
    }
    for plain in ["go on", "a\n\n---\nrule", "```\ncode\n```"] {
        assert_eq!(super::next::as_written(plain), plain);
    }
}
