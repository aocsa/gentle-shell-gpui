use super::super::{Error, WorkflowsView};
use super::{current_color, marked};
use crate::platform::workflows::fake;
use crate::shared::ui;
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
            let view = cx.new(|cx| {
                WorkflowsView::session(
                    crate::features::workflows::Host::local(),
                    "/w".into(),
                    Some("a".into()),
                    false,
                    window,
                    cx,
                )
            });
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
    press(&mut cx, "tab tab");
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
    press(&mut cx, "tab tab");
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
    press(&mut cx, "tab tab tab");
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

/// The sections of a sidebar as it words them, a step with its mark.
fn sections(
    view: &Entity<WorkflowsView>,
    cx: &VisualTestContext,
    run: &Value,
) -> Vec<(&'static str, Vec<String>)> {
    let snapshot = serde_json::from_value(run.clone()).unwrap();
    view.read_with(cx, |v, cx| {
        v.sidebar_sections(&snapshot, &[], cx)
            .into_iter()
            .map(|section| {
                let rows = section.rows.into_iter().map(|row| {
                    let glyph = row.mark.map(|mark| marked(mark).0);
                    glyph.map_or_else(|| row.text.clone(), |g| format!("{g} {}", row.text))
                });
                (section.id, rows.collect())
            })
            .collect()
    })
}

/// The same for a run on screen, whose sections are all drawn.
fn facts(cx: &mut TestAppContext, run: Value) -> Vec<(&'static str, Vec<String>)> {
    let asked = serve(run.clone());
    let (view, cx) = open(cx, 1200.);
    let facts = sections(&view, &cx, &run);
    for id in [
        "session-where",
        "session-next",
        "session-happening",
        "session-pending",
        "session-produced",
    ] {
        let mut cx = cx.clone();
        let listed = facts.iter().any(|(section, _)| *section == id);
        assert_eq!(cx.debug_bounds(id).is_some(), listed, "{id}");
    }
    let mut drawn = cx.clone();
    assert!(drawn.debug_bounds("session-cost").is_none());
    only_reads(&asked);
    facts
}

/// The sections expected, in order.
fn told(expected: &[(&'static str, &[&str])]) -> Vec<(&'static str, Vec<String>)> {
    expected
        .iter()
        .map(|(id, rows)| (*id, rows.iter().map(|r| r.to_string()).collect()))
        .collect()
}

const USUAL: &str = "Upcoming steps show the usual order.";
const AHEAD: &str = "Upcoming steps apply if this one goes ahead.";
const ENDED: &str = "Nothing more: the run has ended.";

#[gpui_kit::test]
fn an_implementation_lists_its_stages_once_and_the_later_ones_as_to_come(cx: &mut TestAppContext) {
    assert_eq!(
        facts(cx, building()),
        told(&[
            (
                "session-where",
                &[
                    "Phase 1 of 2: First",
                    "✓ Split the phase into tasks",
                    "● Agents are working on tasks",
                    "○ Merge the task copies",
                    "○ Run your commands",
                    "○ Reviewers read the change",
                    "○ You approve",
                    "○ Move the run branch",
                    "○ Second",
                ]
            ),
            (
                "session-next",
                &[
                    USUAL,
                    "Failed checks or reviewer findings can send work back, \
                     and the run may stop to ask you.",
                ]
            ),
            ("session-happening", &["2 running"]),
            ("session-pending", &["Nothing"]),
            ("session-produced", &["None yet"]),
        ])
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
        told(&[
            (
                "session-where",
                &[
                    "Round 1 of 3",
                    "✓ Measure the baseline",
                    "✓ Agents analyse",
                    "● Choose the changes to try",
                    "○ Build a change",
                    "○ Measure the change against the kept commit",
                    "○ You approve",
                    "○ Deliver the branch",
                ]
            ),
            (
                "session-next",
                &[
                    USUAL,
                    "Only the changes you pick are built, and only measured wins are kept; \
                     if none wins, nothing is delivered.",
                ]
            ),
            ("session-pending", &["Waiting for your choice"]),
            ("session-produced", &["None yet"]),
        ])
    );
}

/// The text workflow after its draft.
fn drafted() -> Value {
    let mut run = gate();
    run["attempts"] = json!({"draft":1});
    run
}

#[gpui_kit::test]
fn a_gate_names_its_choices_and_where_each_leads(cx: &mut TestAppContext) {
    assert_eq!(
        facts(cx, drafted()),
        told(&[
            ("session-where", &["✓ Draft", "● Check", "○ Ship"]),
            (
                "session-next",
                &[AHEAD, "Reject → End of run", "Request changes → Draft"]
            ),
            ("session-pending", &["Waiting for your decision"]),
            ("session-produced", &["Plan"]),
        ])
    );
}

#[gpui_kit::test]
fn a_completed_run_claims_nothing_more(cx: &mut TestAppContext) {
    let mut run = drafted();
    run["run"]["status"] = json!("completed");
    run["run"]["node"] = json!("end");
    assert_eq!(
        facts(cx, run),
        told(&[
            ("session-where", &["✓ Draft", "– Check", "– Ship"]),
            ("session-next", &[ENDED]),
            ("session-pending", &["Nothing"]),
            ("session-produced", &["Plan"]),
        ])
    );
}

#[gpui_kit::test]
fn a_paused_run_says_how_to_go_on_and_an_unknown_state_claims_nothing(cx: &mut TestAppContext) {
    let mut paused = drafted();
    paused["run"]["status"] = json!("paused");
    paused["reason"] = json!("operator pause");
    paused["run"]["template"]["name"] = Value::Null;
    let asked = serve(paused.clone());
    let (view, cx) = open(cx, 1200.);
    // With no name and no known kind, nothing is made up.
    let snapshot = serde_json::from_value(paused.clone()).unwrap();
    view.read_with(&cx, |v, cx| {
        assert_eq!(v.workflow_name(&snapshot, cx), "Workflow")
    });
    let answers = sections(&view, &cx, &paused);
    assert_eq!(answers[0].1, ["✓ Draft", "● Check", "○ Ship"]);
    assert_eq!(answers[2].1, ["Paused"]);
    let mut unknown = paused.clone();
    unknown["run"]["status"] = json!("warming");
    assert_eq!(
        sections(&view, &cx, &unknown),
        told(&[
            ("session-where", &["✓ Draft", "● Check", "○ Ship"]),
            ("session-produced", &["Plan"]),
        ])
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
        let name = view.read_with(&cx, |v, cx| v.workflow_name(&snapshot, cx));
        (name, sections(&view, &cx, value))
    };
    let of = |answers: &[(&'static str, Vec<String>)], id: &str| {
        let found = answers.iter().find(|(section, _)| *section == id);
        found.map(|(_, rows)| rows.clone()).unwrap_or_default()
    };
    let (name, answers) = says(&planning);
    assert_eq!(name, "Planning");
    assert_eq!(of(&answers, "session-where"), ["● Topics", "○ Research"]);
    assert_eq!(
        of(&answers, "session-pending"),
        ["Waiting for you to confirm topics"]
    );
    assert_eq!(of(&answers, "session-next"), [AHEAD, "Reject → End of run"]);
    // A workflow the app knows goes by its card's name.
    let (name, _) = says(&local);
    assert_eq!(name, "Review my branch");
    let (name, answers) = says(&pull);
    assert_eq!(name, "PR review");
    assert_eq!(of(&answers, "session-where"), ["● Read"]);
    assert_eq!(
        of(&answers, "session-pending"),
        ["Your go-ahead for the next step"]
    );
    assert_eq!(
        of(&answers, "session-next"),
        ["If this step goes ahead, the run ends."]
    );
    let (name, answers) = says(&push);
    assert_eq!(name, "Push & open PR");
    assert_eq!(of(&answers, "session-pending"), ["Nothing"]);
    assert_eq!(of(&answers, "session-produced"), ["Push confirmed"]);
    assert_eq!(of(&answers, "session-next"), [ENDED]);
}

#[gpui_kit::test]
fn a_fold_and_a_result_open_from_the_keyboard(cx: &mut TestAppContext) {
    let asked = serve(drafted());
    let (_, mut cx) = open(cx, 1200.);
    assert!(cx.debug_bounds("output-plan").is_some());
    assert!(cx.debug_bounds("session-input").is_none());
    // Menu, Progress, the sidebar, its one result, its details, then the
    // thread's grouped line and, once open, the goal inside it.
    press(&mut cx, "tab tab tab tab tab enter");
    assert!(cx.debug_bounds("about-workflow").is_some());
    press(&mut cx, "space");
    assert!(cx.debug_bounds("about-workflow").is_none());
    press(&mut cx, "tab enter");
    assert!(cx.debug_bounds("fold-goal").is_some());
    press(&mut cx, "tab enter");
    assert!(cx.debug_bounds("session-input").is_some());
    press(&mut cx, "space");
    assert!(cx.debug_bounds("session-input").is_none());
    only_reads(&asked);
}

/// A result is named by its step when that step made it and nothing else.
#[gpui_kit::test]
fn a_result_is_named_by_its_step_only_when_that_names_it(cx: &mut TestAppContext) {
    let mut run = drafted();
    run["artifacts"] = json!({"draft":"Words","plan":"Plan"});
    let answers = facts(cx, run);
    let produced = &answers.iter().find(|(id, _)| *id == "session-produced");
    assert_eq!(produced.unwrap().1, ["Draft", "Plan"]);
}

/// A step the template gives no label shows its id as words.
#[gpui_kit::test]
fn a_step_without_a_label_is_listed_in_words(cx: &mut TestAppContext) {
    let mut run = drafted();
    run["run"]["template"]["nodes"][2] =
        json!({"id":"diagram-second-pass","type":"agent","next":{"success":"end"}});
    run["run"]["template"]["nodes"][1]["next"]["approved"] = json!("diagram-second-pass");
    let answers = facts(cx, run);
    assert!(
        answers[0].1.contains(&"○ Diagram second pass".into()),
        "{answers:?}"
    );
}

/// Everything listed of a Planning run can be opened, or repeats what is
/// listed and is left out.
#[gpui_kit::test]
fn every_result_of_a_planning_run_opens(cx: &mut TestAppContext) {
    let diagram = |name: &str| format!("{{\".ai-helper/planning/diagrams/{name}\":\"{{}}\"}}");
    let mut run = gate();
    run["artifacts"] = json!({"architecture":"# A","proposal":"{}","research":"joined",
        "topics":"[\"api\"]","draft":"words","diagrams":diagram("01-a.json"),
        "additional":diagram("02-b.json"),"blank":" "});
    run["structured"] = json!({"proposal":{"sections":[{"title":"One","body":"Body"}]}});
    run["fanouts"] = json!({"research":{"items":[
        {"status":"done","slug":"api","artifact":"notes"}]}});
    run["attempts"] = json!({"research":1});
    run["run"]["node"] = json!("accept");
    run["run"]["status"] = json!("running");
    run["run"]["template"] = json!({"name":"Planning","planning":true,"entry":"research",
        "limits":{"maxAttemptsPerNode":3},"nodes":[
        {"id":"research","type":"fanout","next":{"success":"accept"}},
        {"id":"accept","type":"approval","input":"proposal","next":{"approved":"end"}},
        {"id":"end"}]});
    serve(run.clone());
    let (view, mut cx) = open(cx, 1200.);
    let snapshot: gentle_core::workflows::Snapshot = serde_json::from_value(run).unwrap();
    let produced = view.read_with(&cx, |v, cx| {
        let sections = v.sidebar_sections(&snapshot, &[], cx);
        let results = sections
            .iter()
            .find(|s| s.id == "session-produced")
            .unwrap();
        let listed = results.rows.iter();
        listed
            .map(|row| (row.text.clone(), row.target.is_some()))
            .collect::<Vec<_>>()
    });
    assert!(produced.iter().all(|(_, opens)| *opens), "{produced:?}");
    let names: Vec<_> = produced.iter().map(|(name, _)| name.as_str()).collect();
    for name in ["Architecture", "Draft", "Topics", "Diagrams", "Additional"] {
        assert!(names.contains(&name), "{name}: {names:?}");
    }
    assert!(
        !names.contains(&"proposal") && !names.contains(&"blank"),
        "{names:?}"
    );
    assert!(names.contains(&"Proposal sections: 1"), "{names:?}");
    // What only the service's own entry holds opens in the thread.
    assert!(cx.debug_bounds("output-topics").is_none());
    let topics = view.read_with(&cx, |v, _| v.output_target(&snapshot, &[], "topics"));
    view.update(&mut cx, |v, cx| {
        v.show_result(&topics.unwrap());
        cx.notify();
    });
    settle(&mut cx);
    assert!(cx.debug_bounds("output-topics").is_some());
}

#[gpui_kit::test]
fn the_current_mark_takes_the_colour_of_the_state_chip(cx: &mut TestAppContext) {
    cx.update(gpui_kit::init);
    let waiting: Value = gate();
    let mut working = gate();
    working["run"]["status"] = json!("running");
    let mut paused = gate();
    paused["run"]["status"] = json!("paused");
    cx.update(|_| {
        for (run, color) in [
            (waiting, ui::warning()),
            (working, ui::accent()),
            (paused, ui::warning()),
        ] {
            let snapshot = serde_json::from_value(run).unwrap();
            assert_eq!(current_color(&snapshot), color);
        }
    });
}

#[gpui_kit::test]
fn the_sidebar_scrolls_from_its_scrollbar(cx: &mut TestAppContext) {
    let asked = serve(building());
    let (view, mut cx) = open(cx, 1200.);
    let cx = &mut cx;
    cx.simulate_resize(size(px(1200.), px(300.)));
    settle(cx);
    let offset =
        |cx: &mut VisualTestContext| view.read_with(cx, |v, _| v.sidebar.scroll.offset().y);
    assert_eq!(offset(cx), px(0.));
    let rail = cx.debug_bounds("session-rail").expect("the sidebar");
    let at = gpui_kit::point(rail.right() - px(6.), rail.bottom() - px(8.));
    cx.simulate_mouse_move(at, None, Default::default());
    settle(cx);
    cx.simulate_mouse_down(at, gpui_kit::MouseButton::Left, Default::default());
    settle(cx);
    assert!(offset(cx) < px(0.), "{:?}", offset(cx));
    only_reads(&asked);
}
