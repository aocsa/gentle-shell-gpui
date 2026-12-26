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
        verdict(&change("p", "not_built", "failed", Value::Null), Some(&won)),
        Verdict::NotBuilt
    );
}

#[test]
fn the_difference_is_said_in_words_and_never_claims_an_unresolved_gain() {
    for (value, shown) in [
        (100., "100"),
        (80.5, "80.5"),
        (0.000123456789, "0.000123457"),
        (1234567.89, "1234570"),
        (12.0000001, "12"),
    ] {
        assert_eq!(number(value), shown);
    }
    let of = |unit: &str, better: &str, decision: &str, diff: f64| {
        let row = json!({"decision":decision,"diffPct":diff});
        difference(
            unit,
            better,
            &change("p", decision, "passed", json!(diff)),
            &row,
        )
    };
    let said = |text: &str, direction| Some((text.to_string(), direction));
    // As `gw show`: a positive diffPct is an improvement, whichever way the unit goes.
    assert_eq!(
        of("ms", "lower", "won", 20.),
        said("20%", Direction::Faster)
    );
    assert_eq!(
        of("ms", "lower", "lost", -12.5),
        said("12.5%", Direction::Slower)
    );
    for unit in ["ns", "us", "µs", "s", "sec", "seconds", "min", "h"] {
        assert_eq!(
            of(unit, "lower", "won", 2.).unwrap().1,
            Direction::Faster,
            "{unit}"
        );
    }
    // Not time: a size, a rate, or a time of which more is better.
    for (unit, better) in [
        ("MB", "lower"),
        ("req/s", "higher"),
        ("s", "higher"),
        ("points", "lower"),
    ] {
        assert_eq!(
            of(unit, better, "won", 20.).unwrap().1,
            Direction::Better,
            "{unit}"
        );
        assert_eq!(
            of(unit, better, "lost", -20.).unwrap().1,
            Direction::Worse,
            "{unit}"
        );
    }
    // Better but below the bar is still truly faster; the decision says the rest.
    assert_eq!(of("ms", "lower", "lost", 3.), said("3%", Direction::Faster));
    assert_eq!(
        of("ms", "lower", "unresolved", 1.25),
        said("1.3%", Direction::Noise)
    );
    assert_eq!(
        of("ms", "lower", "high_variance", -30.),
        said("30%", Direction::TooNoisy)
    );
    assert_eq!(
        of("ms", "lower", "sideways", 30.),
        said("30%", Direction::Unjudged)
    );
    assert_eq!(
        of("ms", "lower", "unresolved", 0.),
        said("0%", Direction::Noise)
    );
    let row = json!({"decision":"won"});
    assert_eq!(
        difference("ms", "lower", &change("p", "won", "passed", json!(1)), &row),
        None
    );
}

#[test]
fn time_units_are_told_from_the_others() {
    assert!(timed("ms", "lower") && timed("MS", "lower"));
    for (unit, better) in [
        ("ms", "higher"),
        ("m", "lower"),
        ("MB", "lower"),
        ("ms/op", "lower"),
        ("", "lower"),
    ] {
        assert!(!timed(unit, better), "{unit} {better}");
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

fn change_run(edit: impl FnOnce(&mut Value)) -> Snapshot {
    run(|v| {
        v["run"]["goal"] = json!("Optimization change p1: faster");
        v.as_object_mut().unwrap().remove("optimization");
        v["implementation"] = json!({"status":"awaiting_approval",
            "phases":[{"id":"change","title":"faster","deliverables":[],
                "goal":"Make the one change described in documents[\"proposal.json\"] to speed up what the benchmark measures."}],
            "offer":{"commit":COMMIT,"checks":"c","omits":[],"results":[]}});
        edit(v);
    })
}

#[test]
fn an_older_service_is_read_by_the_exact_shape_of_its_change_runs() {
    let child = change_run(|_| {});
    assert!(child.builds_change() && child.parent_run().is_none());
    assert_eq!(child.actions(), [] as [&str; 0]);
    assert_eq!(child.waiting_label(), "workflows.optChildWaiting");
    // A user's run whose goal merely looks like it keeps its decisions.
    let edits: [fn(&mut Value); 7] = [
        |v| v["run"]["goal"] = json!("Optimization change p1: something else"),
        |v| v["run"]["goal"] = json!("Add values"),
        |v| v["implementation"]["phases"][0]["id"] = json!("goal"),
        |v| v["implementation"]["phases"][0]["goal"] = json!("Optimization change p1: faster"),
        |v| v["implementation"]["phases"] = json!([{"id":"change"},{"id":"more"}]),
        |v| v["implementation"]["planning"] = json!("plan"),
        |v| v["implementation"]["review"] = json!({"run":"r"}),
    ];
    for edit in edits {
        let other = change_run(edit);
        assert!(!other.builds_change());
        assert_eq!(other.actions(), ["runs.pause", "runs.cancel"]);
    }
}

#[test]
fn a_service_that_names_parents_is_believed() {
    // Named: a change run whatever its goal and phases say.
    let child = change_run(|v| {
        v["run"]["goal"] = json!("Anything");
        v["implementation"]["phases"] = json!([]);
        v["implementation"]["parent"] = json!({"runId":"o","changeId":"p2"});
    });
    assert!(child.builds_change());
    assert_eq!(child.parent_run(), Some("o"));
    assert_eq!(child.actions(), [] as [&str; 0]);
    for odd in [
        json!(null),
        json!("o"),
        json!({"runId":""}),
        json!({"changeId":"p1"}),
    ] {
        assert_eq!(
            change_run(|v| v["implementation"]["parent"] = odd).parent_run(),
            None
        );
    }
    // Once the service is known to name them, its silence means a user's run.
    let mut silent = change_run(|_| {});
    silent.parents_named = true;
    assert!(!silent.builds_change());
}

#[test]
fn change_runs_are_listed_under_their_optimization_and_never_wait() {
    let summary = |id: &str, status: &str, parent: Option<&str>| {
        let mut run = json!({"id":id,"goal":"g","status":status,"template":"Implementation"});
        if let Some(parent) = parent {
            run["parentRunId"] = json!(parent);
        }
        serde_json::from_value::<Summary>(run).unwrap()
    };
    let mut runs = vec![
        summary("done", "completed", None),
        summary("c2", "waiting_approval", Some("opt")),
        summary("opt", "running", None),
        summary("c1", "completed", Some("opt")),
        summary("lost", "running", Some("gone")),
        summary("ask", "waiting_approval", None),
    ];
    assert_eq!(default_run(&runs).unwrap().id, "ask");
    order_runs(&mut runs);
    assert_eq!(
        runs.iter().map(|r| r.id.as_str()).collect::<Vec<_>>(),
        ["ask", "opt", "c2", "c1", "lost", "done"]
    );
    // Its word replaces the guess from the goal for every run of that list.
    let mut guessed = summary("mine", "waiting_approval", None);
    guessed.goal = "Optimization change p1: x".into();
    assert_eq!(
        default_run(&[summary("done", "completed", None), guessed])
            .unwrap()
            .id,
        "done"
    );
    let mut named = summary("mine", "waiting_approval", None);
    named.goal = "Optimization change p1: x".into();
    assert_eq!(
        default_run(&[summary("c", "completed", Some("o")), named])
            .unwrap()
            .id,
        "mine"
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

#[test]
fn protected_files_an_identical_output_and_where_checks_run_are_asked_for() {
    let params = Bench {
        setup: "make deps",
        protect: " bench/\n./data/golden.txt\n\nnotes with spaces.md ",
        same_output: " make checksum ",
        host: Some("box"),
        checks_here: true,
        ..bench()
    }
    .params()
    .unwrap();
    assert_eq!(
        params["protect"],
        json!(["bench", "data/golden.txt", "notes with spaces.md"])
    );
    assert_eq!(params["sameOutput"], json!({"command":"make checksum"}));
    assert_eq!(
        params["checks"],
        json!([{"command":"make test","local":true}])
    );
    assert_eq!(
        params["setup"],
        json!([{"command":"make deps","local":true}])
    );
    // On this machine everything runs here already.
    let here = Bench {
        checks_here: true,
        ..bench()
    }
    .params()
    .unwrap();
    assert_eq!(here["checks"], json!([{"command":"make test"}]));
    for key in ["protect", "sameOutput"] {
        assert!(here.get(key).is_none(), "{key}");
    }
    let many = "a\n".repeat(65);
    for protect in [
        "/abs",
        "../x",
        "a/../b",
        "a//b",
        ".git/config",
        "a/.GIT",
        "*.txt",
        "a?b",
        "a\\b",
        ":x",
        ".",
        &*many,
    ] {
        assert_eq!(Bench { protect, ..bench() }.params(), None, "{protect}");
    }
    assert!(
        Bench {
            protect: &"a\n".repeat(64),
            ..bench()
        }
        .params()
        .is_some()
    );
    for same_output in ["one\ntwo", "a\0b", &*"x".repeat(8193)] {
        assert_eq!(
            Bench {
                same_output,
                ..bench()
            }
            .params(),
            None
        );
    }
}

#[test]
fn other_output_bytes_are_named_as_such() {
    let mut differs = change("p", "no_number", "passed", Value::Null);
    differs["output"] = json!("different");
    assert_eq!(verdict(&differs, None), Verdict::OutputDiffers);
    differs["output"] = json!("identical");
    assert_eq!(verdict(&differs, None), Verdict::NoNumber);
}

#[test]
fn other_output_is_never_a_gain_whatever_else_the_change_says() {
    // The engine sends `no_number`; no decision or unit beside it may win over `output`.
    for decision in ["no_number", "won", "lost", "unresolved"] {
        let mut differs = change("p", decision, "passed", json!(20));
        differs["output"] = json!("different");
        let unit = &differs["units"][0];
        assert_eq!(
            verdict(&differs, None),
            Verdict::OutputDiffers,
            "{decision}"
        );
        assert_eq!(
            verdict(&differs, Some(unit)),
            Verdict::OutputDiffers,
            "{decision}"
        );
        assert_eq!(
            difference("ms", "lower", &differs, unit),
            None,
            "{decision}"
        );
    }
    let kept = run(|v| v["optimization"]["changes"][0]["output"] = json!("different"));
    assert_eq!(kept.opt_approvable(), None);
    assert!(kept.opt_offer().is_some());
    let same = run(|v| v["optimization"]["changes"][0]["output"] = json!("identical"));
    assert!(same.opt_approvable().is_some());
}

#[test]
fn the_target_alone_says_whether_it_is_this_machine() {
    for (o, expected) in [
        (json!({"target":"local"}), Machine::Here),
        (
            json!({"target":"ssh","host":"gpu-box"}),
            Machine::Ssh("gpu-box"),
        ),
        // An alias may be any name.
        (
            json!({"target":"ssh","host":"local"}),
            Machine::Ssh("local"),
        ),
        // The earlier shape held the alias in `target`.
        (json!({"target":"gpu-box"}), Machine::Ssh("gpu-box")),
        (json!({"target":"ssh"}), Machine::Ssh("ssh")),
        (json!({}), Machine::Unknown),
    ] {
        assert_eq!(measured_on(&o), expected, "{o}");
    }
}

#[test]
fn leftovers_are_read_as_the_service_wrote_them() {
    let written = [
        "gpu-box:/tmp/gw-bench-1a2b",
        "gpu-box:/tmp/gw-bench-1a2b may remain: permission denied: locked",
        "Folder /home/me/.gentle-workflows/work/x could not be removed: busy",
    ];
    assert_eq!(leftovers(&json!(written)), written);
    assert_eq!(leftovers(&json!(null)), Vec::<String>::new());
    assert_eq!(leftovers(&json!(["a", 1])), ["a"]);
}

#[test]
fn a_win_the_reviewers_object_to_is_measured_but_never_kept() {
    let mut not_clean = change("p", "won_not_clean", "passed", json!(20));
    not_clean["units"][0]["decision"] = json!("won");
    let unit = not_clean["units"][0].clone();
    assert_eq!(verdict(&not_clean, None), Verdict::NotClean);
    assert_eq!(verdict(&not_clean, Some(&unit)), Verdict::NotClean);
    // Its numbers are real, and each is worded as its own unit was judged.
    assert_eq!(
        difference("ms", "lower", &not_clean, &unit),
        Some(("20%".into(), Direction::Faster))
    );
    let mut noise = unit.clone();
    noise["decision"] = json!("unresolved");
    assert_eq!(
        difference("ms", "lower", &not_clean, &noise),
        Some(("20%".into(), Direction::Noise))
    );
    let kept = run(|v| v["optimization"]["changes"][0]["decision"] = json!("won_not_clean"));
    assert_eq!(kept.opt_approvable(), None);
}

#[test]
fn a_measured_win_that_is_not_yet_recorded_is_said_to_be_only_that() {
    let building = |edit: fn(&mut Value)| {
        let mut o = json!({"stage":"build","current":{"id":"p1","measured":{"decision":"won"}}});
        edit(&mut o);
        o
    };
    for (status, o, expected) in [
        ("running", building(|_| {}), Some(Standing::Reviewing)),
        ("paused", building(|_| {}), Some(Standing::Reviewing)),
        (
            "waiting_approval",
            building(|o| o["current"]["unclean"] = json!({"findings":[]})),
            Some(Standing::Objected),
        ),
        (
            "running",
            building(|o| o["current"]["skipped"] = json!(true)),
            Some(Standing::Skipped),
        ),
        ("cancelled", building(|_| {}), Some(Standing::NotKept)),
        (
            "cancelled",
            building(|o| o["current"]["unclean"] = json!({})),
            Some(Standing::NotKept),
        ),
        ("completed", building(|_| {}), Some(Standing::NotKept)),
        // The reviewed commit is being measured again: these are another commit's numbers.
        ("running", building(|o| o["stage"] = json!("measure")), None),
        // Not a win, not measured, and an older service.
        (
            "running",
            building(|o| o["current"]["measured"]["decision"] = json!("lost")),
            None,
        ),
        (
            "running",
            building(|o| o["current"] = json!({"id":"p1"})),
            None,
        ),
        ("running", json!({"stage":"build"}), None),
    ] {
        assert_eq!(current_standing(status, &o), expected, "{status} {o}");
    }
}

#[test]
fn each_unit_of_a_change_that_is_not_kept_is_worded_by_its_own_decision() {
    // A real run: one unit won, the other was too noisy, so nothing was kept.
    let units = json!([
        {"name":"groups16","before":4.806,"after":0.99,"diffPct":79.4,"noisePct":2,"decision":"won"},
        {"name":"groups256","noisePct":48.5,"decision":"high_variance"},
        {"name":"small","before":100,"after":98.7,"diffPct":1.3,"noisePct":2,"decision":"unresolved"}]);
    let change = json!({"decision":"unresolved","kept":false,"checks":"passed","units":units});
    let of = |i: usize| verdict(&change, Some(&change["units"][i]));
    let said = |i: usize| difference("ms", "lower", &change, &change["units"][i]);
    assert_eq!(of(0), Verdict::Uncounted);
    assert_eq!(said(0), Some(("79.4%".into(), Direction::Faster)));
    assert_eq!((of(1), said(1)), (Verdict::TooNoisy, None));
    assert_eq!(of(2), Verdict::TooClose);
    assert_eq!(said(2), Some(("1.3%".into(), Direction::Noise)));
    // Objections keep their words for what was faster; other units say their own.
    let mut not_clean = change.clone();
    not_clean["decision"] = json!("won_not_clean");
    let of = |i: usize| verdict(&not_clean, Some(&not_clean["units"][i]));
    assert_eq!(
        (of(0), of(1), of(2)),
        (Verdict::NotClean, Verdict::TooNoisy, Verdict::TooClose)
    );
    // The change as a whole is still only unresolved.
    assert_eq!(verdict(&change, None), Verdict::TooClose);
}

#[test]
fn an_uncounted_and_a_noisy_unit_are_said_in_both_languages() {
    let catalog = crate::locale::Catalog::builtin();
    for (key, english, spanish) in [
        (
            "workflows.optFasterUncounted",
            "Faster, not counted",
            "Más rápido, no cuenta",
        ),
        (
            "workflows.optBetterUncounted",
            "Better, not counted",
            "Mejor, no cuenta",
        ),
        (
            "workflows.optNoisy",
            "Too noisy to judge",
            "Demasiado ruido para juzgar",
        ),
    ] {
        assert_eq!(catalog.text("en", key), english);
        assert_eq!(catalog.text("es", key), spanish);
    }
}

#[test]
fn only_a_duration_that_should_drop_is_asked_to_be_faster() {
    for (unit, better, key) in [
        ("ms", "lower", "workflows.session.barFaster"),
        ("s", "lower", "workflows.session.barFaster"),
        ("ms", "higher", "workflows.session.barImprove"),
        ("MB", "lower", "workflows.session.barImprove"),
        ("ops", "higher", "workflows.session.barImprove"),
        ("", "", "workflows.session.barImprove"),
    ] {
        assert_eq!(bar_key(unit, better), key, "{unit} {better}");
    }
}

#[test]
fn the_files_a_command_names_are_the_ones_agents_may_not_change() {
    let named = |commands: &[&str]| super::optimization::named_files(commands);
    assert_eq!(
        named(&[
            "python3 bench/run.py --size 12.5",
            "./tool.sh data/a.txt | tee out"
        ]),
        ["bench/run.py", "tool.sh", "data/a.txt"]
    );
    assert_eq!(
        named(&["python3 wordcount.py", "python3 wordcount.py --top 3"]),
        ["wordcount.py"]
    );
    assert!(
        named(&[
            "make -s bench",
            "cargo bench --bench=v1",
            "curl https://x.org/a.txt"
        ])
        .is_empty()
    );
}

#[test]
fn ideas_that_all_touch_a_protected_file_name_it() {
    let run = |rejected: serde_json::Value, proposals: serde_json::Value| -> super::Snapshot {
        serde_json::from_value(
            serde_json::json!({"id":"a","seq":1,"attempts":{},"artifacts":{},
            "run":{"goal":"g","status":"waiting_approval","node":"optimize",
                "template":{"entry":"optimize","limits":{"maxAttemptsPerNode":1},"nodes":[
                {"id":"optimize","type":"optimization"}]}},
            "optimization":{"status":"picking","list":"l","proposals":proposals,
                "rejected":rejected}}),
        )
        .unwrap()
    };
    let held = |file: &str| {
        serde_json::json!({"title":"x","reason":format!("{file}: protected: your benchmark \
            or same-output command names it, or you named it with protect")})
    };
    let both = serde_json::json!([held("a.py"), held("a.py"), held("b.py")]);
    assert_eq!(
        run(both, serde_json::json!([])).protected_from_ideas(),
        ["a.py", "b.py"]
    );
    // Another reason among them, or an idea to pick: nothing to explain.
    let mixed = serde_json::json!([held("a.py"), {"title":"y","reason":"no gain expected"}]);
    assert!(
        run(mixed, serde_json::json!([]))
            .protected_from_ideas()
            .is_empty()
    );
    let some = run(
        serde_json::json!([held("a.py")]),
        serde_json::json!([{"id":"p1"}]),
    );
    assert!(some.protected_from_ideas().is_empty());
}
