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
fn the_expected_input_is_what_each_state_asks() {
    type Edit = fn(&mut Value);
    let cases: [(Edit, &[&str]); 16] = [
        (
            |_| {},
            &["workflows.waitDecision", "workflows.session.doDecide"],
        ),
        (
            |v| v["questions"] = json!(["Why?"]),
            &["workflows.waitAnswers", "workflows.session.doQuestions"],
        ),
        (
            |v| v["run"]["template"]["nodes"][1]["type"] = json!("items"),
            &["workflows.waitTopics", "workflows.session.doTopics"],
        ),
        (
            |v| v["run"]["template"]["nodes"][1]["type"] = json!("loop"),
            &["workflows.waitDecision", "workflows.session.doRounds"],
        ),
        (
            |v| {
                v["run"]["status"] = json!("running");
                v["run"]["node"] = json!("draft");
            },
            &["workflows.session.doStep"],
        ),
        (
            |v| {
                v["run"]["status"] = json!("running");
                v["run"]["node"] = json!("draft");
                v["attempt"] = json!("x");
            },
            &["workflows.session.nothing"],
        ),
        (
            |v| {
                v["run"]["status"] = json!("paused");
                v["reason"] = json!("operator pause");
            },
            &["workflows.paused", "workflows.session.doResume"],
        ),
        (
            |v| {
                v["run"]["status"] = json!("paused");
                v["reason"] = json!("held");
                v["run"]["node"] = json!("ship");
                v["run"]["template"]["nodes"][2]["type"] = json!("publish");
            },
            &["workflows.paused", "workflows.session.doReconcile"],
        ),
        (
            |v| v["run"]["status"] = json!("paused"),
            &["workflows.paused", "workflows.session.doSee"],
        ),
        (
            |v| v["run"]["status"] = json!("completed"),
            &["workflows.session.nothing"],
        ),
        (
            |v| v["run"]["status"] = json!("cancelled"),
            &["workflows.session.nothing"],
        ),
        (
            |v| v["run"]["status"] = json!("failed"),
            &["workflows.session.nothing"],
        ),
        (
            |v| v["run"]["status"] = json!("warming"),
            &["workflows.session.unreported"],
        ),
        (
            |v| v["implementation"] = json!({"parent":{"runId":"o"}}),
            &["workflows.optChild"],
        ),
        (
            |v| {
                v["implementation"] =
                    json!({"status":"awaiting_approval","offer":{"commit":COMMIT,"checks":"d"}})
            },
            &["workflows.implWaitApproval", "workflows.session.doOffer"],
        ),
        (
            |v| v["implementation"] = json!({"question":{"id":"q","reason":"r"}}),
            &["workflows.implAsking", "workflows.session.doRetry"],
        ),
    ];
    for (i, (edit, expected)) in cases.into_iter().enumerate() {
        assert_eq!(run(edit).expected(), expected, "case {i}");
    }
}

#[test]
fn a_benchmark_run_and_a_review_ask_for_their_own_input() {
    let asking = |optimization: Value| run(|v| v["optimization"] = optimization).expected();
    assert_eq!(
        asking(json!({"status":"picking","list":"l"})),
        ["workflows.optWaitPick", "workflows.session.doPick"]
    );
    assert_eq!(
        asking(json!({"status":"awaiting_approval","offer":{"commit":COMMIT,"checks":"d"}})),
        ["workflows.implWaitApproval", "workflows.session.doOptOffer"]
    );
    assert_eq!(
        asking(json!({"status":"asking","question":{"id":"q","reason":"r"}})),
        ["workflows.implAsking", "workflows.session.doRetry"]
    );
    let gate = |node: &str, local: bool| {
        run(|v| {
            v["run"]["node"] = json!(node);
            v["run"]["template"]["review"] = json!(true);
            v["run"]["template"]["repository"] = json!(if local { "read" } else { "pull-request" });
            v["run"]["template"]["nodes"][1] =
                json!({"id":node,"type":"review-gate","next":{"finish":"end"}});
        })
        .expected()
    };
    assert_eq!(gate("choose", false)[1], "workflows.session.doChoose");
    assert_eq!(gate("review", false)[1], "workflows.session.doComments");
    assert_eq!(gate("review", true)[1], "workflows.session.doDrafts");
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
    assert_eq!(lost.lead, "workflows.session.nextUnreported");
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
        assert_eq!(unknown.lead, "workflows.session.nextUnreported", "{stage}");
        assert!(unknown.steps.is_empty());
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
    assert_eq!(
        optimization("later").upcoming().lead,
        "workflows.session.nextUnreported"
    );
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
    assert_eq!(unknown.upcoming().lead, "workflows.session.nextUnreported");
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
