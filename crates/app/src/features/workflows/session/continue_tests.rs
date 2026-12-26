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
