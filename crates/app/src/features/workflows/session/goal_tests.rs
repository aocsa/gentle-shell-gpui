//! Choosing a workflow puts the cursor in the goal, keeping what is typed.
use super::*;
use gpui_kit::Focusable as _;

#[gpui_kit::test]
fn choosing_a_workflow_focuses_the_goal_and_keeps_it(cx: &mut TestAppContext) {
    serve(gate());
    cx.update(gpui_kit::init);
    let (view, cx) = cx.add_window_view(|window, cx| {
        let host = crate::features::workflows::Host::local();
        WorkflowsView::session(host, "/w".into(), None, false, window, cx)
    });
    cx.simulate_resize(size(px(1200.), px(1800.)));
    settle(cx);
    cx.update(|window, cx| {
        view.update(cx, |v, cx| {
            v.goal.update(cx, |s, cx| s.set_value("Ship", window, cx));
        })
    });
    click(cx, "template-picked-draft");
    let (focused, goal) = cx.update(|window, cx| {
        let goal = view.read(cx).goal.clone();
        let focused = goal.focus_handle(cx).is_focused(window);
        (focused, goal.read(cx).value().to_string())
    });
    assert!(focused);
    assert_eq!(goal, "Ship");
}
