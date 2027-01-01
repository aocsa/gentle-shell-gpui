//! The session pane as a guided thread: the dock decides, the menu controls
//! the run, and opening, folding or polling never sends anything.
use super::super::{Error, WorkflowsView};
use crate::platform::workflows::fake;
use gpui_kit::{Entity, Modifiers, TestAppContext, VisualTestContext, px, size};
use serde_json::{Value, json};
use std::{cell::RefCell, rc::Rc, time::Duration};

#[path = "choose_tests.rs"]
mod chosen;
#[path = "depth_tests.rs"]
mod depth;
#[path = "goal_tests.rs"]
mod goal;
#[path = "continue_tests.rs"]
mod goes_on;
#[path = "drafts_tests.rs"]
mod kept;
#[path = "live_tests.rs"]
mod live;
#[path = "answers_tests.rs"]
mod missing;
#[path = "name_tests.rs"]
mod named;
#[path = "new_tests.rs"]
mod new;
#[path = "next_tests.rs"]
mod next;
#[path = "note_tests.rs"]
mod noted;
#[path = "reading_tests.rs"]
mod reading;
#[path = "result_tests.rs"]
mod result;
#[path = "side_tests.rs"]
mod side;
#[path = "start_tests.rs"]
mod start;
#[path = "time_tests.rs"]
mod timed;

const COMMIT: &str = "0123456789abcdef0123456789abcdef01234567";

struct Service {
    run: Value,
    events: Value,
    /// The review's comments.
    rows: Value,
    /// Its reviewers, and its changed files as the service pages them.
    catalog: Value,
    /// What `review.coverage` answers.
    coverage: Value,
    /// What `review.payload` answers instead of a bare one.
    payload: Option<Value>,
    context: String,
    /// Takes fix rounds.
    fixes: bool,
    /// Its catalog has a Local review template.
    reviews: bool,
    offline: bool,
    /// Every change asked for, without its request key.
    sent: Vec<(String, Value)>,
}

fn serve(run: Value) -> Rc<RefCell<Service>> {
    let service = Rc::new(RefCell::new(Service {
        run,
        events: json!([]),
        rows: json!([{"id":1,"revision":1,"state":"draft","severity":"major",
            "title":"Subtracts","body":"Body","roles":[],"history":[],"placement":{}}]),
        catalog: json!({"reviewers":[{"key":"tests","label":"Reviewer: Tests",
            "focus":"Tests"}],"exclude":[],"withheld":[]}),
        coverage: json!({"items":[],"unaccounted":[],"withheld":[]}),
        payload: None,
        context: "{\"files\":[]}".into(),
        fixes: false,
        reviews: false,
        offline: false,
        sent: vec![],
    }));
    let shared = service.clone();
    fake::set(move |method, params| {
        let mut s = shared.borrow_mut();
        // Only a change carries a request key.
        if params["key"].is_string() {
            let mut params = params.clone();
            params.as_object_mut().unwrap().remove("key");
            s.sent.push((method.into(), params));
            return Ok(s.run.clone());
        }
        if s.offline {
            return Err(Error::Invalid);
        }
        Ok(match method {
            "templates.catalog" if s.reviews => {
                json!([{"slug":"local-review","version":1,"builtin":false}])
            }
            "templates.get" if s.reviews && params["slug"] == "local-review" => {
                json!({"review":true,"repository":"read","entry":"choose",
                    "limits":{"maxAttemptsPerNode":3},"nodes":[
                    {"id":"choose","type":"review-gate","next":{"finish":"end"}},
                    {"id":"end","type":"terminal"}]})
            }
            "templates.catalog" => json!([{"slug":"draft","version":1,"builtin":false}]),
            "templates.get" => s.run["run"]["template"].clone(),
            "runs.list" => json!([{"id":s.run["id"],"goal":s.run["run"]["goal"],
                "status":s.run["run"]["status"]}]),
            "runs.get" => s.run.clone(),
            "runs.events" => s.events.clone(),
            "implementation.diff" if !params["id"].is_null() => {
                json!({"commit":params["commit"],"base":"b","text":"+good\n","next":null,"truncated":false})
            }
            "optimization.diff" if !params["id"].is_null() => {
                json!({"commit":s.run["optimization"]["kept"],"base":"b","text":"+80\n","next":null,
                    "truncated":false})
            }
            "implementation.records" | "optimization.records" => {
                json!({"records":[{"n":1,"kind":"turn","data":{}}],"next":null})
                    .as_object()
                    .filter(|_| params["after"] == 0)
                    .map_or_else(|| json!({"records":[],"next":null}), |page| json!(page))
            }
            "comments.list" => s.rows.clone(),
            "review.coverage" => s.coverage.clone(),
            "review.catalog" => s.catalog.clone(),
            "review.preview" => json!({"turns":1,"maxFollowing":2,"sections":[]}),
            "runs.context" => json!({"text":s.context,"next":null}),
            // The probes of a service that takes fix rounds.
            "implementation.diff" if s.fixes && params["id"].is_null() => json!({}),
            "implementation.create" if s.fixes && params["review"] == "" => {
                #[cfg(unix)]
                return Err(Error::Service("Expected a request key".into()));
                #[cfg(not(unix))]
                return Err(Error::Invalid);
            }
            "review.payload" if s.payload.is_some() => s.payload.clone().unwrap(),
            "review.payload" => json!({"target":{"repo":"a/b","number":1},"viewer":"me",
                "event":params["event"],"marker":"m","body":"m","hash":"h","comments":[]}),
            _ => return Err(Error::Invalid),
        })
    });
    service
}

/// A text workflow waiting at its gate, after its draft.
fn gate() -> Value {
    json!({"id":"a","seq":3,"attempts":{"draft":1},"artifacts":{"plan":"Draft text"},
        "history":[{"question":"Why?","answer":"Because"}],"notes":[{"note":"Keep it small"}],
        "run":{"goal":"Goal a","status":"waiting_approval","node":"gate",
            "repository":{"root":"/code/sirius","head":COMMIT,"branch":"main"},
            "template":{"name":"Text draft","entry":"draft","limits":{"maxAttemptsPerNode":3},
            "nodes":[
            {"id":"draft","type":"agent","label":"Draft","next":{"success":"gate"}},
            {"id":"gate","type":"approval","label":"Check","input":"plan",
                "next":{"approved":"ship","rework":"draft","rejected":"end"}},
            {"id":"ship","type":"agent","label":"Ship","next":{"success":"end"}},
            {"id":"end","type":"terminal"}]}}})
}

fn edit(mut run: Value, change: impl FnOnce(&mut Value)) -> Value {
    change(&mut run);
    run
}

/// One step of a Planning run, at a node of `kind`.
fn planning(kind: &str, extra: Value) -> Value {
    let mut run = json!({"id":"a","seq":3,"attempts":{},"artifacts":{},"nextTurns":0,
        "run":{"goal":"Plan","node":"gate","status":"waiting_approval","template":{
        "entry":"gate","planning":true,"limits":{"maxAttemptsPerNode":3},"nodes":[
        {"id":"gate","type":kind,"questions":true,"max":4,"input":"list",
            "next":{"confirmed":"research","rejected":"end","success":"end"}},
        {"id":"research","type":"fanout","label":"Research","next":{"success":"end"}},
        {"id":"end"}]}}});
    run.as_object_mut()
        .unwrap()
        .extend(extra.as_object().unwrap().clone());
    run
}

fn implementation() -> Value {
    let results = json!([{"name":"check-1","code":0,"stopped":null}]);
    json!({"id":"a","seq":7,"attempts":{},"artifacts":{},
    "run":{"goal":"Add values","status":"waiting_approval","node":"implement",
        "template":{"implementation":true,"entry":"implement","limits":{"maxAttemptsPerNode":1},
            "nodes":[{"id":"implement","type":"implementation","next":{"success":"done"}},
                {"id":"done","type":"terminal"}]}},
    "implementation":{"status":"awaiting_approval","stage":"approval","phase":0,
        "phases":[{"title":"Core"},{"title":"More"}],"branch":"gw/a",
        "commands":[{"name":"check-1","command":"make test"}],"agents":[],
        "offer":{"phase":"core","commit":COMMIT,"checks":"abc","omits":[],"results":results}}})
}

fn optimization(status: &str, stage: &str, extra: Value) -> Value {
    let shown = if status == "running" {
        "running"
    } else {
        "waiting_approval"
    };
    let mut o = json!({"status":status,"stage":stage,"round":1,"maxRounds":3,"kept":COMMIT,
        "proposals":[{"id":"p1","title":"Cache","files":["src/a"]}],"changes":[]});
    o.as_object_mut()
        .unwrap()
        .extend(extra.as_object().unwrap().clone());
    json!({"id":"a","seq":6,"attempts":{},"artifacts":{},
        "run":{"goal":"Faster","status":shown,"node":"optimize","template":{
            "optimization":true,"entry":"optimize","limits":{"maxAttemptsPerNode":1},
            "nodes":[{"id":"optimize","type":"optimization","next":{"success":"done"}},
                {"id":"done","type":"terminal"}]}},
        "optimization":o})
}

fn local_review(node: &str) -> Value {
    json!({"id":"a","seq":3,"attempts":{},"artifacts":{},
        "localReview":{"branch":"feature","baseRef":"refs/heads/main"},
        "run":{"goal":"Review","node":node,"status":"waiting_approval","template":{
            "review":true,"repository":"read","entry":"choose","limits":{"maxAttemptsPerNode":3},
            "nodes":[{"id":"choose","type":"review-gate","next":{"launch":"review"}},
                {"id":"review","type":"review-gate","next":{"choose":"choose","finish":"end"}},
                {"id":"end","type":"terminal"}]}}})
}

fn settle(cx: &mut VisualTestContext) {
    for _ in 0..4 {
        cx.executor().advance_clock(Duration::from_secs(1));
        cx.run_until_parked();
        cx.update(|window, cx| {
            _ = window.draw(cx);
        });
    }
}

fn open(cx: &mut TestAppContext) -> (Entity<WorkflowsView>, &mut VisualTestContext) {
    cx.update(gpui_kit::init);
    let (view, cx) = cx.add_window_view(|window, cx| {
        WorkflowsView::session(
            crate::features::workflows::Host::local(),
            "/w".into(),
            Some("a".into()),
            false,
            window,
            cx,
        )
    });
    cx.simulate_resize(size(px(1200.), px(1800.)));
    settle(cx);
    (view, cx)
}

fn click(cx: &mut VisualTestContext, id: &'static str) {
    let at = cx
        .debug_bounds(id)
        .unwrap_or_else(|| panic!("missing {id}"))
        .center();
    cx.simulate_click(at, Modifiers::none());
    settle(cx);
}

/// A button of the dock.
fn decide(cx: &mut VisualTestContext, id: &'static str) {
    let dock = cx.debug_bounds("session-dock").expect("a dock");
    let button = cx
        .debug_bounds(id)
        .unwrap_or_else(|| panic!("missing {id}"));
    assert!(dock.contains(&button.center()), "{id} is not in the dock");
    click(cx, id);
}

fn shown(cx: &mut VisualTestContext, ids: &[&'static str]) {
    for id in ids {
        assert!(cx.debug_bounds(id).is_some(), "missing {id}");
    }
}

fn hidden(cx: &mut VisualTestContext, ids: &[&'static str]) {
    for id in ids {
        assert!(cx.debug_bounds(id).is_none(), "unexpected {id}");
    }
}

fn sent(service: &Rc<RefCell<Service>>) -> Vec<(String, Value)> {
    std::mem::take(&mut service.borrow_mut().sent)
}

fn one(method: &str, params: Value) -> Vec<(String, Value)> {
    vec![(method.to_owned(), params)]
}

/// Write into the field that answers the open question.
fn write(view: &Entity<WorkflowsView>, cx: &mut VisualTestContext, field: &str, value: &str) {
    cx.update(|window, cx| {
        view.update(cx, |v, cx| {
            let input = match field {
                "implementation" => v.implementation.comment.clone().unwrap(),
                "optimization" => v.optimization.comment.clone().unwrap(),
                _ => v.planning.fields[0].0.clone(),
            };
            input.update(cx, |s, cx| s.set_value(value.to_owned(), window, cx));
            cx.notify();
        })
    });
    settle(cx);
}

#[gpui_kit::test]
fn a_gate_is_approved_rejected_or_sent_back_from_the_dock(cx: &mut TestAppContext) {
    let service = serve(gate());
    let (view, cx) = open(cx);
    shown(cx, &["session-ask", "session-consequence"]);
    decide(cx, "approved");
    assert_eq!(
        sent(&service),
        one(
            "approvals.respond",
            json!({"id":"a","seq":3,"decision":"approved"})
        )
    );
    decide(cx, "rejected");
    assert_eq!(
        sent(&service),
        one(
            "approvals.respond",
            json!({"id":"a","seq":3,"decision":"rejected"})
        )
    );
    // Asking for changes opens the note in the dock and sends nothing yet.
    hidden(cx, &["workflow-note", "rework", "rework-disabled"]);
    decide(cx, "session-changes");
    assert!(sent(&service).is_empty());
    let dock = cx.debug_bounds("session-dock").unwrap();
    assert!(dock.contains(&cx.debug_bounds("workflow-note").unwrap().center()));
    shown(cx, &["rework-disabled", "session-back", "approved"]);
    write(&view, cx, "planning", "Name the file");
    decide(cx, "rework");
    assert_eq!(
        sent(&service),
        one(
            "approvals.respond",
            json!({"id":"a","seq":3,"note":"Name the file","decision":"rework"})
        )
    );
    // Sent, the note closes; Back closes it without sending.
    hidden(cx, &["workflow-note", "rework", "rework-disabled"]);
    decide(cx, "session-changes");
    decide(cx, "session-back");
    hidden(cx, &["workflow-note", "rework", "rework-disabled"]);
    assert!(sent(&service).is_empty());
}

#[gpui_kit::test]
fn planning_questions_topics_and_steps_are_answered_from_the_dock(cx: &mut TestAppContext) {
    let service = serve(planning("agent", json!({"questions":["Why?"]})));
    let (view, cx) = open(cx);
    shown(cx, &["answers.submit-disabled", "workflow-answer"]);
    write(&view, cx, "planning", "Because");
    decide(cx, "answers.submit");
    assert_eq!(
        sent(&service),
        one(
            "answers.submit",
            json!({"id":"a","seq":3,"answers":["Because"]})
        )
    );

    service.borrow_mut().run = edit(
        planning(
            "items",
            json!({"structured":{"list":{"items":[{"name":"API","complexity":"simple"}]}}}),
        ),
        |run| run["seq"] = json!(4),
    );
    settle(cx);
    shown(cx, &["workflow-topic", "session-consequence"]);
    decide(cx, "confirmed");
    assert_eq!(
        sent(&service),
        one(
            "approvals.respond",
            json!({"id":"a","seq":4,"items":[{"name":"API","complexity":"simple"}],
                "decision":"confirmed"})
        )
    );

    // A step to run, then the same asked to go on by itself, then again.
    let running = |extra: Value, seq: u64| {
        edit(planning("agent", extra), |run| {
            run["seq"] = json!(seq);
            run["run"]["status"] = json!("running");
        })
    };
    service.borrow_mut().run = running(json!({"nextTurns":1}), 5);
    settle(cx);
    decide(cx, "runs.step");
    assert_eq!(sent(&service), one("runs.step", json!({"id":"a","seq":5})));
    service.borrow_mut().run = running(
        json!({"nextTurns":1,"estimate":{"turns":2,"parallel":1}}),
        6,
    );
    settle(cx);
    shown(cx, &["workflow-estimate"]);
    decide(cx, "runs.continue");
    assert_eq!(
        sent(&service),
        one("runs.continue", json!({"id":"a","seq":6}))
    );
    service.borrow_mut().run = edit(
        running(json!({"nextTurns":1,"reason":"timeout"}), 7),
        |run| run["run"]["status"] = json!("paused"),
    );
    settle(cx);
    decide(cx, "runs.retry");
    assert_eq!(sent(&service), one("runs.retry", json!({"id":"a","seq":7})));
}

#[gpui_kit::test]
fn loops_resume_and_publishing_are_decided_from_the_dock(cx: &mut TestAppContext) {
    let service = serve(edit(gate(), |run| {
        run["run"]["template"]["nodes"][1] =
            json!({"id":"gate","type":"loop","body":"draft","next":{"skip":"ship"}});
    }));
    let (_, cx) = open(cx);
    for decision in ["continue", "skip"] {
        decide(cx, decision);
        assert_eq!(
            sent(&service),
            one(
                "approvals.respond",
                json!({"id":"a","seq":3,"decision":decision})
            )
        );
    }
    service.borrow_mut().run = edit(gate(), |run| {
        run["seq"] = json!(4);
        run["run"]["status"] = json!("paused");
        run["reason"] = json!("operator pause");
    });
    settle(cx);
    decide(cx, "runs.resume");
    assert_eq!(
        sent(&service),
        one("runs.resume", json!({"id":"a","seq":4}))
    );

    // Publishing that was held asks GitHub before it goes on.
    service.borrow_mut().run = edit(gate(), |run| {
        run["seq"] = json!(5);
        run["run"]["status"] = json!("paused");
        run["run"]["node"] = json!("ship");
        run["run"]["template"]["nodes"][2]["type"] = json!("publish");
        run["reason"] = json!("held");
    });
    settle(cx);
    decide(cx, "runs.publish");
    assert_eq!(
        sent(&service),
        one("runs.publish", json!({"id":"a","seq":5}))
    );
}

#[gpui_kit::test]
fn an_implementation_offer_and_question_are_answered_from_the_dock(cx: &mut TestAppContext) {
    let service = serve(implementation());
    let (view, cx) = open(cx);
    hidden(cx, &["impl-approve", "session-changes"]);
    decide(cx, "impl-review-offer");
    assert!(sent(&service).is_empty());
    decide(cx, "impl-approve");
    assert_eq!(
        sent(&service),
        one(
            "implementation.approve",
            json!({"id":"a","commit":COMMIT,"checks":"abc"})
        )
    );
    // The comment of a send-back is written in the dock.
    decide(cx, "impl-review-offer");
    hidden(
        cx,
        &["impl-comment", "impl-send-back", "impl-send-back-disabled"],
    );
    decide(cx, "session-changes");
    let dock = cx.debug_bounds("session-dock").unwrap();
    assert!(dock.contains(&cx.debug_bounds("impl-comment").unwrap().center()));
    shown(cx, &["impl-send-back-disabled", "impl-approve"]);
    write(&view, cx, "implementation", "Use one pass");
    decide(cx, "impl-send-back");
    assert_eq!(
        sent(&service),
        one(
            "implementation.send_back",
            json!({"id":"a","commit":COMMIT,"checks":"abc","feedback":"Use one pass"})
        )
    );

    service.borrow_mut().run = edit(implementation(), |run| {
        run["seq"] = json!(8);
        let i = &mut run["implementation"];
        i["status"] = json!("asking");
        i["question"] = json!({"id":"q","kind":"checks","reason":"Checks failed"});
        i.as_object_mut().unwrap().remove("offer");
    });
    settle(cx);
    let dock = cx.debug_bounds("session-dock").unwrap();
    assert!(dock.contains(&cx.debug_bounds("impl-comment").unwrap().center()));
    write(&view, cx, "implementation", "Fix the test");
    decide(cx, "impl-retry");
    assert_eq!(
        sent(&service),
        one(
            "implementation.retry",
            json!({"id":"a","feedback":"Fix the test","question":"q"})
        )
    );
}

#[gpui_kit::test]
fn a_benchmark_run_is_picked_offered_and_retried_from_the_dock(cx: &mut TestAppContext) {
    let service = serve(optimization("picking", "pick", json!({"list":"l"})));
    let (view, cx) = open(cx);
    click(cx, "opt-proposal-p1");
    assert!(sent(&service).is_empty());
    decide(cx, "opt-pick");
    assert_eq!(
        sent(&service),
        one(
            "optimization.pick",
            json!({"id":"a","list":"l","proposals":["p1"]})
        )
    );
    hidden(cx, &["opt-comment"]);
    decide(cx, "session-changes");
    write(&view, cx, "optimization", "Look at the parser");
    decide(cx, "opt-send-back");
    assert_eq!(
        sent(&service),
        one(
            "optimization.send_back",
            json!({"id":"a","list":"l","feedback":"Look at the parser"})
        )
    );
    hidden(cx, &["opt-comment", "session-back"]);

    service.borrow_mut().run = edit(
        optimization(
            "awaiting_approval",
            "approval",
            json!({"offer":{"commit":COMMIT,"checks":"d","changes":["p1"]},
                "changes":[{"id":"p1","decision":"won","kept":true,"checks":"passed","units":[
                    {"name":"t","before":2,"after":1,"diffPct":50,"decision":"won"}]}]}),
        ),
        |run| run["seq"] = json!(7),
    );
    settle(cx);
    decide(cx, "opt-review-offer");
    decide(cx, "opt-approve");
    assert_eq!(
        sent(&service),
        one(
            "optimization.approve",
            json!({"id":"a","commit":COMMIT,"checks":"d"})
        )
    );
    decide(cx, "opt-review-offer");
    hidden(cx, &["opt-another"]);
    decide(cx, "session-changes");
    decide(cx, "opt-another");
    assert_eq!(
        sent(&service)[0].0,
        "optimization.round",
        "another round takes an optional comment"
    );

    service.borrow_mut().run = edit(
        optimization(
            "asking",
            "build",
            json!({"question":{"id":"q1","kind":"unclean","reason":"Objections"}}),
        ),
        |run| run["seq"] = json!(8),
    );
    settle(cx);
    decide(cx, "opt-retry");
    assert_eq!(sent(&service)[0].0, "optimization.retry");
    decide(cx, "opt-skip");
    assert!(sent(&service).is_empty());
    decide(cx, "opt-skip-confirm");
    assert_eq!(
        sent(&service),
        one("optimization.skip", json!({"id":"a","question":"q1"}))
    );
}

#[gpui_kit::test]
fn reviewers_are_launched_and_a_review_finished_from_the_dock(cx: &mut TestAppContext) {
    let service = serve(local_review("choose"));
    let (_, cx) = open(cx);
    click(cx, "pr-role-tests");
    decide(cx, "review.launch");
    let launched = sent(&service);
    assert_eq!(launched.len(), 1);
    assert_eq!(launched[0].0, "review.launch");

    service.borrow_mut().run = edit(local_review("review"), |run| run["seq"] = json!(4));
    settle(cx);
    decide(cx, "review.choose");
    assert_eq!(
        sent(&service),
        one("review.choose", json!({"id":"a","seq":4}))
    );
    decide(cx, "review.finish");
    assert!(sent(&service).is_empty());
    decide(cx, "review.finish");
    assert_eq!(
        sent(&service),
        one("review.finish", json!({"id":"a","seq":4}))
    );
}

#[gpui_kit::test]
fn a_pull_request_review_is_previewed_and_posted_from_the_dock(cx: &mut TestAppContext) {
    let service = serve(edit(local_review("review"), |run| {
        run.as_object_mut().unwrap().remove("localReview");
        run["run"]["template"]["repository"] = json!("pull-request");
        run["pullRequest"] = json!({"repo":"a/b","number":1,"viewer":"me","ownPullRequest":true});
    }));
    let (_, cx) = open(cx);
    click(cx, "COMMENT");
    decide(cx, "review.payload");
    assert!(sent(&service).is_empty());
    decide(cx, "review.post");
    assert!(sent(&service).is_empty(), "posting is asked twice");
    decide(cx, "review.post");
    assert_eq!(
        sent(&service),
        one(
            "review.post",
            json!({"id":"a","seq":3,"event":"COMMENT","summary":"","hash":"h"})
        )
    );
}

#[gpui_kit::test]
fn a_review_to_post_is_read_formatted_with_its_exact_text_one_press_away(cx: &mut TestAppContext) {
    let service = serve(edit(local_review("review"), |run| {
        run.as_object_mut().unwrap().remove("localReview");
        run["run"]["template"]["repository"] = json!("pull-request");
        run["pullRequest"] = json!({"repo":"a/b","number":1,"viewer":"me","ownPullRequest":true});
    }));
    let body = "<!-- gw:mark -->\n## Summary\n\nRetries **once**, in `upload`.  \n\n- one\n- two";
    let comment = "Say **why** it stops at `1`.\n\n```suggestion\nretry(2)\n```";
    service.borrow_mut().payload = Some(json!({"target":{"repo":"a/b","number":1},"viewer":"me",
        "event":"COMMENT","marker":"gw:mark","body":body,"hash":"h","inline":[{"id":7}],
        "comments":[{"path":"src/a.rs","line":12,"start_line":10,"side":"RIGHT","body":comment}]}));
    let (_, cx) = open(cx);
    click(cx, "COMMENT");
    decide(cx, "review.payload");
    // The summary and each comment are documents, under their place.
    shown(
        cx,
        &[
            "pr-payload",
            "pr-post-body-doc-0",
            "pr-post-0",
            "pr-post-doc-0",
        ],
    );
    let drawn = |cx: &mut VisualTestContext| {
        crate::shared::copy::drawn::take();
        cx.update(|window, _| window.refresh());
        settle(cx);
        crate::shared::copy::drawn::take()
    };
    let formatted = drawn(cx);
    assert!(formatted.iter().any(|text| text.shown == "src/a.rs:10–12"));
    assert!(!formatted.iter().any(|text| text.shown.contains("gw:mark")));
    // A document's own Copy button holds it whole, which shows nothing.
    let written = formatted
        .iter()
        .filter(|text| !text.path.ends_with(".copy"));
    assert!(
        !written
            .map(|text| text.shown.as_ref())
            .any(|shown| shown == body || shown == comment),
        "the exact text waits for its press"
    );
    // One press on the switch's second choice.
    let switch = cx.debug_bounds("publication-view").expect("the switch");
    let exact = gpui_kit::point(switch.right() - px(12.), switch.center().y);
    cx.simulate_click(exact, Modifiers::none());
    settle(cx);
    hidden(cx, &["pr-post-body-doc-0", "pr-post-doc-0"]);
    let words = drawn(cx);
    for whole in [body, comment] {
        let found = words.iter().find(|text| text.shown == whole);
        assert_eq!(found.map(|text| text.source.as_ref()), Some(whole));
    }
    assert!(
        words
            .iter()
            .any(|text| text.shown == "#7 · src/a.rs:10–12 · RIGHT")
    );
    assert!(sent(&service).is_empty(), "reading sends nothing");
    decide(cx, "review.post");
    decide(cx, "review.post");
    assert_eq!(
        sent(&service),
        one(
            "review.post",
            json!({"id":"a","seq":3,"event":"COMMENT","summary":"","hash":"h"})
        )
    );
}

#[gpui_kit::test]
fn the_menu_reaches_every_run_control_and_cancel_still_asks(cx: &mut TestAppContext) {
    let service = serve(gate());
    let (_, cx) = open(cx);
    hidden(
        cx,
        &[
            "runs.pause",
            "runs.cancel",
            "session-pause",
            "session-cancel",
        ],
    );
    click(cx, "session-more");
    shown(cx, &["session-pause", "session-cancel"]);
    hidden(cx, &["session-resume"]);
    assert!(sent(&service).is_empty());
    click(cx, "session-pause");
    assert_eq!(sent(&service), one("runs.pause", json!({"id":"a","seq":3})));

    click(cx, "session-more");
    click(cx, "session-cancel");
    assert!(sent(&service).is_empty());
    shown(cx, &["runs.cancel", "keep"]);
    hidden(cx, &["approved", "rejected"]);
    decide(cx, "keep");
    hidden(cx, &["runs.cancel"]);
    assert!(sent(&service).is_empty());
    click(cx, "session-more");
    click(cx, "session-cancel");
    decide(cx, "runs.cancel");
    assert_eq!(
        sent(&service),
        one("runs.cancel", json!({"id":"a","seq":3}))
    );

    // A gate's own "cancel" answer keeps its confirmation too.
    service.borrow_mut().run = edit(gate(), |run| {
        run["seq"] = json!(4);
        run["run"]["template"]["nodes"][1]["next"] = json!({"approved":"ship","cancel":"end"});
    });
    settle(cx);
    click(cx, "session-more");
    click(cx, "session-cancel");
    assert!(sent(&service).is_empty());
    decide(cx, "cancel");
    assert_eq!(
        sent(&service),
        one(
            "approvals.respond",
            json!({"id":"a","seq":4,"decision":"cancel"})
        )
    );

    service.borrow_mut().run = edit(gate(), |run| {
        run["seq"] = json!(5);
        run["run"]["status"] = json!("paused");
        run["reason"] = json!("operator pause");
    });
    settle(cx);
    crate::shared::copy::drawn::take();
    cx.update(|window, _| window.refresh());
    settle(cx);
    let said: Vec<_> = crate::shared::copy::drawn::take()
        .into_iter()
        .map(|text| text.shown.to_string())
        .collect();
    assert!(said.iter().any(|text| text == "You paused it."), "{said:?}");
    assert!(
        !said.iter().any(|text| text.contains("operator")),
        "{said:?}"
    );
    click(cx, "session-more");
    click(cx, "session-resume");
    assert_eq!(
        sent(&service),
        one("runs.resume", json!({"id":"a","seq":5}))
    );

    // Nothing is left to control once the run has ended.
    service.borrow_mut().run = edit(gate(), |run| {
        run["seq"] = json!(6);
        run["run"]["status"] = json!("completed");
        run["run"]["node"] = json!("end");
    });
    settle(cx);
    hidden(cx, &["session-more", "approved"]);
    shown(cx, &["session-ask"]);
}

#[gpui_kit::test]
fn opening_folding_menus_results_and_polls_send_nothing(cx: &mut TestAppContext) {
    let service = serve(gate());
    let (_, cx) = open(cx);
    for id in ["fold-before", "fold-goal", "fold-goal", "session-more"] {
        click(cx, id);
    }
    cx.simulate_keystrokes("escape");
    settle(cx);
    click(cx, "session-open-0");
    click(cx, "session-progress-toggle");
    click(cx, "session-progress-toggle");
    click(cx, "about-fold");
    settle(cx);
    assert!(sent(&service).is_empty());
}

#[gpui_kit::test]
fn an_unreachable_service_shows_the_last_state_and_takes_no_decision(cx: &mut TestAppContext) {
    let service = serve(gate());
    let (view, cx) = open(cx);
    service.borrow_mut().offline = true;
    settle(cx);
    shown(
        cx,
        &[
            "session-offline",
            "workflow-connection",
            "session-retry",
            "session-current",
        ],
    );
    shown(cx, &["output-doc-plan"]);
    hidden(cx, &["approved", "rejected", "session-changes"]);
    // The menu's items are there, and do nothing.
    click(cx, "session-more");
    click(cx, "session-pause");
    cx.simulate_keystrokes("escape");
    settle(cx);
    click(cx, "session-retry");
    // Nor by any other way into the send path.
    cx.update(|window, cx| {
        view.update(cx, |v, cx| {
            let request = super::super::Request::new("approved", json!({"id":"a","seq":3}));
            v.send(Some(request), window, cx);
        })
    });
    settle(cx);
    assert!(sent(&service).is_empty());
    service.borrow_mut().offline = false;
    click(cx, "session-retry");
    shown(cx, &["approved"]);
    hidden(cx, &["session-offline", "session-retry"]);
}

#[gpui_kit::test]
fn finished_steps_fold_to_a_line_and_keep_what_they_held(cx: &mut TestAppContext) {
    let run = edit(gate(), |run| {
        run["artifacts"] = json!({"draft":"What the draft wrote","plan":"Draft text",
            "stray":"Nobody says who wrote this"});
    });
    let service = serve(run);
    let (view, cx) = open(cx);
    shown(cx, &["fold-before", "session-current"]);
    hidden(
        cx,
        &[
            // At a gate, what is not being decided waits with what came before.
            "fold-results",
            "fold-before-results",
            "session-input",
            "session-answer",
            "session-note",
            "fold-step-draft",
        ],
    );
    // Only the output under review is open.
    let count = |cx: &VisualTestContext| view.read_with(cx, |v, _| v.artifacts.len());
    assert_eq!(count(cx), 3);
    let current = cx.debug_bounds("session-current").unwrap();
    assert!(current.contains(&cx.debug_bounds("output-plan").unwrap().center()));
    hidden(cx, &["output-draft", "output-stray"]);
    click(cx, "fold-before");
    click(cx, "fold-goal");
    click(cx, "fold-step-draft");
    click(cx, "fold-before-results");
    shown(
        cx,
        &[
            "session-input",
            "session-answer",
            "session-note",
            "output-draft",
            "output-stray",
        ],
    );
    // Polls leave folds as the person set them.
    settle(cx);
    shown(cx, &["output-draft"]);
    click(cx, "fold-step-draft");
    hidden(cx, &["output-draft"]);
    assert!(sent(&service).is_empty());
}

#[gpui_kit::test]
fn a_result_opens_its_output_in_the_thread(cx: &mut TestAppContext) {
    let service = serve(edit(gate(), |run| {
        run["artifacts"] = json!({"draft":"What the draft wrote","plan":"Draft text"});
        run["run"]["goal"] = json!("Goal a");
    }));
    let (view, cx) = open(cx);
    cx.simulate_resize(size(px(1200.), px(500.)));
    settle(cx);
    hidden(cx, &["output-draft"]);
    // Results list the outputs, then what the person said.
    click(cx, "session-open-0");
    shown(cx, &["output-draft"]);
    let body = cx.debug_bounds("workflows-body").unwrap();
    let output = cx.debug_bounds("output-draft").unwrap();
    assert!(
        output.top() < body.bottom() && output.bottom() > body.top(),
        "{output:?} {body:?}"
    );
    view.read_with(cx, |v, _| assert!(v.failure.is_none()));
    assert!(sent(&service).is_empty());
}

/// What each size shows: the dock stays, the thread scrolls under it.
#[gpui_kit::test]
fn the_dock_stays_while_the_thread_scrolls_at_every_size(cx: &mut TestAppContext) {
    let service = serve(edit(gate(), |run| {
        run["artifacts"] = json!({"plan":"A long line of the plan\n".repeat(80)});
        run["run"]["goal"] = json!("A long goal line\n".repeat(30));
    }));
    let (view, cx) = open(cx);
    for (rem, width, height) in [
        (16., 1400., 800.),
        (16., 900., 700.),
        (16., 420., 700.),
        (24., 1200., 900.),
        (24., 520., 900.),
        (12.8, 360., 600.),
    ] {
        cx.update(|window, _| window.set_rem_size(px(rem)));
        cx.simulate_resize(size(px(width), px(height)));
        settle(cx);
        let at = format!("{rem} {width}x{height}");
        let body = cx.debug_bounds("workflows-body").unwrap();
        let dock = cx.debug_bounds("session-dock").unwrap();
        let primary = cx.debug_bounds("approved").unwrap();
        assert!(dock.top() >= body.bottom(), "{at}: {dock:?} {body:?}");
        assert!(dock.bottom() <= px(height), "{at}: {dock:?}");
        assert!(dock.right() <= px(width), "{at}: {dock:?}");
        assert!(dock.contains(&primary.center()), "{at}: {primary:?}");
        assert!(primary.right() <= px(width), "{at}: {primary:?}");
        assert!(body.size.height > px(rem * 4.), "{at}: {body:?}");
        // The thread keeps a readable line.
        let current = cx.debug_bounds("session-current").unwrap();
        assert!(current.size.width <= px(rem * 48.), "{at}: {current:?}");
        cx.update(|_, cx| {
            view.update(cx, |v, cx| {
                v.body_scroll.set_offset(gpui_kit::point(px(0.), px(-200.)));
                cx.notify();
            })
        });
        settle(cx);
        assert_eq!(cx.debug_bounds("approved").unwrap(), primary, "{at}");
    }
    assert!(sent(&service).is_empty());
}

#[gpui_kit::test]
fn live_work_names_what_is_read_and_searched_as_reported(cx: &mut TestAppContext) {
    let working = edit(gate(), |run| {
        run["run"]["status"] = json!("running");
        run["run"]["node"] = json!("draft");
        run["attempt"] = json!("x");
    });
    let service = serve(working.clone());
    let (_, cx) = open(cx);
    // With nothing reported, only that it works.
    shown(cx, &["workflow-working"]);
    hidden(cx, &["workflow-activity", "activity-0"]);
    service.borrow_mut().run = edit(working, |run| {
        run["seq"] = json!(4);
        run["activity"] = json!({"draft":[[
            {"name":"repo_read","path":"src/a.rs"},
            {"name":"repo_search","pattern":"reset"},
            {"name":"repo_read","path":"src/b.rs"}]]});
    });
    settle(cx);
    shown(
        cx,
        &[
            "workflow-activity",
            "activity-0",
            "activity-1",
            "activity-2",
        ],
    );
    hidden(cx, &["activity-3", "workflow-estimate"]);
    assert!(sent(&service).is_empty());
}

#[gpui_kit::test]
fn the_turns_line_is_secondary_text_in_a_session(cx: &mut TestAppContext) {
    let service = serve(implementation());
    let (_, cx) = open(cx);
    let session = cx.debug_bounds("impl-turns").unwrap().size.height;
    let (overlay, cx) =
        cx.add_window_view(|window, cx| WorkflowsView::new("/w".into(), window, cx));
    cx.simulate_resize(size(px(1200.), px(1800.)));
    settle(cx);
    assert!(overlay.read_with(cx, |v, _| v.selected.is_some()));
    let screen = cx.debug_bounds("impl-turns").unwrap().size.height;
    // The counters are one quiet line wherever the run is shown.
    assert_eq!(session, screen);
    drop(service);
}

#[gpui_kit::test]
fn the_workflows_screen_is_as_before(cx: &mut TestAppContext) {
    let service = serve(implementation());
    cx.update(gpui_kit::init);
    let (_, cx) = cx.add_window_view(|window, cx| WorkflowsView::new("/w".into(), window, cx));
    cx.simulate_resize(size(px(1200.), px(2400.)));
    settle(cx);
    shown(
        cx,
        &[
            "workflow-detail",
            "workflow-actions",
            "runs.pause",
            "runs.cancel",
            "impl-comment",
        ],
    );
    hidden(
        cx,
        &[
            "session-dock",
            "session-more",
            "session-changes",
            "fold-goal",
            "session-rail",
        ],
    );
    click(cx, "impl-review-offer");
    shown(
        cx,
        &["impl-approve", "impl-send-back-disabled", "impl-comment"],
    );
    assert!(sent(&service).is_empty());
}

#[gpui_kit::test]
fn a_gate_that_adds_nothing_to_the_thread_draws_no_empty_box(cx: &mut TestAppContext) {
    let service = serve(gate());
    let (_, cx) = open(cx);
    assert_eq!(cx.debug_bounds("workflow-now").unwrap().size.height, px(0.));
    drop(service);
}

/// Where nothing says which output is asked about, none stays hidden.
#[gpui_kit::test]
fn a_gate_that_names_no_output_leaves_the_results_open(cx: &mut TestAppContext) {
    let service = serve(edit(gate(), |run| {
        run["run"]["template"]["nodes"][1]
            .as_object_mut()
            .unwrap()
            .remove("input");
    }));
    let (_, cx) = open(cx);
    shown(cx, &["fold-results", "output-plan"]);
    // A loop asks about what its own step wrote.
    service.borrow_mut().run = edit(gate(), |run| {
        run["seq"] = json!(4);
        run["artifacts"] = json!({"draft":"The draft","stray":"Other"});
        run["run"]["template"]["nodes"][1] =
            json!({"id":"gate","type":"loop","body":"draft","next":{"skip":"ship"}});
    });
    settle(cx);
    let current = cx.debug_bounds("session-current").unwrap();
    let draft = cx.debug_bounds("output-draft").unwrap();
    assert!(current.contains(&draft.center()));
}

#[gpui_kit::test]
fn the_progress_a_service_reports_is_shown_while_it_works(cx: &mut TestAppContext) {
    let working = edit(gate(), |run| {
        run["run"]["status"] = json!("running");
        run["run"]["node"] = json!("draft");
        run["attempt"] = json!("x");
    });
    let service = serve(working.clone());
    let (_, cx) = open(cx);
    hidden(cx, &["session-progress-note"]);
    service.borrow_mut().run = edit(working, |run| {
        run["seq"] = json!(4);
        run["progress"] = json!("Reading the sources");
    });
    settle(cx);
    shown(cx, &["session-progress-note", "workflow-working"]);
    // What was being done is not claimed once nothing answers.
    service.borrow_mut().offline = true;
    settle(cx);
    hidden(cx, &["session-progress-note", "workflow-working"]);
}

/// The dock's question and what it says the main answer does.
fn asked(
    view: &Entity<WorkflowsView>,
    cx: &VisualTestContext,
    run: Value,
) -> (String, Option<String>) {
    let snapshot: gentle_core::workflows::Snapshot = serde_json::from_value(run).unwrap();
    view.read_with(cx, |v, cx| {
        v.question(&snapshot, &[], &snapshot.actions(), cx)
    })
}

#[gpui_kit::test]
fn the_dock_says_what_an_answer_does_only_where_the_run_does(cx: &mut TestAppContext) {
    let service = serve(gate());
    let (view, cx) = open(cx);
    let says = |run: Value, ask: &str, does: Option<&str>| {
        let got = asked(&view, cx, run);
        assert_eq!((got.0.as_str(), got.1.as_deref()), (ask, does));
    };
    // Every run goes on by itself to an agent; only another step is named.
    says(
        gate(),
        "Do you approve this?",
        Some("Approving continues the run until it needs you."),
    );
    says(
        edit(gate(), |run| {
            run["run"]["template"]["nodes"][2] = json!({"id":"ship","type":"approval",
                "label":"Sign","next":{"approved":"end"}});
        }),
        "Do you approve this?",
        Some("Approving moves the run to Sign."),
    );
    says(
        edit(gate(), |run| {
            run["run"]["template"]["nodes"][1]["next"] = json!({"approved":"end"});
        }),
        "Do you approve this?",
        Some("Approving ends the run."),
    );
    says(
        edit(gate(), |run| {
            run["run"]["template"]["nodes"][1]["next"] = json!({"rejected":"end"});
        }),
        "What is your decision?",
        None,
    );
    // While it works, the next step is the one ahead, not a branch.
    let working = edit(gate(), |run| {
        run["run"]["status"] = json!("running");
        run["run"]["node"] = json!("draft");
        run["attempt"] = json!("x");
        run["run"]["template"]["nodes"]
            .as_array_mut()
            .unwrap()
            .insert(
                0,
                json!({"id":"fix","label":"Fix","next":{"success":"gate"}}),
            );
    });
    says(
        working,
        "Nothing needed from you",
        Some("If this step goes ahead, next: Check"),
    );
    let building = edit(implementation(), |run| {
        run["run"]["status"] = json!("running");
        run["implementation"]["stage"] = json!("work");
        run["implementation"]
            .as_object_mut()
            .unwrap()
            .remove("offer");
    });
    says(
        building,
        "Nothing needed from you",
        Some("If this step goes ahead, next: Merge the task copies"),
    );
    says(
        edit(gate(), |run| {
            run["run"]["status"] = json!("completed");
            run["run"]["node"] = json!("end");
        }),
        "What next?",
        None,
    );
    drop(service);
}

#[gpui_kit::test]
fn a_lost_connection_is_a_warning_with_its_icon(cx: &mut TestAppContext) {
    let service = serve(gate());
    let (_, cx) = open(cx);
    hidden(cx, &["notice-icon-warning"]);
    service.borrow_mut().offline = true;
    settle(cx);
    let notice = cx.debug_bounds("workflow-connection").expect("the notice");
    let icon = cx.debug_bounds("notice-icon-warning").expect("its icon");
    assert!(notice.contains(&icon.center()), "{notice:?} {icon:?}");
    assert!(sent(&service).is_empty());
}
