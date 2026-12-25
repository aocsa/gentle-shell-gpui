use super::super::{Error, WorkflowsView};
use crate::platform::workflows::fake;
use gpui_kit::{
    AppContext as _, Entity, Focusable as _, KeyUpEvent, Keystroke, TestAppContext,
    VisualTestContext, WindowOptions, px, size,
};
use serde_json::{Value, json};
use std::{cell::RefCell, rc::Rc, time::Duration};

/// A text workflow waiting at its gate.
fn gate() -> Value {
    json!({"id":"a","seq":3,"attempts":{},"artifacts":{"plan":"Draft text"},
        "run":{"goal":"Goal a","status":"waiting_approval","node":"gate","template":{
            "name":"Text draft","entry":"draft","limits":{"maxAttemptsPerNode":3},"nodes":[
            {"id":"draft","type":"agent","label":"Draft","next":{"success":"gate"}},
            {"id":"gate","type":"approval","label":"Check",
                "next":{"approved":"ship","rework":"draft","rejected":"end"}},
            {"id":"ship","type":"agent","label":"Ship","next":{"success":"end"}},
            {"id":"end","type":"terminal"}]}}})
}

fn driven(kind: &str, status: &str, state: Value) -> Value {
    let mut run = gate();
    run["artifacts"] = json!({});
    run["run"]["status"] = json!(status);
    run["run"]["template"] = json!({"entry":"gate","limits":{"maxAttemptsPerNode":3},
        "nodes":[{"id":"gate","type":kind,"next":{"success":"end"}},{"id":"end"}]});
    run["run"]["template"][kind] = json!(true);
    run[kind] = state;
    run
}

fn building() -> Value {
    driven(
        "implementation",
        "running",
        json!({"stage":"work","phase":0,"phases":[{"title":"First"},{"title":"Second"}],
            "agents":[{"type":"implement"},{"type":"review"}]}),
    )
}

fn serve(run: Value) -> Rc<RefCell<Vec<String>>> {
    let asked = Rc::new(RefCell::new(Vec::new()));
    let seen = asked.clone();
    fake::set(move |method, _| {
        seen.borrow_mut().push(method.to_owned());
        Ok(match method {
            "templates.catalog" => json!([{"slug":"draft","version":1,"builtin":false}]),
            "templates.get" => gate()["run"]["template"].clone(),
            "runs.list" => json!([{"id":"a","goal":"Goal a","status":"running"}]),
            "runs.get" => run.clone(),
            "runs.events" => json!([]),
            _ => return Err(Error::Invalid),
        })
    });
    asked
}

fn only_reads(asked: &Rc<RefCell<Vec<String>>>) {
    for method in asked.borrow().iter() {
        let read = [".catalog", ".get", ".list", ".events", ".diff", ".records"];
        assert!(read.iter().any(|end| method.ends_with(end)), "{method}");
    }
}

fn settle(cx: &mut VisualTestContext) {
    for _ in 0..3 {
        cx.executor().advance_clock(Duration::from_secs(1));
        cx.run_until_parked();
        cx.update(|window, cx| {
            _ = window.draw(cx);
        });
    }
}

/// A session in a real window root, which gives Tab its meaning, focused as
/// the workspace focuses a pane.
fn open(cx: &mut TestAppContext, width: f32) -> (Entity<WorkflowsView>, VisualTestContext) {
    cx.update(gpui_kit::init);
    let built = Rc::new(RefCell::new(None));
    let slot = built.clone();
    let opening = cx.update(|cx| {
        gpui_kit::open_window(WindowOptions::default(), cx, move |window, cx| {
            let view = cx
                .new(|cx| WorkflowsView::session("/w".into(), Some("a".into()), false, window, cx));
            *slot.borrow_mut() = Some(view.clone());
            view
        })
    });
    let (handle, _) = cx.foreground_executor().block_test(opening).unwrap();
    let view: Entity<WorkflowsView> = built.borrow().clone().unwrap();
    let mut cx = VisualTestContext::from_window(handle, cx);
    cx.simulate_resize(size(px(width), px(900.)));
    settle(&mut cx);
    cx.update(|window, cx| view.focus_handle(cx).focus(window, cx));
    settle(&mut cx);
    (view, cx)
}

/// Each key down and up: a button is pressed when its key is let go.
fn press(cx: &mut VisualTestContext, keys: &'static str) {
    for key in keys.split(' ') {
        cx.simulate_keystrokes(key);
        cx.simulate_event(KeyUpEvent {
            keystroke: Keystroke::parse(key).unwrap(),
        });
        settle(cx);
    }
}

fn resize(cx: &mut VisualTestContext, rem: f32, width: f32) {
    cx.update(|window, _| window.set_rem_size(px(rem)));
    cx.simulate_resize(size(px(width), px(900.)));
    settle(cx);
}

fn on_toggle(view: &Entity<WorkflowsView>, cx: &mut VisualTestContext) -> bool {
    cx.update(|window, cx| view.read(cx).sidebar.toggle.is_focused(window))
}

fn on_panel(view: &Entity<WorkflowsView>, cx: &mut VisualTestContext) -> bool {
    cx.update(|window, cx| view.read(cx).sidebar.panel.is_focused(window))
}

fn shown(cx: &mut VisualTestContext) -> bool {
    cx.debug_bounds("session-rail").is_some()
}

#[gpui_kit::test]
fn the_sidebar_collapses_from_the_keyboard_at_any_width_and_stays_so(cx: &mut TestAppContext) {
    let asked = serve(gate());
    let (view, mut cx) = open(cx, 1200.);
    assert!(shown(&mut cx));
    press(&mut cx, "tab");
    assert!(on_toggle(&view, &mut cx));
    press(&mut cx, "enter");
    assert!(!shown(&mut cx));
    assert!(on_toggle(&view, &mut cx));
    // Polls, a narrower pane, a wider one and a larger interface keep it shut.
    for (rem, width) in [(16., 1200.), (16., 500.), (16., 1200.), (24., 1400.)] {
        resize(&mut cx, rem, width);
        assert!(!shown(&mut cx), "{rem} {width}");
        assert!(cx.debug_bounds("session-progress-toggle").is_some());
    }
    press(&mut cx, "space");
    for (rem, width) in [(24., 1400.), (16., 500.), (24., 420.), (16., 1200.)] {
        resize(&mut cx, rem, width);
        assert!(shown(&mut cx), "{rem} {width}");
        let rail = cx.debug_bounds("session-rail").unwrap();
        assert!(rail.right() <= px(width), "{rem} {width}: {rail:?}");
    }
    only_reads(&asked);
}

#[gpui_kit::test]
fn a_narrow_sidebar_opens_scrolls_and_closes_from_the_keyboard(cx: &mut TestAppContext) {
    let asked = serve(building());
    let (view, mut cx) = open(cx, 500.);
    assert!(!shown(&mut cx));
    press(&mut cx, "tab");
    assert!(on_toggle(&view, &mut cx));
    press(&mut cx, "enter");
    press(&mut cx, "tab");
    assert!(on_panel(&view, &mut cx));
    let top = |cx: &mut VisualTestContext| cx.debug_bounds("session-where").unwrap().top();
    let start = top(&mut cx);
    press(&mut cx, "down");
    let lower = top(&mut cx);
    assert!(lower < start);
    press(&mut cx, "up");
    assert_eq!(top(&mut cx), start);
    press(&mut cx, "pagedown");
    assert!(top(&mut cx) < lower);
    press(&mut cx, "home");
    assert_eq!(top(&mut cx), start);
    press(&mut cx, "end");
    let end = top(&mut cx);
    assert!(end < start);
    // A poll keeps the place read.
    settle(&mut cx);
    assert_eq!(top(&mut cx), end);
    press(&mut cx, "pageup");
    assert!(top(&mut cx) > end);
    press(&mut cx, "shift-tab");
    assert!(on_toggle(&view, &mut cx));
    press(&mut cx, "tab");
    press(&mut cx, "escape");
    assert!(!shown(&mut cx));
    assert!(on_toggle(&view, &mut cx));
    only_reads(&asked);
}

#[gpui_kit::test]
fn a_panel_that_yields_returns_focus_and_typing_is_left_alone(cx: &mut TestAppContext) {
    let mut run = building();
    run["run"]["status"] = json!("waiting_approval");
    run["implementation"]["question"] = json!({"id":"q","kind":"checks","reason":"Checks failed"});
    let asked = serve(run);
    let (view, mut cx) = open(cx, 1200.);
    press(&mut cx, "tab tab");
    assert!(on_panel(&view, &mut cx));
    resize(&mut cx, 16., 500.);
    assert!(!shown(&mut cx));
    assert!(on_toggle(&view, &mut cx));

    let comment = view.read_with(&cx, |v, _| v.implementation.comment.clone().unwrap());
    cx.update(|window, cx| comment.focus_handle(cx).focus(window, cx));
    cx.simulate_input("keep this");
    for width in [1200., 500.] {
        resize(&mut cx, 16., width);
        assert!(cx.update(|window, cx| comment.focus_handle(cx).is_focused(window)));
    }
    cx.read(|cx| assert_eq!(comment.read(cx).value().as_ref(), "keep this"));
    only_reads(&asked);
}

/// The five answers and the cost, as the sidebar words them.
fn facts(cx: &mut TestAppContext, run: Value) -> Vec<Vec<String>> {
    let asked = serve(run.clone());
    let (view, cx) = open(cx, 1200.);
    let snapshot = serde_json::from_value(run).unwrap();
    for id in [
        "session-where",
        "session-happening",
        "session-pending",
        "session-produced",
        "session-next",
        "session-cost",
    ] {
        let mut cx = cx.clone();
        assert!(cx.debug_bounds(id).is_some(), "{id}");
    }
    only_reads(&asked);
    view.read_with(&cx, |v, cx| {
        v.sidebar_facts(&snapshot, cx)
            .into_iter()
            .map(|(_, lines)| lines)
            .collect()
    })
}

const UNREPORTED: &str = "Not reported by the workflow service";

#[gpui_kit::test]
fn an_implementation_is_told_in_five_answers(cx: &mut TestAppContext) {
    assert_eq!(
        facts(cx, building()),
        [
            vec![
                "Implementation",
                "Phase 1 of 2: First",
                "Stage: Agents are working on tasks"
            ],
            vec!["Running", "Active agents: 2 running"],
            vec!["Nothing"],
            vec!["None yet"],
            vec![
                "Usual order from here:",
                "1. Merging the task copies",
                "2. Running your commands",
                "3. Reviewers are reading the change",
                "4. Waiting for your approval",
                "5. Moving the run branch",
                "6. Second",
                "Failed checks or reviewer findings can send work back, \
                 and the run may stop to ask you.",
            ],
            vec![UNREPORTED],
        ]
    );
}

#[gpui_kit::test]
fn a_benchmark_run_is_told_without_predicted_numbers(cx: &mut TestAppContext) {
    let run = driven(
        "optimization",
        "waiting_approval",
        json!({"status":"picking","stage":"pick","list":"l","round":1,"maxRounds":3,
            "proposals":[{"id":"p1","title":"Cache","predictedGainPct":40}]}),
    );
    assert_eq!(
        facts(cx, run),
        [
            vec![
                "Benchmark optimization",
                "Stage: Choose the changes to try",
                "Round 1 of 3"
            ],
            vec!["Waiting", "Active agents: None running"],
            vec![
                "Waiting for your choice",
                "Choose which changes to try in the conversation."
            ],
            vec!["None yet"],
            vec![
                "Usual order from here:",
                "1. Building a change",
                "2. Measuring the change against the kept commit",
                "3. Waiting for your approval",
                "4. Delivering the branch",
                "Only the changes you pick are built, and only measured wins are kept; \
                 if none wins, nothing is delivered.",
            ],
            vec![UNREPORTED],
        ]
    );
}

#[gpui_kit::test]
fn a_gate_names_its_choices_and_where_each_leads(cx: &mut TestAppContext) {
    let answers = facts(cx, gate());
    assert_eq!(answers[0], ["Text draft", "Step: Check"]);
    assert_eq!(answers[1], ["Waiting", "Active agents: None running"]);
    assert_eq!(
        answers[2],
        [
            "Waiting for your decision",
            "Read the output, then decide in the conversation.",
            "Choices: Approve, Reject, Request changes"
        ]
    );
    assert_eq!(answers[3], ["plan"]);
    assert_eq!(
        answers[4],
        [
            "If this step goes ahead:",
            "1. Ship",
            "Reject → End of run",
            "Request changes → Draft"
        ]
    );
}

#[gpui_kit::test]
fn a_completed_run_claims_nothing_more(cx: &mut TestAppContext) {
    let mut run = gate();
    run["run"]["status"] = json!("completed");
    run["run"]["node"] = json!("end");
    let answers = facts(cx, run);
    assert_eq!(answers[0], ["Text draft"]);
    assert_eq!(answers[1], ["Completed", "Active agents: None running"]);
    assert_eq!(answers[2], ["Nothing"]);
    assert_eq!(answers[4], ["Nothing more: the run has ended."]);
}

#[gpui_kit::test]
fn a_paused_run_says_how_to_go_on_and_an_unknown_state_claims_nothing(cx: &mut TestAppContext) {
    let mut paused = gate();
    paused["run"]["status"] = json!("paused");
    paused["reason"] = json!("operator pause");
    paused["run"]["template"]["name"] = Value::Null;
    let asked = serve(paused.clone());
    let (view, cx) = open(cx, 1200.);
    let says = |value: &Value, cx: &VisualTestContext| {
        let snapshot = serde_json::from_value(value.clone()).unwrap();
        view.read_with(cx, |v, cx| {
            v.sidebar_facts(&snapshot, cx).map(|(_, lines)| lines)
        })
    };
    let answers = says(&paused, &cx);
    // With no name and no known kind, nothing is made up.
    assert_eq!(answers[0], ["Workflow", "Step: Check"]);
    assert_eq!(answers[1][0], "Paused");
    assert_eq!(
        answers[2],
        [
            "Paused",
            "Resume the run from the conversation.",
            "Stopped: operator pause"
        ]
    );
    let mut unknown = paused.clone();
    unknown["run"]["status"] = json!("warming");
    let answers = says(&unknown, &cx);
    assert_eq!(answers[1][0], "warming");
    assert_eq!(answers[2], [UNREPORTED]);
    assert_eq!(
        answers[4],
        ["The service does not report enough to say what follows."]
    );
    only_reads(&asked);
}

#[gpui_kit::test]
fn planning_reviews_and_publishing_are_told_from_their_own_state(cx: &mut TestAppContext) {
    let mut planning = gate();
    planning["nextTurns"] = json!(1);
    planning["run"]["node"] = json!("topics");
    planning["run"]["template"] = json!({"name":"Planning","planning":true,"entry":"topics",
        "limits":{"maxAttemptsPerNode":3},"nodes":[
        {"id":"topics","type":"items","next":{"confirmed":"research","rejected":"end"}},
        {"id":"research","type":"fanout","next":{"success":"end"}},{"id":"end"}]});
    let local: Value = serde_json::from_str(include_str!(
        "../../../../core/src/workflows/fixtures/local-review/snapshot.json"
    ))
    .unwrap();
    let mut pull = gate();
    pull["run"]["status"] = json!("running");
    pull["run"]["node"] = json!("read");
    pull["run"]["template"] = json!({"repository":"pull-request","review":true,"entry":"read",
        "limits":{"maxAttemptsPerNode":3},"nodes":[
        {"id":"read","type":"pull-request","next":{"success":"end"}},{"id":"end"}]});
    let mut push = gate();
    push["run"]["status"] = json!("completed");
    push["run"]["node"] = json!("end");
    push["artifacts"] = json!({});
    push["pushed"] = json!(true);
    push["run"]["template"] = json!({"entry":"publish","limits":{"maxAttemptsPerNode":3},
        "nodes":[{"id":"publish","type":"publish","next":{"success":"end"}},{"id":"end"}]});

    serve(gate());
    let (view, cx) = open(cx, 1200.);
    let says = |value: &Value| {
        let snapshot = serde_json::from_value(value.clone()).unwrap();
        view.read_with(&cx, |v, cx| {
            v.sidebar_facts(&snapshot, cx).map(|(_, lines)| lines)
        })
    };
    let answers = says(&planning);
    assert_eq!(answers[0], ["Planning", "Step: topics"]);
    assert_eq!(
        answers[2],
        [
            "Waiting for you to confirm topics",
            "Check the topics in the conversation, then confirm or reject them.",
            "Choices: Confirm, Reject"
        ]
    );
    assert_eq!(
        answers[4],
        [
            "If this step goes ahead:",
            "1. research",
            "Reject → End of run"
        ]
    );
    let answers = says(&local);
    assert_eq!(answers[0][0], "Local review");
    let answers = says(&pull);
    assert_eq!(answers[0], ["PR review", "Step: read"]);
    assert_eq!(answers[2], ["Run the next step from the conversation."]);
    assert_eq!(answers[4], ["If this step goes ahead, the run ends."]);
    let answers = says(&push);
    assert_eq!(answers[0], ["Push & open PR"]);
    assert_eq!(answers[2], ["Nothing"]);
    assert_eq!(answers[3], ["Push confirmed"]);
    assert_eq!(answers[4], ["Nothing more: the run has ended."]);
}
