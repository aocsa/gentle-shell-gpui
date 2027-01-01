use super::fix::*;
use super::*;
use serde_json::{Value, json};

fn review(change: impl FnOnce(&mut Value)) -> Snapshot {
    let mut value = json!({"id":"r","seq":9,"attempts":{},"artifacts":{},
    "run":{"goal":"Review add","status":"waiting_approval","node":"review","template":{
        "review":true,"repository":"read","entry":"choose","limits":{"maxAttemptsPerNode":3},
        "nodes":[{"id":"choose","type":"review-gate","next":{"launch":"reviewers"}},
            {"id":"reviewers","type":"fanout","next":{"success":"review"}},
            {"id":"review","type":"review-gate","next":{"choose":"choose","finish":"finish"}},
            {"id":"finish","type":"terminal"}]}},
    "localReview":{"withheld":[{"path":"model.dat","reason":"LFS pointer"},
        {"path":"moved.txt","oldPath":"keys.txt","reason":"looks like a secret"}]}});
    change(&mut value);
    serde_json::from_value(value).unwrap()
}

fn round(run: &str, status: &str, comments: Value) -> Value {
    json!({"run":run,"branch":format!("gw/{run}"),"base":"b".repeat(40),"status":status,
        "comments":comments,"leftOut":[]})
}

#[test]
fn fixes_start_only_from_a_review_at_rest_without_an_open_round() {
    assert!(review(|_| {}).can_fix());
    assert!(review(|v| v["run"]["node"] = json!("choose")).can_fix());
    assert!(review(|v| v["run"]["status"] = json!("completed")).can_fix());
    for status in ["running", "paused", "cancelled", "later"] {
        assert!(
            !review(|v| v["run"]["status"] = json!(status)).can_fix(),
            "{status}"
        );
    }
    assert!(!review(|v| v["attempt"] = json!("a")).can_fix());
    let pull = review(|v| {
        v["run"]["template"]["repository"] = json!("pull-request");
        v.as_object_mut().unwrap().remove("localReview");
    });
    assert!(!pull.can_fix());
    let open = review(|v| {
        v["fixes"] = json!([
            round("x", "completed", json!([])),
            round("y", "open", json!([]))
        ]);
    });
    assert_eq!((open.can_fix(), open.open_fix()), (false, Some("y")));
    let over = review(|v| v["fixes"] = json!([round("x", "cancelled", json!([]))]));
    assert_eq!((over.can_fix(), over.open_fix()), (true, None));
}

#[test]
fn a_comment_shows_the_latest_round_that_took_it() {
    let s = review(|v| {
        v["fixes"] = json!([
            round(
                "x",
                "completed",
                json!([{"id":1,"state":"not_addressed"},{"id":2,"state":"open"}])
            ),
            round(
                "y",
                "completed",
                json!([{"id":1,"state":"addressed_by_agents","fileChanged":false}])
            ),
        ]);
    });
    let (of, comment) = s.comment_fix(&json!(1)).unwrap();
    assert_eq!(
        (&of["run"], &comment["state"]),
        (&json!("y"), &json!("addressed_by_agents"))
    );
    assert_eq!(s.comment_fix(&json!(2)).unwrap().0["run"], "x");
    assert!(s.comment_fix(&json!(3)).is_none());
    assert!(
        review(|v| v["fixes"] = json!("new shape"))
            .comment_fix(&json!(1))
            .is_none()
    );
}

#[test]
fn round_counts_keep_states_apart_and_name_unknown_ones() {
    let comments = json!([{"state":"not_delivered"},{"state":"addressed_by_agents"},
        {"state":"later"},{"state":"not_addressed"},{"state":"addressed_by_agents"},{"state":"open"}]);
    let count = |state: &str, n| (state.to_string(), n);
    assert_eq!(
        fix_counts(&round("x", "completed", comments)),
        [
            count("addressed_by_agents", 2),
            count("not_addressed", 1),
            count("not_delivered", 1),
            count("open", 1),
            count("later", 1)
        ]
    );
}

#[test]
fn comments_on_withheld_files_cannot_be_fixed() {
    let s = review(|_| {});
    for (file, why) in [
        ("model.dat", Some("LFS pointer")),
        ("keys.txt", Some("looks like a secret")),
        ("moved.txt", Some("looks like a secret")),
        ("src/app.py", None),
        ("", None),
    ] {
        assert_eq!(
            s.withheld(&json!({"placement":{"file":file}})),
            why,
            "{file}"
        );
    }
    assert_eq!(s.withheld(&json!({"placement":{"kind":"general"}})), None);
}

fn fix_run(change: impl FnOnce(&mut Value)) -> Snapshot {
    let mut value = json!({"id":"f","seq":4,"attempts":{},"artifacts":{},
        "run":{"goal":"Fix review comments: Review add","status":"completed","node":"done",
            "repository":{"root":"/work","head":"b".repeat(40),"branch":"feature"},
            "template":{"implementation":true,"entry":"implement","limits":{"maxAttemptsPerNode":1},"nodes":[]}},
        "implementation":{"status":"completed","branch":"gw/f","approved":"c".repeat(40),
            "review":{"run":"r","comments":[1,2],"leftOut":[]}}});
    change(&mut value);
    serde_json::from_value(value).unwrap()
}

#[test]
fn a_finished_fix_run_that_delivered_something_can_be_reviewed() {
    let s = fix_run(|_| {});
    assert_eq!(s.fix_of(), Some("r"));
    let base = "b".repeat(40);
    assert_eq!(s.result_review(), Some(("/work", "gw/f", base.as_str())));
    for change in [
        |v: &mut Value| v["run"]["status"] = json!("cancelled"),
        |v: &mut Value| v["run"]["status"] = json!("running"),
        // Nothing was changed: there is nothing to review.
        |v: &mut Value| v["implementation"]["approved"] = json!("b".repeat(40)),
        |v: &mut Value| v["implementation"]["branch"] = Value::Null,
        |v: &mut Value| _ = v["run"].as_object_mut().unwrap().remove("repository"),
        |v: &mut Value| {
            _ = v["implementation"]
                .as_object_mut()
                .unwrap()
                .remove("review")
        },
    ] {
        assert_eq!(fix_run(change).result_review(), None);
    }
    assert_eq!(
        fix_run(|v| v["implementation"]["review"] = json!("odd")).fix_of(),
        None
    );
    assert_eq!(s.delivered(), None);
    let late = fix_run(|v| {
        v["run"]["status"] = json!("cancelled");
        v["implementation"]["delivered"] = json!("d".repeat(40));
    });
    assert_eq!(late.delivered(), Some("d".repeat(40).as_str()));
}

#[test]
fn a_fix_run_is_asked_for_with_its_comments_and_checks() {
    assert_eq!(
        fix_params("r", &[2, 1], "make test\n\nmake lint", "", None),
        Some(json!({"review":"r","comments":[2,1],
            "checks":[{"command":"make test"},{"command":"make lint"}]}))
    );
    assert_eq!(
        fix_params("r", &[1], "true", "make deps", Some(("implementation", 2))),
        Some(
            json!({"review":"r","comments":[1],"checks":[{"command":"true"}],
            "setup":[{"command":"make deps"}],"template":"implementation","version":2})
        )
    );
    let many: Vec<u64> = (1..=513).collect();
    assert!(fix_params("r", &many[..512], "true", "", None).is_some());
    for (comments, checks, setup) in [
        (&many[..], "true", ""),
        (&[][..], "true", ""),
        (&many[..1], " \n", "true"),
        (&many[..1], &*"x".repeat(8193), ""),
        (&many[..1], &*"true\n".repeat(32), "true"),
    ] {
        assert_eq!(fix_params("r", comments, checks, setup, None), None);
    }
}

#[test]
fn a_finished_review_has_done_its_review_step() {
    let done = |s: &Snapshot| s.done(&[]).contains("review");
    assert!(!done(&review(|_| {})));
    assert!(done(&review(|v| {
        v["run"]["status"] = json!("completed");
        v["run"]["node"] = json!("finish");
    })));
    let posted = review(|v| {
        v["run"]["template"]["repository"] = json!("pull-request");
        v["run"]["status"] = json!("completed");
        v["run"]["node"] = json!("finish");
        v["posting"] = json!({"phase":"public"});
        v["reason"] = json!("Review is public; start a new run for more reviewers");
    });
    assert!(done(&posted) && posted.posted());
    assert!(!done(&review(|v| v["run"]["status"] = json!("cancelled"))));
    assert!(!review(|v| v["posting"] = json!({"phase":"public"})).posted());
}

fn reported(rows: Value, fixes: Value) -> Option<String> {
    let s = review(|v| {
        v["run"]["goal"] = json!("g");
        v["localReview"] = json!({"branch":"b","head":"h","base":"m","baseRef":"refs/heads/main",
            "commits":1,"files":1,"additions":0,"deletions":0,"withheld":[]});
        v["fixes"] = fixes;
    });
    s.local_report(&rows, &json!({"items":[],"unaccounted":[]}))
}

// The service's own case (tests/fix-rounds.test.ts).
#[test]
fn the_report_lists_comments_by_severity_then_file_and_line() {
    let row = |id: u64, severity: &str, file: &str, line: u64| {
        let placement = match (file, line) {
            ("", _) => json!({"kind":"general"}),
            (_, 0) => json!({"kind":"file","file":file}),
            _ => json!({"kind":"line","file":file,"side":"RIGHT","line":line,"start_line":line}),
        };
        json!({"id":id,"severity":severity,"title":format!("t{id}"),"body":"x","user":true,"roles":[],"placement":placement})
    };
    let rows = json!([
        row(1, "nit", "a", 1),
        row(2, "odd", "a", 1),
        row(3, "major", "b", 2),
        row(4, "major", "a", 9),
        row(5, "major", "a", 3),
        row(6, "blocking", "", 0),
        row(7, "minor", "z", 0),
        row(8, "major", "", 0),
        row(9, "major", "a", 0),
        row(10, "blocking", "z", 1),
    ]);
    let report = reported(rows, Value::Null).unwrap();
    let order: Vec<&str> = report
        .lines()
        .filter(|line| line.starts_with("### "))
        .map(|line| {
            line.rsplit_once("(comment ")
                .unwrap()
                .1
                .trim_end_matches(')')
        })
        .collect();
    assert_eq!(order, ["10", "6", "9", "5", "4", "3", "8", "7", "1", "2"]);
    assert!(
        report.contains("### 1. blocking: t10 (comment 10)\n\n"),
        "{report}"
    );
    assert!(!report.contains("## Fix rounds"), "{report}");
}

#[test]
fn the_report_tells_the_fix_rounds_before_the_comments() {
    let mut done = round(
        "x",
        "completed",
        json!([{"id":2,"title":"Subtracts","text":"addressed according to the agents, checks passed"}]),
    );
    done["commit"] = json!("c".repeat(40));
    done["leftOut"] = json!([{"id":4,"title":"Notes","reason":"not chosen"}]);
    let open = round("y", "open", json!([]));
    let report = reported(json!([]), json!([done, open])).unwrap();
    let base = "b".repeat(40);
    let expected = format!(
        "Accounted for by no reviewer: none.\n\n## Fix rounds\n\n\
         Run x: completed, delivered on `gw/x` as `{}`, from `{base}`.\n\n\
         - comment 2, Subtracts: addressed according to the agents, checks passed\n\
         - comment 4, Notes: left out, not chosen\n\n\
         Run y: open, from `{base}`.\n\nNone.\n\n## Comments (0)\n\nNone.\n",
        "c".repeat(40)
    );
    // No reviewer ran here, so the coverage says so instead.
    let expected = expected.replace("Accounted for by no reviewer: none.", "No reviewers ran.");
    assert!(report.ends_with(&expected), "{report}");
    assert_eq!(reported(json!([]), json!("new shape")), None);
    assert_eq!(reported(json!([]), json!([{"status":"open"}])), None);
}

#[test]
fn a_changed_comment_is_counted_apart() {
    let comments =
        json!([{"state":"changed"},{"state":"open"},{"state":"not_delivered"},{"state":"changed"}]);
    let count = |state: &str, n| (state.to_string(), n);
    assert_eq!(
        fix_counts(&round("x", "completed", comments)),
        [
            count("not_delivered", 1),
            count("changed", 2),
            count("open", 1)
        ]
    );
}

#[test]
fn checks_can_be_sent_to_a_host_the_service_would_accept() {
    let params = json!({"goal":"g"});
    assert_eq!(with_check_host(params.clone(), None), Some(params.clone()));
    assert_eq!(
        with_check_host(params.clone(), Some(" gpu-box ")),
        Some(json!({"goal":"g","checkHost":"gpu-box"}))
    );
    for host in ["", "me@box", "-oProxyCommand=x", "a b", &"h".repeat(65)] {
        assert_eq!(with_check_host(params.clone(), Some(host)), None, "{host}");
    }
}
