//! A run goes on by itself after the person answers its step, whatever the
//! step was, and after nothing else.
use super::reading::name;
use super::*;
use crate::platform::workflows::Failure;
use gpui_kit::{MouseButton, MouseDownEvent, MouseUpEvent, PlatformInput};

/// What an action's answer is.
#[derive(Default)]
struct Script {
    run: Value,
    /// What `answers.submit` and `approvals.respond` answer with.
    next: Value,
    /// The method that fails, and how.
    fails: Option<(&'static str, Failure)>,
    /// Reads get no answer.
    offline: bool,
    /// Every action asked for, with its key.
    asked: Vec<(String, Value)>,
}

fn scripted(run: Value, next: Value) -> Rc<RefCell<Script>> {
    let script = Rc::new(RefCell::new(Script {
        run,
        next,
        ..Default::default()
    }));
    let shared = script.clone();
    fake::set(move |method, params| {
        let mut s = shared.borrow_mut();
        if params["key"].is_string() {
            s.asked.push((method.into(), params.clone()));
            if let Some((failing, failure)) = &s.fails
                && *failing == method
            {
                return Err(Error::Remote(failure.clone()));
            }
            if method != "runs.continue" {
                s.run = s.next.clone();
            }
            return Ok(s.run.clone());
        }
        if s.offline {
            return Err(Error::Invalid);
        }
        Ok(match method {
            "templates.catalog" => json!([{"slug":"draft","version":1,"builtin":false}]),
            "templates.get" => s.run["run"]["template"].clone(),
            "runs.list" => json!([{"id":"a","goal":"Plan","status":"running"}]),
            "runs.get" => s.run.clone(),
            "runs.events" => json!([]),
            _ => return Err(Error::Invalid),
        })
    });
    script
}

/// The methods asked for, with everything but their keys.
fn asked(script: &Rc<RefCell<Script>>) -> Vec<(String, Value)> {
    let asked = script.borrow().asked.clone();
    asked
        .into_iter()
        .map(|(method, mut params)| {
            params.as_object_mut().unwrap().remove("key");
            (method, params)
        })
        .collect()
}

fn keys(script: &Rc<RefCell<Script>>) -> Vec<String> {
    let asked = &script.borrow().asked;
    asked.iter().map(|(_, p)| p["key"].to_string()).collect()
}

/// A Planning run ready for its next step, at `seq`, that may go on alone.
fn ready(seq: u64) -> Value {
    edit(planning("agent", json!({"nextTurns":2})), |run| {
        run["seq"] = json!(seq);
        run["run"]["status"] = json!("running");
        run["estimate"] = json!({"turns":3,"parallel":1});
    })
}

fn questioned() -> Value {
    planning("agent", json!({"questions":["Why?"]}))
}

fn topics() -> Value {
    planning(
        "items",
        json!({"structured":{"list":{"items":[{"name":"API","complexity":"simple"}]}}}),
    )
}

fn answer_question(view: &Entity<WorkflowsView>, cx: &mut VisualTestContext) {
    write(view, cx, "planning", "Because");
    decide(cx, "answers.submit");
}

#[gpui_kit::test]
fn answers_are_followed_by_one_continue(cx: &mut TestAppContext) {
    let script = scripted(questioned(), ready(4));
    let (view, cx) = open(cx);
    assert_eq!(
        name(cx, "session-consequence-text").as_deref(),
        Some("Sending your answers continues the run until it needs you.")
    );
    write(&view, cx, "planning", "Because");
    // Two presses before anything answers send once.
    let position = cx.debug_bounds("answers.submit").unwrap().center();
    cx.update(|window, cx| {
        let button = MouseButton::Left;
        for _ in 0..2 {
            let down = MouseDownEvent {
                button,
                position,
                click_count: 1,
                ..Default::default()
            };
            window.dispatch_event(PlatformInput::MouseDown(down), cx);
            let up = MouseUpEvent {
                button,
                position,
                click_count: 1,
                ..Default::default()
            };
            window.dispatch_event(PlatformInput::MouseUp(up), cx);
        }
    });
    settle(cx);
    assert_eq!(
        asked(&script),
        [
            (
                "answers.submit".to_owned(),
                json!({"id":"a","seq":3,"answers":["Because"]})
            ),
            ("runs.continue".to_owned(), json!({"id":"a","seq":4})),
        ]
    );
    let keys = keys(&script);
    assert_ne!(keys[0], keys[1]);
}

#[gpui_kit::test]
fn confirmed_topics_are_followed_by_one_continue(cx: &mut TestAppContext) {
    let script = scripted(topics(), ready(4));
    let (_, cx) = open(cx);
    assert_eq!(
        name(cx, "session-consequence-text").as_deref(),
        Some("Confirming your topics continues the run until it needs you.")
    );
    decide(cx, "confirmed");
    assert_eq!(
        asked(&script),
        [
            (
                "approvals.respond".to_owned(),
                json!({"id":"a","seq":3,"decision":"confirmed",
                    "items":[{"name":"API","complexity":"simple"}]})
            ),
            ("runs.continue".to_owned(), json!({"id":"a","seq":4})),
        ]
    );
    let keys = keys(&script);
    assert_ne!(keys[0], keys[1]);
}

#[gpui_kit::test]
fn an_approval_is_followed_by_one_continue(cx: &mut TestAppContext) {
    let script = scripted(gate(), ready(4));
    let (_, cx) = open(cx);
    decide(cx, "approved");
    settle(cx);
    assert_eq!(
        asked(&script),
        [
            (
                "approvals.respond".to_owned(),
                json!({"id":"a","seq":3,"decision":"approved"})
            ),
            ("runs.continue".to_owned(), json!({"id":"a","seq":4})),
        ]
    );
}

#[gpui_kit::test]
fn a_change_asked_for_is_followed_by_one_continue(cx: &mut TestAppContext) {
    let script = scripted(gate(), ready(4));
    let (view, cx) = open(cx);
    click(cx, "session-changes");
    write(&view, cx, "planning", "Shorter");
    decide(cx, "rework");
    settle(cx);
    let asked = asked(&script);
    assert_eq!(asked[0].1["decision"], "rework");
    assert_eq!(
        asked[1..],
        [("runs.continue".to_owned(), json!({"id":"a","seq":4}))]
    );
}

#[gpui_kit::test]
fn nothing_goes_on_after_a_lost_answer_or_a_resend(cx: &mut TestAppContext) {
    let script = scripted(questioned(), ready(4));
    let (view, cx) = open(cx);
    script.borrow_mut().fails = Some(("answers.submit", Failure::Lost));
    answer_question(&view, cx);
    settle(cx);
    assert_eq!(asked(&script).len(), 1);
    // One that was never sent can be sent again: that sends it and no more.
    script.borrow_mut().fails = Some(("answers.submit", Failure::Busy));
    click(cx, "dismiss");
    decide(cx, "answers.submit");
    assert_eq!(asked(&script).len(), 2);
    script.borrow_mut().fails = None;
    click(cx, "retry");
    let asked = asked(&script);
    assert_eq!(asked.len(), 3);
    assert_eq!(asked[2].0, "answers.submit");
    shown(cx, &["runs.continue"]);
}

#[gpui_kit::test]
fn a_refused_continue_says_so_and_is_not_tried_again(cx: &mut TestAppContext) {
    let script = scripted(questioned(), ready(4));
    script.borrow_mut().fails = Some(("runs.continue", Failure::Service("Over budget".into())));
    let (view, cx) = open(cx);
    answer_question(&view, cx);
    settle(cx);
    let methods: Vec<_> = asked(&script).into_iter().map(|(m, _)| m).collect();
    assert_eq!(methods, ["answers.submit", "runs.continue"]);
    shown(cx, &["workflow-trouble", "runs.continue"]);
    click(cx, "dismiss");
    script.borrow_mut().fails = None;
    decide(cx, "runs.continue");
    assert_eq!(asked(&script).len(), 3);
}

#[gpui_kit::test]
fn nothing_goes_on_where_the_run_does_not_offer_it(cx: &mut TestAppContext) {
    let paused = edit(ready(4), |run| run["run"]["status"] = json!("paused"));
    let script = scripted(questioned(), paused);
    let (view, cx) = open(cx);
    answer_question(&view, cx);
    for (n, next) in [
        edit(ready(5), |run| run["run"]["status"] = json!("cancelled")),
        edit(ready(5), |run| run["run"]["status"] = json!("completed")),
        // No price to go on alone: nothing to continue.
        edit(ready(5), |run| run["estimate"] = Value::Null),
        // Another run is not the one answered.
        edit(ready(5), |run| run["id"] = json!("b")),
    ]
    .into_iter()
    .enumerate()
    {
        let other = next["id"] == "b";
        cx.update(|_, cx| view.update(cx, |_, cx| cx.notify()));
        script.borrow_mut().run = edit(questioned(), |run| run["seq"] = json!(n * 2 + 10));
        settle(cx);
        script.borrow_mut().next = next;
        answer_question(&view, cx);
        assert!(
            asked(&script).iter().all(|(m, _)| m == "answers.submit"),
            "{n}"
        );
        if other {
            break;
        }
    }
    assert_eq!(asked(&script).len(), 5);
}

#[gpui_kit::test]
fn a_view_that_moved_on_sends_nothing_more(cx: &mut TestAppContext) {
    let script = scripted(questioned(), ready(4));
    let (view, cx) = open(cx);
    write(&view, cx, "planning", "Because");
    let position = cx.debug_bounds("answers.submit").unwrap().center();
    cx.update(|window, cx| {
        let button = MouseButton::Left;
        let down = MouseDownEvent {
            button,
            position,
            click_count: 1,
            ..Default::default()
        };
        window.dispatch_event(PlatformInput::MouseDown(down), cx);
        let up = MouseUpEvent {
            button,
            position,
            click_count: 1,
            ..Default::default()
        };
        window.dispatch_event(PlatformInput::MouseUp(up), cx);
        view.update(cx, |v, cx| v.open_run("b".into(), cx));
    });
    settle(cx);
    let methods: Vec<_> = asked(&script).into_iter().map(|(m, _)| m).collect();
    assert_eq!(methods, ["answers.submit"]);
}

#[gpui_kit::test]
fn the_workflows_screen_goes_on_the_same_way(cx: &mut TestAppContext) {
    let script = scripted(questioned(), ready(4));
    cx.update(gpui_kit::init);
    let (view, cx) = cx.add_window_view(|window, cx| WorkflowsView::new("/w".into(), window, cx));
    cx.simulate_resize(size(px(1200.), px(1400.)));
    settle(cx);
    shown(cx, &["workflow-goes-on"]);
    write(&view, cx, "planning", "Because");
    click(cx, "answers.submit");
    let methods: Vec<_> = asked(&script).into_iter().map(|(m, _)| m).collect();
    assert_eq!(methods, ["answers.submit", "runs.continue"]);
}

/// The text run held at its draft step.
fn held(seq: u64, reason: &str, tries: u64) -> Value {
    edit(gate(), |run| {
        run["seq"] = json!(seq);
        run["attempts"] = json!({"draft":tries});
        run["reason"] = json!(reason);
        run["run"]["node"] = json!("draft");
        run["run"]["status"] = json!("paused");
    })
}

/// That run at `node`, at work when `attempt` is one.
fn at_work(seq: u64, node: &str, attempt: Option<&str>) -> Value {
    edit(gate(), |run| {
        run["seq"] = json!(seq);
        run["attempt"] = json!(attempt);
        run["run"]["node"] = json!(node);
        run["run"]["status"] = json!("running");
    })
}

/// The words drawn inside `id`.
fn worded(cx: &mut VisualTestContext, id: &'static str) -> String {
    let at = cx
        .debug_bounds(id)
        .unwrap_or_else(|| panic!("missing {id}"));
    crate::shared::copy::drawn::take();
    cx.update(|window, _| window.refresh());
    settle(cx);
    let texts = crate::shared::copy::drawn::take().into_iter();
    let inside = texts.filter(|text| at.contains(&text.bounds.center()));
    let mut words: Vec<String> = inside.map(|text| text.shown.to_string()).collect();
    words.dedup();
    words.join("\n")
}

/// The methods asked for.
fn methods(script: &Rc<RefCell<Script>>) -> Vec<String> {
    asked(script)
        .into_iter()
        .map(|(method, _)| method)
        .collect()
}

/// The service shows `run` at the next read.
fn shows(script: &Rc<RefCell<Script>>, cx: &mut VisualTestContext, run: Value) {
    script.borrow_mut().run = run;
    settle(cx);
}

const UNREAD: &str = "The agent's answer could not be read. Trying again usually helps.";

#[gpui_kit::test]
fn a_held_text_step_is_tried_again_and_the_run_goes_on_once_it_passes(cx: &mut TestAppContext) {
    let script = scripted(
        held(3, "unverified turn", 1),
        at_work(4, "draft", Some("x")),
    );
    let (_, cx) = open(cx);
    assert_eq!(worded(cx, "session-ask"), "Try the step again?");
    assert_eq!(worded(cx, "runs.retry"), "Try again");
    assert_eq!(worded(cx, "session-consequence"), UNREAD);
    assert_eq!(worded(cx, "session-reason"), "unverified turn");
    let below = cx.debug_bounds("session-consequence").unwrap().bottom();
    assert!(cx.debug_bounds("session-reason").unwrap().top() >= below);
    decide(cx, "runs.retry");
    // Still working: nothing to continue yet.
    assert_eq!(methods(&script), ["runs.retry"]);
    shows(&script, cx, at_work(5, "draft", Some("x")));
    assert_eq!(methods(&script), ["runs.retry"]);
    shows(&script, cx, at_work(6, "ship", None));
    let sent = asked(&script);
    assert_eq!(
        sent[1],
        ("runs.continue".to_owned(), json!({"id":"a","seq":6}))
    );
    assert_eq!(sent.len(), 2);
    // Once: the next idle step is not the retry's.
    shows(&script, cx, at_work(7, "draft", None));
    assert_eq!(methods(&script), ["runs.retry", "runs.continue"]);
}

#[gpui_kit::test]
fn a_held_planning_step_goes_on_the_same_way(cx: &mut TestAppContext) {
    let held = edit(
        planning("agent", json!({"nextTurns":1,"reason":"timeout"})),
        |run| {
            run["run"]["status"] = json!("paused");
        },
    );
    let working = edit(ready(4), |run| run["attempt"] = json!("x"));
    let script = scripted(held, working);
    let (_, cx) = open(cx);
    // Another reason stays as it is.
    assert_eq!(worded(cx, "session-consequence"), "Stopped: timeout");
    assert!(cx.debug_bounds("session-reason").is_none());
    decide(cx, "runs.retry");
    let passed = edit(ready(5), |run| run["run"]["node"] = json!("research"));
    shows(&script, cx, passed);
    assert_eq!(methods(&script), ["runs.retry", "runs.continue"]);
}

/// A review goes on by its own rule, which a retry here does not change.
#[gpui_kit::test]
fn a_retried_review_step_goes_on_too(cx: &mut TestAppContext) {
    let review = |run: Value| {
        edit(run, |run| {
            run["run"]["template"]["repository"] = json!("pull-request")
        })
    };
    let held = edit(
        review(planning("agent", json!({"nextTurns":1,"reason":"timeout"}))),
        |run| {
            run["run"]["status"] = json!("paused");
        },
    );
    let working = review(edit(ready(4), |run| run["attempt"] = json!("x")));
    let script = scripted(held, working);
    let (_, cx) = open(cx);
    decide(cx, "runs.retry");
    let passed = edit(review(ready(5)), |run| {
        run["run"]["node"] = json!("research")
    });
    shows(&script, cx, passed);
    assert_eq!(methods(&script), ["runs.retry", "runs.continue"]);
}

#[gpui_kit::test]
fn a_plan_out_of_tries_says_so(cx: &mut TestAppContext) {
    let spent = edit(
        planning("agent", json!({"nextTurns":0,"reason":"timeout"})),
        |run| {
            run["run"]["status"] = json!("paused");
            let node = run["run"]["node"].as_str().unwrap().to_owned();
            let most = run["run"]["template"]["limits"]["maxAttemptsPerNode"].clone();
            run["attempts"] = json!({ node: most });
        },
    );
    let script = scripted(spent.clone(), spent);
    let (_, cx) = open(cx);
    hidden(cx, &["runs.retry"]);
    crate::shared::copy::drawn::take();
    cx.update(|window, _| window.refresh());
    settle(cx);
    let said: Vec<_> = crate::shared::copy::drawn::take()
        .into_iter()
        .map(|text| text.shown.to_string())
        .collect();
    assert!(
        said.iter().any(|text| text.contains("has used its")),
        "{said:?}"
    );
    assert!(methods(&script).is_empty());
}

#[gpui_kit::test]
fn a_retry_is_forgotten_where_the_run_needs_the_person(cx: &mut TestAppContext) {
    for stop in [
        held(5, "unverified turn", 2),
        edit(at_work(5, "gate", None), |run| {
            run["run"]["status"] = json!("waiting_approval");
        }),
        edit(at_work(5, "end", None), |run| {
            run["run"]["status"] = json!("completed")
        }),
        // Paused by the person, elsewhere.
        edit(at_work(5, "draft", Some("x")), |run| {
            run["pausing"] = json!(true)
        }),
    ] {
        let script = scripted(
            held(3, "unverified turn", 1),
            at_work(4, "draft", Some("x")),
        );
        let (_, cx) = open(cx);
        decide(cx, "runs.retry");
        shows(&script, cx, stop);
        shows(&script, cx, at_work(6, "ship", None));
        assert_eq!(methods(&script), ["runs.retry"]);
    }
}

#[gpui_kit::test]
fn a_retry_is_forgotten_after_another_request_or_another_run(cx: &mut TestAppContext) {
    let script = scripted(
        held(3, "unverified turn", 1),
        at_work(4, "draft", Some("x")),
    );
    let (view, cx) = open(cx);
    decide(cx, "runs.retry");
    cx.update(|window, cx| {
        view.update(cx, |v, cx| {
            let pause = super::super::super::Request::new("runs.pause", json!({"id":"a","seq":4}));
            v.send(Some(pause), window, cx);
        })
    });
    settle(cx);
    shows(&script, cx, at_work(6, "ship", None));
    assert_eq!(methods(&script), ["runs.retry", "runs.pause"]);

    let script = scripted(
        held(3, "unverified turn", 1),
        at_work(4, "draft", Some("x")),
    );
    let (view, cx) = open(cx);
    decide(cx, "runs.retry");
    let other = edit(at_work(9, "draft", Some("x")), |run| run["id"] = json!("b"));
    script.borrow_mut().run = other;
    cx.update(|_, cx| view.update(cx, |v, cx| v.open_run("b".into(), cx)));
    settle(cx);
    script.borrow_mut().run = at_work(6, "ship", None);
    cx.update(|_, cx| view.update(cx, |v, cx| v.open_run("a".into(), cx)));
    settle(cx);
    assert_eq!(methods(&script), ["runs.retry"]);
}

#[gpui_kit::test]
fn a_lost_or_resent_retry_and_a_restored_tab_follow_nothing(cx: &mut TestAppContext) {
    for failure in [Failure::Lost, Failure::Busy] {
        let script = scripted(
            held(3, "unverified turn", 1),
            at_work(4, "draft", Some("x")),
        );
        script.borrow_mut().fails = Some(("runs.retry", failure.clone()));
        let (_, cx) = open(cx);
        decide(cx, "runs.retry");
        script.borrow_mut().fails = None;
        // One never sent can be sent again: that sends it and no more.
        if failure == Failure::Busy {
            click(cx, "retry");
            assert_eq!(methods(&script), ["runs.retry", "runs.retry"]);
        }
        let sent = methods(&script).len();
        shows(&script, cx, at_work(6, "ship", None));
        assert_eq!(methods(&script).len(), sent, "{failure:?}");
    }
    // A tab that opens on a run already tried again sent nothing itself.
    let script = scripted(at_work(4, "draft", Some("x")), Value::Null);
    let (_, cx) = open(cx);
    shows(&script, cx, at_work(6, "ship", None));
    assert!(methods(&script).is_empty());
}

#[gpui_kit::test]
fn a_step_out_of_tries_says_so_and_offers_no_retry(cx: &mut TestAppContext) {
    scripted(held(3, "unverified turn", 3), Value::Null);
    let (_, cx) = open(cx);
    assert_eq!(worded(cx, "session-ask"), "This step has used its 3 tries.");
    assert_eq!(
        worded(cx, "session-consequence"),
        "Stopped: unverified turn"
    );
    assert!(cx.debug_bounds("runs.retry").is_none());
    assert!(cx.debug_bounds("session-reason").is_none());
}

#[gpui_kit::test]
fn a_retry_owes_nothing_after_a_read_that_failed(cx: &mut TestAppContext) {
    let script = scripted(
        held(3, "unverified turn", 1),
        at_work(4, "draft", Some("x")),
    );
    let (_, cx) = open(cx);
    decide(cx, "runs.retry");
    script.borrow_mut().offline = true;
    settle(cx);
    shown(cx, &["workflow-connection"]);
    script.borrow_mut().offline = false;
    shows(&script, cx, at_work(6, "ship", None));
    hidden(cx, &["workflow-connection"]);
    // The run waits for the person's own press.
    assert_eq!(methods(&script), ["runs.retry"]);
    shown(cx, &["runs.continue"]);
}

#[gpui_kit::test]
fn a_retry_owes_nothing_once_the_run_moved_past_its_step(cx: &mut TestAppContext) {
    let script = scripted(
        held(3, "unverified turn", 1),
        at_work(4, "draft", Some("x")),
    );
    let (_, cx) = open(cx);
    decide(cx, "runs.retry");
    // Someone else approved the gate meanwhile.
    let further = edit(at_work(8, "ship", None), |run| {
        run["run"]["transitions"] = json!(2);
    });
    shows(&script, cx, further);
    assert_eq!(methods(&script), ["runs.retry"]);
    shown(cx, &["runs.continue"]);
}
