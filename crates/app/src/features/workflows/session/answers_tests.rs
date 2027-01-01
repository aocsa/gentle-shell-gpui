//! While answers are missing, the box says how many, and Send goes to the
//! first empty one.
use super::*;
use gpui_kit::Focusable as _;

#[gpui_kit::test]
fn send_counts_the_answers_and_goes_to_the_first_empty_one(cx: &mut TestAppContext) {
    let service = serve(planning(
        "agent",
        json!({"questions":["Which?","When?","Why?"]}),
    ));
    let (view, cx) = open(cx);
    write(&view, cx, "answers", "Files");
    let said = view.read_with(cx, |v, cx| {
        let s = v.shown_run().unwrap();
        v.answers_counted(s, cx)
    });
    shown(cx, &["answered-count"]);
    assert_eq!(said.as_deref(), Some("1 of 3 answered"));
    click(cx, "answers.submit-disabled");
    assert!(sent(&service).is_empty());
    let focused = cx.update(|window, cx| {
        let v = view.read(cx);
        v.planning.fields[1].0.focus_handle(cx).is_focused(window)
    });
    assert!(focused);
}
