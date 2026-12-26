//! Times come from the run's page alone, and a step at work counts on.
use super::*;

#[gpui_kit::test]
fn a_steps_time_shows_and_counts_on_only_while_it_works(cx: &mut TestAppContext) {
    let service = serve(gate());
    let (view, cx) = open(cx);
    // A run that says no time shows none, nor room for it.
    hidden(cx, &["step-time-gate"]);
    service.borrow_mut().run = edit(gate(), |run| {
        run["seq"] = json!(4);
        run["now"] = json!(100_000);
        run["times"] = json!([{"node":"draft","start":0,"end":12_000},
            {"node":"gate","start":95_000}]);
    });
    settle(cx);
    shown(cx, &["step-time-gate"]);
    let said = |node: &'static str, cx: &mut VisualTestContext| {
        view.read_with(cx, |v, cx| {
            let s = v.shown_run().unwrap();
            v.time_said(s, node, cx)
        })
    };
    assert_eq!(said("draft", cx), Some(("12.0s".into(), false)));
    let (first, live) = said("gate", cx).unwrap();
    assert!(live, "{first}");
    // As three seconds after the run was read, by this computer's clock.
    view.update(cx, |v, _| {
        v.read_at = v.read_at.map(|read| read - Duration::from_secs(3))
    });
    assert_eq!(first, "5.0s");
    assert_eq!(said("gate", cx).unwrap().0, "8.0s");
}
