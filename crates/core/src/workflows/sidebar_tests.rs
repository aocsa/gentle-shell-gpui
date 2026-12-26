use super::sidebar::*;
use super::*;
use serde_json::json;

const COMMIT: &str = "abcdefabcdefabcdefabcdefabcdefabcdefabcd";

fn run(edit: impl FnOnce(&mut Value)) -> Snapshot {
    let mut value = json!({"id":"a","seq":3,"attempts":{},"artifacts":{},
    "run":{"goal":"G","status":"waiting_approval","node":"gate","template":{
        "entry":"draft","limits":{"maxAttemptsPerNode":3},"nodes":[
        {"id":"draft","type":"agent","label":"Draft","next":{"success":"gate"}},
        {"id":"gate","type":"approval","label":"Check",
            "next":{"approved":"ship","rework":"draft","rejected":"end"}},
        {"id":"ship","type":"agent","label":"Ship","next":{"success":"end"}},
        {"id":"end","type":"terminal"}]}}});
    edit(&mut value);
    serde_json::from_value(value).unwrap()
}

fn implementation(stage: &str) -> Snapshot {
    run(|v| {
        v["run"]["status"] = json!("running");
        v["run"]["template"]["implementation"] = json!(true);
        v["implementation"] = json!({"stage":stage,"phase":0,
            "phases":[{"title":"First"},{"title":"Second"}]});
    })
}

fn optimization(stage: &str) -> Snapshot {
    run(|v| {
        v["run"]["status"] = json!("running");
        v["run"]["template"]["optimization"] = json!(true);
        v["optimization"] = json!({"stage":stage});
    })
}

fn keys(steps: &[&'static str]) -> Vec<Label> {
    steps.iter().map(|key| Label::Key(key)).collect()
}

#[test]
fn each_state_awaits_at_most_one_thing() {
    type Edit = fn(&mut Value);
    const NOTHING: Option<&str> = Some("workflows.session.nothing");
    let cases: [(Edit, Option<&str>); 11] = [
        (|_| {}, Some("workflows.waitDecision")),
        (
            |v| v["questions"] = json!(["Why?"]),
            Some("workflows.waitAnswers"),
        ),
        (
            |v| v["run"]["template"]["nodes"][1]["type"] = json!("items"),
            Some("workflows.waitTopics"),
        ),
        (
            |v| {
                v["run"]["status"] = json!("running");
                v["run"]["node"] = json!("draft");
            },
            Some("workflows.session.awaitStep"),
        ),
        (
            |v| {
                v["run"]["status"] = json!("running");
                v["run"]["node"] = json!("draft");
                v["attempt"] = json!("x");
            },
            NOTHING,
        ),
        (
            |v| {
                v["run"]["status"] = json!("paused");
                v["reason"] = json!("operator pause");
            },
            Some("workflows.paused"),
        ),
        (|v| v["run"]["status"] = json!("completed"), NOTHING),
        (|v| v["run"]["status"] = json!("failed"), NOTHING),
        (
            |v| v["implementation"] = json!({"parent":{"runId":"o"}}),
            NOTHING,
        ),
        (
            |v| {
                v["implementation"] =
                    json!({"status":"awaiting_approval","offer":{"commit":COMMIT,"checks":"d"}})
            },
            Some("workflows.implWaitApproval"),
        ),
        // A state this app does not know claims nothing.
        (|v| v["run"]["status"] = json!("warming"), None),
    ];
    for (i, (edit, expected)) in cases.into_iter().enumerate() {
        assert_eq!(run(edit).awaited(), expected, "case {i}");
    }
}

#[test]
fn a_benchmark_run_awaits_its_own_choice() {
    let picking =
        run(|v| v["optimization"] = json!({"status":"picking","stage":"pick","list":"l"}));
    assert_eq!(picking.awaited(), Some("workflows.optWaitPick"));
}

#[test]
fn a_node_workflow_lists_its_template_path_and_its_other_routes() {
    let next = run(|_| {}).upcoming();
    assert_eq!(next.lead, "workflows.session.nextIfAhead");
    assert_eq!(next.steps, [Label::Name("Ship".into())]);
    assert_eq!(
        next.routes,
        [
            ("rejected".to_owned(), None),
            ("rework".to_owned(), Some("Draft".to_owned()))
        ]
    );
    // Only routes leave a review gate: nothing is promised.
    let gate = run(|v| {
        v["run"]["template"]["nodes"][1] =
            json!({"id":"gate","type":"review-gate","next":{"finish":"end","choose":"draft"}});
    })
    .upcoming();
    assert_eq!(gate.lead, "workflows.session.nextRoutes");
    assert!(gate.steps.is_empty());
    assert_eq!(gate.routes.len(), 2);
    let last = run(|v| v["run"]["node"] = json!("ship")).upcoming();
    assert_eq!(last.lead, "workflows.session.nextEnd");
    assert!(last.steps.is_empty() && last.routes.is_empty());
    let lost = run(|v| v["run"]["node"] = json!("gone")).upcoming();
    assert_eq!(lost, Upcoming::default());
}

#[test]
fn a_skipped_review_step_is_not_announced() {
    let next = run(|v| v["review"] = json!({"skipped":["ship: nothing to do"]})).upcoming();
    // Going ahead now ends the run; its other routes stay listed.
    assert_eq!(next.lead, "workflows.session.nextEnd");
    assert!(next.steps.is_empty() && next.routes.len() == 2);
}

#[test]
fn an_implementation_lists_the_usual_stages_and_the_next_phase() {
    let next = implementation("work").upcoming();
    assert_eq!(next.lead, "workflows.session.nextUsual");
    let mut steps = keys(&[
        "workflows.implStageMerge",
        "workflows.implStageCheck",
        "workflows.implStageReview",
        "workflows.implStageApproval",
        "workflows.implStageAdvance",
    ]);
    steps.push(Label::Name("Second".into()));
    assert_eq!(next.steps, steps);
    assert_eq!(next.notes, ["workflows.session.nextRework"]);
    let mut last = implementation("advance");
    last.implementation["phase"] = json!(1);
    assert_eq!(
        last.upcoming().steps,
        keys(&["workflows.session.nextBranch"])
    );
    for stage in ["", "warp", "measure"] {
        let unknown = implementation(stage).upcoming();
        assert_eq!(unknown, Upcoming::default(), "{stage}");
    }
}

#[test]
fn a_benchmark_run_lists_its_stages_as_possibilities() {
    let build = "workflows.optStageBuild";
    let measure = "workflows.optStageMeasure";
    let approval = "workflows.implStageApproval";
    let deliver = "workflows.optStageDeliver";
    for (stage, steps) in [
        (
            "baseline",
            &[
                "workflows.optStageAnalysis",
                "workflows.optStagePick",
                build,
                measure,
                approval,
                deliver,
            ][..],
        ),
        (
            "analysis",
            &["workflows.optStagePick", build, measure, approval, deliver],
        ),
        ("pick", &[build, measure, approval, deliver]),
        ("build", &[measure, approval, deliver]),
        ("measure", &[approval, deliver]),
        ("approval", &[deliver]),
        ("deliver", &[]),
    ] {
        let next = optimization(stage).upcoming();
        assert_eq!(next.lead, "workflows.session.nextUsual", "{stage}");
        assert_eq!(next.steps, keys(steps), "{stage}");
        assert_eq!(next.notes, ["workflows.session.nextWins"]);
    }
    // A change under review was measured already.
    let mut reviewing = optimization("build");
    reviewing.optimization["current"] = json!({"measured":{"decision":"won"}});
    assert_eq!(reviewing.upcoming().steps, keys(&[approval, deliver]));
    assert_eq!(optimization("later").upcoming(), Upcoming::default());
}

#[test]
fn a_run_that_ended_or_is_driven_elsewhere_claims_no_step() {
    for status in ["completed", "cancelled", "failed"] {
        for mut s in [implementation("work"), optimization("pick"), run(|_| {})] {
            s.run.status = status.into();
            let next = s.upcoming();
            assert_eq!(next.lead, "workflows.session.nextNone", "{status}");
            assert!(next.steps.is_empty() && next.routes.is_empty() && next.notes.is_empty());
        }
    }
    let child = run(|v| v["implementation"] = json!({"parent":{"runId":"o"},"stage":"work"}));
    assert_eq!(child.upcoming().lead, "workflows.session.nextOwner");
    assert!(child.upcoming().steps.is_empty());
    let unknown = run(|v| v["run"]["status"] = json!("warming"));
    assert_eq!(unknown.upcoming(), Upcoming::default());
}

#[test]
fn each_of_the_six_workflows_has_its_kind_and_name() {
    let kind = |template: Value| serde_json::from_value::<Template>(template).unwrap().kind();
    let template = |extra: Value| {
        let mut t = json!({"entry":"a","nodes":[],"limits":{"maxAttemptsPerNode":1}});
        for (key, value) in extra.as_object().unwrap() {
            t[key] = value.clone();
        }
        t
    };
    for (extra, expected, name) in [
        (
            json!({"implementation":true}),
            Kind::Implementation,
            Some("workflows.implName"),
        ),
        (
            json!({"review":true,"repository":"read"}),
            Kind::LocalReview,
            Some("workflows.importLocal"),
        ),
        (
            json!({"optimization":true}),
            Kind::Optimization,
            Some("workflows.optName"),
        ),
        (
            json!({"planning":true}),
            Kind::Planning,
            Some("workflows.importPlanning"),
        ),
        (
            json!({"review":true,"repository":"pull-request"}),
            Kind::PullRequest,
            Some("workflows.importPr"),
        ),
        (
            json!({"nodes":[{"id":"p","type":"publish"}]}),
            Kind::Publish,
            Some("workflows.importPush"),
        ),
        (json!({}), Kind::Other, None),
    ] {
        let found = kind(template(extra));
        assert_eq!((found, found.name_key()), (expected, name));
    }
    let named: Template = serde_json::from_value(template(json!({"name":"Mine"}))).unwrap();
    assert_eq!(named.name.as_deref(), Some("Mine"));
}

#[test]
fn stage_labels_keep_empty_and_unknown_apart() {
    for (stage, key) in [
        ("breakdown", "workflows.implStageBreakdown"),
        ("work", "workflows.implStageWork"),
        ("merge", "workflows.implStageMerge"),
        ("check", "workflows.implStageCheck"),
        ("measure", "workflows.implStageMeasure"),
        ("review", "workflows.implStageReview"),
        ("approval", "workflows.implStageApproval"),
        ("advance", "workflows.implStageAdvance"),
        ("", "workflows.implUnknown"),
    ] {
        assert_eq!(implementation_stage(stage), Some(key), "{stage}");
    }
    for (stage, key) in [
        ("baseline", "workflows.optStageBaseline"),
        ("analysis", "workflows.optStageAnalysis"),
        ("pick", "workflows.optStagePick"),
        ("build", "workflows.optStageBuild"),
        ("measure", "workflows.optStageMeasure"),
        ("approval", "workflows.implStageApproval"),
        ("deliver", "workflows.optStageDeliver"),
        ("", "workflows.implUnknown"),
    ] {
        assert_eq!(optimization_stage(stage), Some(key), "{stage}");
    }
    assert_eq!(implementation_stage("deliver"), None);
    assert_eq!(optimization_stage("work"), None);
}

#[test]
fn only_what_the_snapshot_holds_is_listed_as_produced() {
    assert!(run(|_| {}).produced().is_empty());
    let built = run(|v| {
        v["artifacts"] = json!({"plan":"text"});
        v["implementation"] = json!({"branch":"gw/a","approved":"c1",
            "approvals":[{"phase":"First","commit":"c1"},{"phase":"Second","commit":"c2"}],
            "offer":{"commit":COMMIT,"checks":"d"},"status":"awaiting_approval"});
    });
    // An approval the branch never moved to is not called produced.
    assert_eq!(
        built.produced(),
        [
            Made::Artifact("plan".into()),
            Made::Approved("First".into(), "c1".into()),
            Made::Branch("gw/a".into()),
            Made::Offered(COMMIT.into()),
        ]
    );
    let measured = run(|v| {
        v["optimization"] = json!({"outcome":"delivered","branch":"gw/o",
            "proposals":[{"id":"p1","title":"Cache"}],
            "changes":[{"id":"p1","kept":true},{"id":"p2","kept":false},{"id":"p3"}]});
    });
    assert_eq!(
        measured.produced(),
        [
            Made::Change("p1 Cache".into(), Some(true)),
            Made::Change("p2".into(), Some(false)),
            Made::Change("p3".into(), None),
            Made::Branch("gw/o".into()),
        ]
    );
    let shared = run(|v| {
        v["pushed"] = json!(true);
        v["posting"] = json!({"phase":"public"});
        v["fixes"] = json!([{}, {}]);
        v["run"]["status"] = json!("completed");
        v["run"]["template"]["planning"] = json!(true);
        v["structured"] = json!({"proposal":{"sections":[{}, {}, {}]}});
    });
    assert_eq!(
        shared.produced(),
        [
            Made::Sections(3),
            Made::Pushed,
            Made::ReviewPosted,
            Made::FixRounds(2),
        ]
    );
    let nothing = run(|v| {
        v["optimization"] = json!({"outcome":"nothing_won","branch":"gw/o"});
    });
    assert_eq!(nothing.produced(), [Made::NothingWon]);
}

fn marks(s: &Snapshot, events: &[Event]) -> Vec<(Label, Mark)> {
    s.steps(events)
        .into_iter()
        .map(|step| (step.label, step.mark))
        .collect()
}

fn named(name: &str) -> Label {
    Label::Name(name.into())
}

#[test]
fn a_template_lists_every_step_once_with_its_mark() {
    use Mark::*;
    let at_gate = run(|v| v["attempts"] = json!({"draft":1}));
    assert_eq!(
        marks(&at_gate, &[]),
        [
            (named("Draft"), Done),
            (named("Check"), Current),
            (named("Ship"), Upcoming)
        ]
    );
    // Nothing is to come after the end, and a step never run is not done.
    for status in ["completed", "cancelled", "failed"] {
        let ended = run(|v| {
            v["run"]["status"] = json!(status);
            v["run"]["node"] = json!("end");
            v["attempts"] = json!({"draft":1});
        });
        assert_eq!(
            marks(&ended, &[]),
            [
                (named("Draft"), Done),
                (named("Check"), Skipped),
                (named("Ship"), Skipped)
            ],
            "{status}"
        );
    }
    let skipped = run(|v| v["review"] = json!({"skipped":["ship: nothing to do"]}));
    assert_eq!(marks(&skipped, &[])[2], (named("Ship"), Skipped));
}

#[test]
fn an_implementation_lists_done_phases_this_phases_stages_and_what_comes_later() {
    use Mark::*;
    let key = Label::Key;
    assert_eq!(
        marks(&implementation("check"), &[]),
        [
            (key("workflows.session.stageBreakdown"), Done),
            (key("workflows.session.stageWork"), Done),
            (key("workflows.session.stageMerge"), Done),
            (key("workflows.implStageCheck"), Current),
            (key("workflows.session.stageReview"), Upcoming),
            (key("workflows.session.stageApproval"), Upcoming),
            (key("workflows.session.stageAdvance"), Upcoming),
            (named("Second"), Upcoming),
        ]
    );
    let mut last = implementation("advance");
    last.implementation["phase"] = json!(1);
    let steps = marks(&last, &[]);
    assert_eq!(steps[0], (named("First"), Done));
    assert_eq!(
        steps.last().unwrap(),
        &(key("workflows.session.nextBranch"), Upcoming)
    );
    // A stage this app does not know is all that is claimed.
    assert_eq!(
        marks(&implementation("warp"), &[]),
        [(named("warp"), Current)]
    );
    assert_eq!(
        marks(&implementation(""), &[]),
        [(key("workflows.implUnknown"), Current)]
    );
    let mut ended = implementation("advance");
    ended.run.status = "cancelled".into();
    ended.implementation["phase"] = json!(1);
    assert_eq!(
        marks(&ended, &[]),
        [(named("First"), Done), (named("Second"), Skipped)]
    );
    ended.run.status = "completed".into();
    assert_eq!(
        marks(&ended, &[]),
        [(named("First"), Done), (named("Second"), Done)]
    );
}

#[test]
fn a_benchmark_run_words_its_later_stages_as_to_come() {
    use Mark::*;
    let key = Label::Key;
    assert_eq!(
        marks(&optimization("pick"), &[]),
        [
            (key("workflows.session.optBaseline"), Done),
            (key("workflows.session.optAnalysis"), Done),
            (key("workflows.optStagePick"), Current),
            (key("workflows.session.optBuild"), Upcoming),
            (key("workflows.session.optMeasure"), Upcoming),
            (key("workflows.session.stageApproval"), Upcoming),
            (key("workflows.session.optDeliver"), Upcoming),
        ]
    );
    // A change under review was measured already.
    let mut reviewing = optimization("build");
    reviewing.optimization["current"] = json!({"measured":{"decision":"won"}});
    assert_eq!(
        marks(&reviewing, &[])[4],
        (key("workflows.session.optMeasure"), Done)
    );
    assert_eq!(
        marks(&optimization("later"), &[]),
        [(named("later"), Current)]
    );
    let mut ended = optimization("deliver");
    ended.run.status = "completed".into();
    assert!(marks(&ended, &[]).is_empty());
}

#[test]
fn an_output_belongs_to_a_step_only_where_the_run_names_it() {
    let s = run(|_| {});
    for (output, step) in [
        ("draft", Some("draft")),
        ("draft · notes.md", Some("draft")),
        ("plan", None),
        ("drafts", None),
        ("research/api.md", None),
    ] {
        assert_eq!(s.output_step(output), step, "{output}");
    }
    let planning = run(|v| {
        v["run"]["template"]["planning"] = json!(true);
        v["run"]["template"]["nodes"] = json!([
            {"id":"architecture","next":{"success":"research"}},
            {"id":"research","type":"fanout","next":{"success":"design"}},
            {"id":"design","type":"fanout","next":{"success":"end"}}]);
    });
    for (output, step) in [
        ("research/api.md", Some("research")),
        ("api.md", Some("design")),
        ("architecture.md", Some("architecture")),
        ("request.md", None),
    ] {
        assert_eq!(planning.output_step(output), step, "{output}");
    }
}

#[test]
fn live_work_is_the_latest_calls_as_reported() {
    let calls = json!([
        [{"name":"repo_read","path":"a.rs"},{"name":"repo_search","pattern":"reset","path":"src"}],
        [{"name":"repo_list"},{"name":"repo_search","query":"retry"},{"name":"repo_read","path":"b.rs"}]
    ]);
    assert_eq!(
        recent_calls(&calls, 4),
        [
            ("repo_read", "b.rs"),
            ("repo_search", "retry"),
            ("repo_list", ""),
            ("repo_search", "reset")
        ]
    );
    assert!(recent_calls(&Value::Null, 4).is_empty());
    assert!(recent_calls(&json!([[{}]]), 4).is_empty());
}

#[test]
fn a_state_the_service_names_differently_claims_nothing() {
    let unknown = run(|v| v["run"]["status"] = json!("warming"));
    assert!(unknown.awaited().is_none());
    assert_eq!(unknown.upcoming(), Upcoming::default());
    for stage in ["", "warp"] {
        assert_eq!(implementation(stage).upcoming(), Upcoming::default());
    }
}

#[test]
fn a_step_off_the_way_ahead_is_listed_only_once_the_run_takes_it() {
    use Mark::*;
    let branching = |node: &'static str| {
        run(move |v| {
            v["run"]["node"] = json!(node);
            v["attempts"] = json!({"draft":1});
            v["run"]["template"]["nodes"][1]["next"] = json!({"approved":"ship","rework":"fix"});
            v["run"]["template"]["nodes"]
                .as_array_mut()
                .unwrap()
                .insert(
                    2,
                    json!({"id":"fix","label":"Fix","next":{"success":"gate"}}),
                );
        })
    };
    assert_eq!(
        marks(&branching("gate"), &[]),
        [
            (named("Draft"), Done),
            (named("Check"), Current),
            (named("Ship"), Upcoming)
        ]
    );
    assert_eq!(marks(&branching("fix"), &[])[2], (named("Fix"), Current));
}

#[test]
fn history_names_the_step_of_each_event_it_can_match() {
    let events: Vec<Event> = serde_json::from_value(json!([
        {"seq":1,"kind":"success"},{"seq":2,"kind":"rework"},{"seq":3,"kind":"warped"},
        {"seq":4,"kind":"success"},{"seq":9,"kind":"approved"}
    ]))
    .unwrap();
    let mut s = run(|_| {});
    s.seq = 4;
    let lines: Vec<_> = s
        .history_lines(&events)
        .into_iter()
        .map(|(step, kind)| (step, kind.to_owned()))
        .collect();
    let said = |step: Option<&str>, kind: &str| (step.map(str::to_owned), kind.to_owned());
    assert_eq!(
        lines,
        [
            said(Some("Draft"), "success"),
            said(Some("Check"), "rework"),
            said(None, "warped"),
            said(Some("Draft"), "success"),
        ]
    );
    for (kind, key) in [
        ("success", Some("workflows.session.didFinish")),
        ("approved", Some("workflows.session.didApprove")),
        ("rework", Some("workflows.session.didRework")),
        ("warped", None),
    ] {
        assert_eq!(result_key(kind), key, "{kind}");
    }
    // The template's version, only when it says one.
    assert_eq!(s.run.template.version.as_u64(), None);
}

#[test]
fn only_moved_approvals_and_merged_tasks_are_behind_an_implementation() {
    let with = |edit: fn(&mut Value)| {
        let mut s = implementation("approval");
        s.implementation["tasks"] = json!([{"id":"a"},{"id":"b"}]);
        s.implementation["units"] = json!([]);
        s.implementation["pending"] = json!([]);
        edit(&mut s.implementation);
        s
    };
    assert_eq!(with(|_| {}).merged_tasks().len(), 2);
    for edit in [
        (|i| i["pending"] = json!(["b"])) as fn(&mut Value),
        |i| i["units"] = json!([{"task":"a","step":"done"}]),
        |i| i["tasks"] = json!([]),
        |i| {
            i.as_object_mut().unwrap().remove("pending");
        },
    ] {
        assert!(with(edit).merged_tasks().is_empty());
    }
    let approved = with(|i| {
        i["approvals"] = json!([{"commit":"a"},{"commit":"b"}]);
        i["approved"] = json!("a");
    });
    assert_eq!(approved.moved_approvals().len(), 1);
}
