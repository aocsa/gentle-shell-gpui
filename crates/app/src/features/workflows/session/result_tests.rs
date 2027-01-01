//! An ended run opens on its result: never on an empty page, and never
//! scrolled past what it holds.
use super::*;

/// The engine's "Standard Development" template, which ends with what was
/// built under a name that is no step's.
fn standard() -> Value {
    json!({"name":"Standard Development","entry":"plan","limits":{"maxAttemptsPerNode":3},
        "nodes":[
        {"id":"plan","type":"agent","output":"proposal","next":{"success":"approve"}},
        {"id":"approve","type":"approval","input":"proposal",
            "next":{"approved":"implement","rejected":"cancelled"}},
        {"id":"implement","type":"agent","input":"proposal","output":"implementation",
            "next":{"success":"review"}},
        {"id":"review","type":"agent","input":"implementation","output":"review",
            "next":{"success":"complete","changes_requested":"needs_attention"}},
        {"id":"needs_attention","type":"approval","input":"review",
            "next":{"rework":"implement","cancel":"cancelled"}},
        {"id":"complete","type":"terminal"},{"id":"cancelled","type":"terminal"}]})
}

fn long(what: &str) -> String {
    (1..30)
        .map(|n| format!("{what}, paragraph {n}.\n\n"))
        .collect()
}

/// The events of a run that went through `routes`.
fn events(routes: &[&str]) -> Value {
    let each = routes.iter().enumerate();
    each.map(|(n, kind)| json!({"seq":n + 1,"kind":kind}))
        .collect()
}

const ONCE: [&str; 4] = ["success", "approved", "success", "success"];
const TWICE: [&str; 7] = [
    "success",
    "approved",
    "success",
    "changes_requested",
    "rework",
    "success",
    "success",
];

fn run(status: &str, node: &str, artifacts: Value) -> Value {
    json!({"id":"a","seq":20,"attempts":{"plan":1,"implement":2,"review":2},
        "artifacts":artifacts,
        "run":{"goal":"Goal a","status":status,"node":node,"template":standard()}})
}

fn finished() -> Value {
    let artifacts = json!({"proposal":long("The plan"),"implementation":long("What was built"),
        "review":"The review found nothing to change.\n\nAll checks ran."});
    run("completed", "complete", artifacts)
}

/// Its page, in a window as short as a laptop's.
fn page<'a>(
    cx: &'a mut TestAppContext,
    service: &Rc<RefCell<Service>>,
    routes: &[&str],
) -> (Entity<WorkflowsView>, &'a mut VisualTestContext) {
    service.borrow_mut().events = events(routes);
    let (view, cx) = open(cx);
    cx.simulate_resize(size(px(1000.), px(700.)));
    settle(cx);
    (view, cx)
}

/// The top of `id` is where the person can see it.
fn on_screen(view: &Entity<WorkflowsView>, cx: &mut VisualTestContext, id: &'static str) {
    let viewport = view.read_with(cx, |v, _| v.body_scroll.bounds());
    let at = cx
        .debug_bounds(id)
        .unwrap_or_else(|| panic!("missing {id}"));
    assert!(
        at.top() >= viewport.top() && at.top() < viewport.bottom() - px(20.),
        "{id} at {at:?} is not on screen {viewport:?}"
    );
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

fn opens_on_the_result(view: &Entity<WorkflowsView>, cx: &mut VisualTestContext) {
    on_screen(view, cx, "output-implementation");
    on_screen(view, cx, "session-step-heading");
    assert_eq!(worded(cx, "session-step-heading"), "Result");
    // Formatted, not as written.
    shown(cx, &["output-doc-implementation"]);
}

#[gpui_kit::test]
fn a_finished_text_run_opens_on_what_its_review_read(cx: &mut TestAppContext) {
    let service = serve(finished());
    let (view, cx) = page(cx, &service, &ONCE);
    opens_on_the_result(&view, cx);
}

#[gpui_kit::test]
fn so_does_one_that_went_through_a_rework(cx: &mut TestAppContext) {
    let service = serve(finished());
    let (view, cx) = page(cx, &service, &TWICE);
    opens_on_the_result(&view, cx);
}

#[gpui_kit::test]
fn a_page_on_screen_while_the_run_finishes_lands_on_the_result(cx: &mut TestAppContext) {
    for routes in [&ONCE[..], &TWICE[..]] {
        let mut working = run(
            "running",
            "review",
            json!({"proposal":long("The plan"),"implementation":long("What was built")}),
        );
        working["seq"] = json!(routes.len());
        working["attempt"] = json!("x");
        let service = serve(working);
        let (view, cx) = page(cx, &service, &routes[..routes.len() - 1]);
        service.borrow_mut().events = events(routes);
        service.borrow_mut().run = finished();
        settle(cx);
        opens_on_the_result(&view, cx);
    }
}

#[gpui_kit::test]
fn the_other_outputs_follow_folded_the_review_first(cx: &mut TestAppContext) {
    let service = serve(finished());
    let (view, cx) = page(cx, &service, &ONCE);
    cx.simulate_resize(size(px(1000.), px(6000.)));
    settle(cx);
    hidden(cx, &["output-review", "output-proposal", "fold-results"]);
    let at = |cx: &mut VisualTestContext, id| cx.debug_bounds(id).expect(id);
    let result = at(cx, "output-implementation");
    let review = at(cx, "fold-after-review");
    let proposal = at(cx, "fold-after-proposal");
    assert!(result.bottom() <= review.top() && review.bottom() <= proposal.top());
    click(cx, "fold-after-review");
    shown(cx, &["output-review"]);
    hidden(cx, &["output-proposal"]);
    // A result picked in the sidebar opens its fold.
    let snapshot: gentle_core::workflows::Snapshot = serde_json::from_value(finished()).unwrap();
    cx.update(|_, cx| {
        view.update(cx, |v, cx| {
            let target = v.output_target(&snapshot, &[], "proposal").unwrap();
            v.show_result(&target);
            cx.notify();
        })
    });
    settle(cx);
    shown(cx, &["output-proposal"]);
}

#[gpui_kit::test]
fn a_run_rejected_at_its_plan_leads_with_the_plan(cx: &mut TestAppContext) {
    let mut rejected = run(
        "cancelled",
        "cancelled",
        json!({"proposal":long("The plan")}),
    );
    rejected["attempts"] = json!({"plan":1});
    let service = serve(rejected);
    let (view, cx) = page(cx, &service, &["success", "rejected"]);
    on_screen(&view, cx, "output-proposal");
    assert_eq!(worded(cx, "session-step-heading"), "Result");
}

#[gpui_kit::test]
fn a_run_that_ended_with_nothing_says_how(cx: &mut TestAppContext) {
    for (status, said) in [
        (
            "cancelled",
            "The run was cancelled before it made anything.",
        ),
        ("failed", "The run failed before it made anything."),
        ("completed", "The run completed and left no output."),
    ] {
        let mut ended = run(status, "cancelled", json!({}));
        ended["attempts"] = json!({});
        let service = serve(ended);
        let (view, cx) = page(cx, &service, &[]);
        on_screen(&view, cx, "session-ended-words");
        assert_eq!(worded(cx, "session-ended-words"), said);
    }
}

/// Another kind of run whose current step holds nothing: no room is made
/// under it, so nothing above it is scrolled away.
#[gpui_kit::test]
fn an_ended_run_with_no_current_step_is_not_scrolled_past_its_page(cx: &mut TestAppContext) {
    let mut working = planning("agent", json!({"nextTurns":1}));
    working["run"]["status"] = json!("running");
    working["run"]["goal"] = json!("Plan\n\nIn two lines");
    let mut ended = working.clone();
    ended["seq"] = json!(4);
    ended["run"]["status"] = json!("cancelled");
    ended["run"]["node"] = json!("end");
    let service = serve(working);
    let (view, cx) = page(cx, &service, &[]);
    service.borrow_mut().run = ended;
    settle(cx);
    on_screen(&view, cx, "session-input");
}
