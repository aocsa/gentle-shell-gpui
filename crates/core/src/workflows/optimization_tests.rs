use super::implementation::Question;
use super::optimization::*;
use super::*;
use serde_json::{Value, json};

const COMMIT: &str = "0123456789abcdef0123456789abcdef01234567";

fn change(id: &str, decision: &str, checks: &str, diff: Value) -> Value {
    let units = if diff.is_null() {
        json!([])
    } else {
        json!([{"name":"latency","before":100,"after":80,"diffPct":diff,"noisePct":0,"decision":decision}])
    };
    json!({"id":id,"title":id,"checks":checks,"decision":decision,"kept":decision == "won","units":units})
}

fn run(edit: impl FnOnce(&mut Value)) -> Snapshot {
    let mut value = json!({"id":"o","seq":6,"attempts":{},"artifacts":{},
    "run":{"goal":"Faster","status":"waiting_approval","node":"optimize","template":{
        "optimization":true,"repository":"read","entry":"optimize","limits":{"maxAttemptsPerNode":1},
        "nodes":[{"id":"optimize","type":"optimization","next":{"success":"done"}},{"id":"done","type":"terminal"}]}},
    "optimization":{"status":"awaiting_approval","stage":"approval","kept":COMMIT,
        "offer":{"commit":COMMIT,"checks":"digest","changes":["p1"]},
        "changes":[change("p1","won","passed",json!(20)),change("p2","lost","passed",json!(-12.5))]}});
    edit(&mut value);
    serde_json::from_value(value).unwrap()
}

#[test]
fn only_an_offer_of_measured_wins_can_be_approved() {
    let ticket = run(|_| {}).opt_approvable().expect("a kept win");
    assert_eq!((ticket.id.as_str(), ticket.seq), ("o", 6));
    assert_eq!(run(|_| {}).opt_offer(), Some(ticket.clone()));
    for (key, value) in [("commit", "f".repeat(40)), ("checks", "other".into())] {
        let other = run(|v| {
            v["optimization"]["offer"][key] = json!(value);
            v["optimization"]["kept"] = v["optimization"]["offer"]["commit"].clone();
        });
        assert_ne!(other.opt_approvable().unwrap(), ticket, "{key}");
    }
    // Shown, so it can be answered with another round, but never approved.
    let edits: [fn(&mut Value); 8] = [
        |o| o["offer"]["changes"] = json!(["p2"]),
        |o| o["offer"]["changes"] = json!(["p1", "p9"]),
        |o| o["offer"]["changes"] = json!([]),
        |o| o["changes"][0]["decision"] = json!("unresolved"),
        |o| o["changes"][0]["kept"] = json!(false),
        |o| o["changes"][0]["checks"] = json!("failed"),
        |o| o["kept"] = json!("e".repeat(40)),
        |o| _ = o.as_object_mut().unwrap().remove("changes"),
    ];
    for edit in edits {
        let s = run(|v| edit(&mut v["optimization"]));
        assert_eq!(s.opt_approvable(), None);
        assert!(s.opt_offer().is_some());
    }
    let edits: [fn(&mut Value); 5] = [
        |v| v["optimization"]["status"] = json!("paused"),
        |v| v["run"]["status"] = json!("paused"),
        |v| v["optimization"]["offer"]["commit"] = json!("HEAD"),
        |v| v["optimization"]["offer"]["checks"] = json!(""),
        |v| v["optimization"] = json!("new shape"),
    ];
    for edit in edits {
        let s = run(edit);
        assert_eq!((s.opt_offer(), s.opt_approvable()), (None, None));
    }
}

#[test]
fn a_list_a_question_and_the_controls_follow_the_status() {
    let picking = run(|v| {
        v["optimization"] = json!({"status":"picking","list":"abc"});
    });
    assert_eq!(picking.pick_list(), Some("abc"));
    assert_eq!(picking.waiting_label(), "workflows.optWaitPick");
    assert_eq!(picking.actions(), ["runs.pause", "runs.cancel"]);
    assert_eq!(run(|_| {}).pick_list(), None);
    assert_eq!(run(|_| {}).waiting_label(), "workflows.implWaitApproval");
    let asking = run(|v| {
        v["optimization"] =
            json!({"status":"asking","question":{"id":"q1","kind":"baseline","reason":"noisy"}});
    });
    assert_eq!(
        asking.opt_question(),
        Some(Question {
            id: "q1".into(),
            kind: "baseline".into(),
            reason: "noisy".into()
        })
    );
    assert_eq!(asking.waiting_label(), "workflows.implAsking");
    for (status, actions) in [
        ("running", vec!["runs.pause", "runs.cancel"]),
        ("paused", vec!["runs.resume", "runs.cancel"]),
        ("completed", vec![]),
        ("later", vec![]),
    ] {
        assert_eq!(
            run(|v| v["run"]["status"] = json!(status)).actions(),
            actions,
            "{status}"
        );
    }
    let unknown = run(|v| v["optimization"] = json!({"status":"later","list":"abc"}));
    assert_eq!(
        (unknown.pick_list(), unknown.waiting_label()),
        (None, "workflows.waitDecision")
    );
}

#[test]
fn nothing_unresolved_is_ever_called_a_gain() {
    let of = |decision: &str, checks: &str, diff: Value| {
        verdict(&change("p", decision, checks, diff), None)
    };
    assert_eq!(of("won", "passed", json!(20)), Verdict::Faster);
    assert_eq!(of("lost", "passed", json!(-12.5)), Verdict::Slower);
    // Better, but short of the bar the proposal named: neither faster nor slower.
    assert_eq!(of("lost", "passed", json!(3)), Verdict::BelowBar);
    assert_eq!(of("lost", "passed", Value::Null), Verdict::Slower);
    assert_eq!(of("unresolved", "passed", json!(1)), Verdict::TooClose);
    assert_eq!(
        of("no_number", "failed", Value::Null),
        Verdict::FailedChecks
    );
    assert_eq!(of("no_number", "passed", Value::Null), Verdict::NoNumber);
    assert_eq!(of("not_built", "failed", Value::Null), Verdict::NotBuilt);
    assert_eq!(
        of("sideways", "passed", json!(50)),
        Verdict::Other("sideways".into())
    );
    let unit = |decision: &str, diff: f64| {
        verdict(
            &change("p", "lost", "passed", json!(1)),
            Some(&json!({"decision":decision,"diffPct":diff})),
        )
    };
    assert_eq!(unit("won", 30.), Verdict::Faster);
    assert_eq!(unit("unresolved", 30.), Verdict::TooClose);
    assert_eq!(unit("high_variance", 30.), Verdict::TooNoisy);
    assert_eq!(unit("lost", 3.), Verdict::BelowBar);
    assert_eq!(unit("no_number", 30.), Verdict::NoNumber);
    // A change that was not decided on a measurement lends no unit a verdict.
    let won = json!({"decision":"won","diffPct":30});
    assert_eq!(
        verdict(&change("p", "unresolved", "passed", json!(1)), Some(&won)),
        Verdict::TooClose
    );
    assert_eq!(
        verdict(&change("p", "not_built", "failed", Value::Null), Some(&won)),
        Verdict::NotBuilt
    );
}

#[test]
fn numbers_show_the_value_that_changed() {
    // The service's diffPct is positive when better; what is shown is how the
    // value moved from before to after.
    assert_eq!(value_change("lower", 20.), -20.);
    assert_eq!(value_change("higher", 20.), 20.);
    assert_eq!(percent_change(-20.), "-20.0%");
    assert_eq!(percent_change(12.54), "+12.5%");
    for none in [0., -0.04, 0.04] {
        assert_eq!(percent_change(none), "0.0%");
    }
    for (value, shown) in [
        (100., "100"),
        (80.5, "80.5"),
        (0.000123456789, "0.000123457"),
        (1234567.89, "1234570"),
        (12.0000001, "12"),
    ] {
        assert_eq!(number(value), shown);
    }
}

#[test]
fn new_fields_of_a_newer_service_are_kept_readable() {
    let value = json!({"status":"running","checksOn":"this machine","identical":true,"waiting":{"for":"box"},
        "none":null,"long":"x".repeat(900)});
    let fields = unknown_fields(&value, &["status"]);
    let find = |key: &str| fields.iter().find(|f| f.0 == key).map(|f| f.1.as_str());
    assert_eq!(find("checksOn"), Some("this machine"));
    assert_eq!(find("identical"), Some("true"));
    assert_eq!(find("waiting"), Some(r#"{"for":"box"}"#));
    assert_eq!((find("status"), find("none")), (None, None));
    assert_eq!(find("long").unwrap().chars().count(), 501);
    assert!(unknown_fields(&json!("text"), &[]).is_empty());
}

#[test]
fn the_runs_that_build_changes_are_recognised_and_never_wait_for_the_user() {
    let child = run(|v| {
        v["run"]["goal"] = json!("Optimization change p1: faster");
        v.as_object_mut().unwrap().remove("optimization");
        v["implementation"] = json!({"status":"awaiting_approval","phases":[{"id":"change"}],
            "offer":{"commit":COMMIT,"checks":"c","omits":[],"results":[]}});
    });
    assert!(child.builds_change());
    assert_eq!(child.actions(), [] as [&str; 0]);
    assert_eq!(child.waiting_label(), "workflows.optChildWaiting");
    // An ordinary goal, or another shape, is the user's own run.
    for (goal, phase) in [
        ("Add values", "change"),
        ("Optimization change p1: faster", "goal"),
    ] {
        let other = run(|v| {
            v.as_object_mut().unwrap().remove("optimization");
            v["run"]["goal"] = json!(goal);
            v["implementation"] = json!({"phases":[{"id":phase}]});
        });
        assert!(!other.builds_change(), "{goal} {phase}");
    }
    let summary = |id: &str, goal: &str, template: &str, status: &str| {
        serde_json::from_value::<Summary>(
            json!({"id":id,"goal":goal,"template":template,"status":status}),
        )
        .unwrap()
    };
    assert!(built_change("Optimization change p12: title"));
    assert!(!built_change("Optimization change of plans"));
    let mut runs = vec![
        summary("new", "g", "Benchmark optimization", "completed"),
        summary(
            "child",
            "Optimization change p1: faster",
            "Implementation",
            "waiting_approval",
        ),
        summary("mine", "Add values", "Implementation", "waiting_approval"),
    ];
    assert_eq!(default_run(&runs).unwrap().id, "mine");
    order_runs(&mut runs);
    assert_eq!(
        runs.iter().map(|r| r.id.as_str()).collect::<Vec<_>>(),
        ["mine", "child", "new"]
    );
}

fn bench() -> Bench<'static> {
    Bench {
        goal: "Make it faster",
        repository: if cfg!(windows) { r"C:\repo" } else { "/repo" },
        checks: "make test",
        benchmark: "make bench",
        unit: "ms",
        runs: "3",
        noise: "20",
        ..Default::default()
    }
}

#[test]
fn a_benchmark_run_is_asked_for_as_the_service_accepts_it() {
    assert_eq!(
        bench().params(),
        Some(
            json!({"goal":"Make it faster","repository":bench().repository,"checks":[{"command":"make test"}],
            "benchmark":{"command":"make bench"},"metric":{"unit":"ms","better":"lower"},"runs":3,"maxNoisePct":20.0})
        )
    );
    let full = Bench {
        setup: "make deps",
        higher: true,
        unit: "req/s",
        runs: " 20 ",
        noise: "0.5",
        host: Some(" box-1.lab "),
        template: Some(("benchmark-optimization", 1)),
        ..bench()
    };
    let params = full.params().unwrap();
    assert_eq!(params["setup"], json!([{"command":"make deps"}]));
    assert_eq!(params["metric"], json!({"unit":"req/s","better":"higher"}));
    assert_eq!(
        (&params["runs"], &params["maxNoisePct"]),
        (&json!(20), &json!(0.5))
    );
    assert_eq!(
        (&params["host"], &params["template"], &params["version"]),
        (
            &json!("box-1.lab"),
            &json!("benchmark-optimization"),
            &json!(1)
        )
    );
    let many = "true\n".repeat(32);
    for bad in [
        Bench {
            goal: " ",
            ..bench()
        },
        Bench {
            repository: "relative",
            ..bench()
        },
        Bench {
            checks: " \n",
            ..bench()
        },
        Bench {
            checks: &many,
            setup: "true",
            ..bench()
        },
        Bench {
            benchmark: " ",
            ..bench()
        },
        Bench {
            benchmark: "one\ntwo",
            ..bench()
        },
        Bench {
            unit: "",
            ..bench()
        },
        Bench {
            unit: "mill seconds",
            ..bench()
        },
        Bench {
            unit: &"m".repeat(33),
            ..bench()
        },
        Bench {
            runs: "2",
            ..bench()
        },
        Bench {
            runs: "21",
            ..bench()
        },
        Bench {
            runs: "3.5",
            ..bench()
        },
        Bench {
            noise: "0",
            ..bench()
        },
        Bench {
            noise: "101",
            ..bench()
        },
        Bench {
            noise: "NaN",
            ..bench()
        },
        Bench {
            host: Some(""),
            ..bench()
        },
        Bench {
            host: Some("me@box"),
            ..bench()
        },
        Bench {
            host: Some("-oProxyCommand=x"),
            ..bench()
        },
        Bench {
            host: Some(&"h".repeat(65)),
            ..bench()
        },
    ] {
        assert_eq!(bad.params(), None);
    }
    for unit in ["µs", "%", "MB_s", "req/s"] {
        assert!(Bench { unit, ..bench() }.params().is_some(), "{unit}");
    }
}
