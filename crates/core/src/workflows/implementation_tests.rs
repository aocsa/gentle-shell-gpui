use super::implementation::*;
use super::*;
use serde_json::{Value, json};

const COMMIT: &str = "0123456789abcdef0123456789abcdef01234567";

fn raw() -> Value {
    let results = json!([{"name":"setup-1","code":0,"stopped":null},{"name":"check-1","code":0,"stopped":null,"output":"ok"}]);
    json!({"id":"a","seq":7,"attempts":{},"artifacts":{},
    "run":{"goal":"Add values","status":"waiting_approval","node":"implement","template":{
        "implementation":true,"repository":"read","entry":"implement",
        "limits":{"maxTransitions":10,"maxAttemptsPerNode":1,"budgetUsd":1},
        "nodes":[{"id":"implement","type":"implementation","next":{"success":"done"}},{"id":"done","type":"terminal"}]}},
    "implementation":{"status":"awaiting_approval","stage":"approval","phase":0,
        "phases":[{"id":"core","title":"Core"}],"branch":"gw/a","round":1,"roundLimit":5,
        "commands":[{"name":"setup-1","command":"make deps","setup":true},{"name":"check-1","argv":["node","--test"]}],
        "results":results,"offer":{"phase":"core","commit":COMMIT,"checks":"abc","omits":[],"results":results},
        "approvals":[],"merges":[],"feedback":[],"agents":[],"units":[],"pending":[]}})
}

fn run(change: impl FnOnce(&mut Value)) -> Snapshot {
    let mut value = raw();
    change(&mut value);
    serde_json::from_value(value).unwrap()
}

#[test]
fn approval_is_bound_to_commit_and_checks_and_needs_every_check_passing() {
    let ticket = run(|_| {}).approvable().expect("passing offer");
    assert_eq!((ticket.id.as_str(), ticket.seq), ("a", 7));
    assert_eq!(run(|_| {}).offer(), Some(ticket.clone()));
    for (key, value) in [("commit", "f".repeat(40)), ("checks", "other".into())] {
        let other = run(|v| v["implementation"]["offer"][key] = json!(value));
        assert_ne!(other.approvable().unwrap(), ticket, "{key}");
    }
    // Failing, stopped, missing, unknown and malformed results can be sent back, never approved.
    let changes: [fn(&mut Value); 9] = [
        |o| o["results"][1]["code"] = json!(1),
        |o| o["results"][1]["code"] = Value::Null,
        |o| o["results"][0]["code"] = json!(2),
        |o| o["results"][1]["stopped"] = json!("timeout"),
        |o| _ = o["results"][1].as_object_mut().unwrap().remove("stopped"),
        |o| _ = o["results"].as_array_mut().unwrap().pop(),
        |o| o["results"] = json!([]),
        |o| o["omits"] = json!("nothing"),
        |o| o["results"] = json!("passed"),
    ];
    for change in changes {
        let s = run(|v| change(&mut v["implementation"]["offer"]));
        assert_eq!(s.approvable(), None);
        assert!(s.offer().is_some());
    }
    for commands in [
        Value::Null,
        json!([]),
        json!([{"name":"setup-1","setup":true}]),
        json!([{"command":"x"}]),
    ] {
        let s = run(|v| v["implementation"]["commands"] = commands);
        assert_eq!(s.approvable(), None);
    }
    assert_eq!(
        run(|v| _ = v["implementation"]["offer"]["results"]
            .as_array_mut()
            .unwrap()
            .pop())
        .missing_checks(),
        ["check-1"]
    );
    // No offer at all outside the approval wait, or without a usable commit and checks.
    let changes: [fn(&mut Value); 6] = [
        |v| v["implementation"]["status"] = json!("paused"),
        |v| v["implementation"]["status"] = json!("later"),
        |v| v["run"]["status"] = json!("paused"),
        |v| v["implementation"]["offer"]["commit"] = json!("HEAD"),
        |v| v["implementation"]["offer"]["checks"] = json!(""),
        |v| v["implementation"] = json!("new shape"),
    ];
    for change in changes {
        let s = run(change);
        assert_eq!((s.offer(), s.approvable()), (None, None));
    }
}

#[test]
fn controls_and_status_follow_the_run_and_unknown_states_degrade() {
    let s = run(|_| {});
    assert_eq!(s.actions(), ["runs.pause", "runs.cancel"]);
    assert_eq!(s.waiting_label(), "workflows.implWaitApproval");
    for (status, expected) in [
        ("running", vec!["runs.pause", "runs.cancel"]),
        ("paused", vec!["runs.resume", "runs.cancel"]),
        ("completed", vec![]),
        ("cancelled", vec![]),
        ("later", vec![]),
    ] {
        assert_eq!(
            run(|v| v["run"]["status"] = json!(status)).actions(),
            expected
        );
    }
    let asking = run(|v| {
        v["implementation"]["status"] = json!("asking");
        v["implementation"]["question"] =
            json!({"id":"q1","kind":"rounds","reason":"not clean","extra":[1]});
    });
    assert_eq!(asking.waiting_label(), "workflows.implAsking");
    assert_eq!(
        asking.question(),
        Some(Question {
            id: "q1".into(),
            kind: "rounds".into(),
            reason: "not clean".into()
        })
    );
    assert_eq!(asking.offer(), None);
    assert_eq!(s.question(), None);
    let bare = run(|v| v["implementation"] = json!({"status":"later"}));
    assert_eq!(bare.waiting_label(), "workflows.waitDecision");
    assert_eq!(bare.running_agents(), 0);
    assert_eq!(bare.left_out(), None);
    assert_eq!(bare.unmerged_files(), (vec![], false));
}

#[test]
fn task_states_read_like_the_terminal() {
    let s = run(|v| {
        v["implementation"]["units"] = json!([
            {"task":"a","step":"implement"},{"task":"b","step":"write_tests"},{"task":"c","step":"done"},
            {"task":"d","step":"implement"},{"task":"e","step":"write_tests"},{"task":"f","step":"polish"}]);
        v["implementation"]["pending"] = json!(["g"]);
        v["implementation"]["agents"] = json!([
            {"action":"1","type":"implement","task":"a"},{"action":"2","type":"write_tests","task":"b"},
            {"action":"3","type":"review","reviewer":"race"},{"action":"4","type":"check"}]);
    });
    for (id, state) in [
        ("a", TaskState::Implementing),
        ("b", TaskState::WritingTests),
        ("c", TaskState::Done),
        ("d", TaskState::WaitingImplement),
        ("e", TaskState::WaitingTests),
        ("f", TaskState::Other("polish".into())),
        ("g", TaskState::NotStarted),
        ("h", TaskState::Merged),
    ] {
        assert_eq!(s.task_state(id), state, "{id}");
    }
    assert_eq!(s.running_agents(), 3);
    let unknown = run(|v| {
        _ = v["implementation"]
            .as_object_mut()
            .unwrap()
            .remove("pending")
    });
    assert_eq!(unknown.task_state("h"), TaskState::Other(String::new()));
}

#[test]
fn an_offer_names_what_it_leaves_out_and_files_that_were_not_merged() {
    let other = "a".repeat(40);
    let s = run(|v| {
        v["implementation"]["approvals"] = json!([{"phase":"core","commit":COMMIT}]);
        v["implementation"]["offer"]["omits"] = json!([COMMIT, other]);
        v["implementation"]["merges"] = json!([
            {"outOfScope":[{"task":"a","path":"extra","type":"directory"}],"ignored":[]},
            {"outOfScope":[],"ignored":[{"task":"b","path":"x.log","type":"file"},{"odd":true}]}]);
    });
    assert_eq!(
        s.left_out().unwrap(),
        [(COMMIT.to_string(), Some("core".into())), (other, None)]
    );
    assert_eq!(
        s.unmerged_files(),
        (
            vec![
                ("extra".into(), "a".into(), false),
                ("x.log".into(), "b".into(), true),
                (String::new(), String::new(), true)
            ],
            false
        )
    );
    // The service keeps 10 merge reports of 200 entries: a full list may be cut.
    let full = run(|v| {
        v["implementation"]["merges"] =
            json!([{"ignored": vec![json!({"path":"p","task":"a"}); 200]}]);
    });
    assert!(full.unmerged_files().1);
    let many = run(|v| v["implementation"]["merges"] = json!(vec![json!({}); 10]));
    assert!(many.unmerged_files().1);
}

#[test]
fn creation_takes_one_command_per_line_and_refuses_what_the_service_would() {
    assert_eq!(
        commands(" npm ci \n\n\tnode --test\r\n  "),
        [
            json!({"command":"npm ci"}),
            json!({"command":"node --test"})
        ]
    );
    let repo = if cfg!(windows) { r"C:\repo" } else { "/repo" };
    assert_eq!(
        create_params("Goal", repo, "make test", " \n", None, None),
        Some(json!({"goal":"Goal","repository":repo,"checks":[{"command":"make test"}]}))
    );
    assert_eq!(
        create_params(
            "Goal",
            repo,
            "make test",
            "make deps",
            Some("plan-1"),
            Some(("implementation", 2))
        ),
        Some(
            json!({"goal":"Goal","repository":repo,"checks":[{"command":"make test"}],
            "setup":[{"command":"make deps"}],"planning":"plan-1","template":"implementation","version":2})
        )
    );
    let many = "true\n".repeat(32);
    assert!(create_params("g", repo, &many, "", None, None).is_some());
    for (goal, repository, checks, setup) in [
        (" ", repo, "true", ""),
        (&*"g".repeat(32_769), repo, "true", ""),
        ("g", "relative", "true", ""),
        ("g", repo, "", "true"),
        ("g", repo, " \n ", ""),
        ("g", repo, &*"x".repeat(8193), ""),
        ("g", repo, "a\0b", ""),
        ("g", repo, &*many, "true"),
    ] {
        assert_eq!(
            create_params(goal, repository, checks, setup, None, None),
            None
        );
    }
}

#[test]
fn comments_follow_the_service_limits() {
    for ok in ["x", "two\n\tlines", &"é".repeat(4096)] {
        assert!(valid_feedback(ok));
    }
    for bad in [
        "",
        " \n",
        &"x".repeat(4097),
        "a\rb",
        "a\u{1b}",
        "a\u{202e}",
        "a\u{2028}",
        &"😀".repeat(2049),
    ] {
        assert!(!valid_feedback(bad), "{bad:?}");
    }
}

#[test]
fn checks_commands_and_planning_runs_are_read_literally() {
    assert!(passed(&json!({"code":0,"stopped":null})));
    for bad in [
        json!({"code":1,"stopped":null}),
        json!({"code":0,"stopped":"timeout"}),
        json!({"code":0}),
        json!({"code":"0","stopped":null}),
        json!(null),
    ] {
        assert!(!passed(&bad), "{bad}");
    }
    let s = run(|_| {});
    assert_eq!(s.command_line("setup-1"), "make deps");
    assert_eq!(s.command_line("check-1"), "node --test");
    assert_eq!(s.command_line("nothing"), "");
    let plan = |status: &str, planning: bool, structured: Value| {
        run(|v| {
            v["run"]["status"] = json!(status);
            v["run"]["template"]["planning"] = json!(planning);
            v["structured"] = structured;
        })
        .finished_planning()
    };
    assert!(plan("completed", true, json!({"proposal":{}})));
    assert!(!plan("running", true, json!({"proposal":{}})));
    assert!(!plan("completed", false, json!({"proposal":{}})));
    assert!(!plan("completed", true, json!({})));
}

#[test]
fn runs_that_wait_come_first_then_running_in_service_order() {
    let runs = |statuses: &[(&str, &str)]| -> Vec<Summary> {
        statuses
            .iter()
            .map(|(id, status)| {
                serde_json::from_value(json!({"id":id,"goal":"g","status":status})).unwrap()
            })
            .collect()
    };
    let ids = |runs: &[Summary]| runs.iter().map(|r| r.id.clone()).collect::<Vec<_>>();
    let mut mixed = runs(&[
        ("done", "completed"),
        ("go", "running"),
        ("ask", "waiting_approval"),
        ("held", "paused"),
        ("new", "later"),
        ("go2", "running"),
        ("ask2", "waiting_approval"),
    ]);
    assert_eq!(default_run(&mixed).unwrap().id, "ask");
    order_runs(&mut mixed);
    assert_eq!(
        ids(&mixed),
        ["ask", "ask2", "held", "go", "go2", "done", "new"]
    );
    // Nothing waits: the newest, even when a running one sorts above it.
    let quiet = runs(&[("done", "completed"), ("go", "running")]);
    assert_eq!(default_run(&quiet).unwrap().id, "done");
    assert!(default_run(&[]).is_none());
}

#[test]
fn a_run_summary_may_name_its_workflow() {
    let name = |extra: Value| {
        let mut run = json!({"id":"a","goal":"g","status":"running"});
        if !extra.is_null() {
            run["template"] = extra;
        }
        serde_json::from_value::<Summary>(run).unwrap().template
    };
    assert_eq!(name(json!("PR review")).as_deref(), Some("PR review"));
    for absent in [Value::Null, json!({"name":"x"}), json!(3)] {
        assert_eq!(name(absent), None);
    }
}

#[test]
fn reviewers_with_nothing_to_report_are_named_together() {
    let s = run(|v| {
        v["implementation"]["reviews"] = json!({"race":[{"severity":"note"}],"legibility":[],
            "duplication":[],"odd":"text"});
    });
    assert_eq!(s.clean_reviewers(), ["duplication", "legibility"]);
    assert!(run(|_| {}).clean_reviewers().is_empty());
}
