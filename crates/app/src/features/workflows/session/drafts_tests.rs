//! What is written and not sent survives the view it was written in.
use super::*;
use crate::features::workflows::drafts;
use gpui_kit::Focusable as _;

fn asking(questions: &[&str]) -> Value {
    planning("agent", json!({"questions":questions}))
}

fn view_of<'a>(
    cx: &'a mut TestAppContext,
    run: Option<&str>,
    draft: Option<&str>,
) -> (Entity<WorkflowsView>, &'a mut VisualTestContext) {
    let (run, draft) = (run.map(str::to_owned), draft.map(str::to_owned));
    let (view, cx) = cx.add_window_view(|window, cx| {
        let host = crate::features::workflows::Host::local();
        let mut view = WorkflowsView::session(host, "/w".into(), run, false, window, cx);
        if let Some(draft) = draft {
            view.set_draft(draft, window, cx);
        }
        view
    });
    cx.simulate_resize(size(px(1200.), px(1800.)));
    settle(cx);
    (view, cx)
}

fn answers(view: &Entity<WorkflowsView>, cx: &VisualTestContext) -> Vec<String> {
    view.read_with(cx, |v, cx| {
        let fields = v.planning.fields.iter();
        fields
            .map(|(f, _)| f.read(cx).value().to_string())
            .collect()
    })
}

/// Type `text` into `field`, as the keyboard does.
fn typed(
    field: &Entity<gpui_kit::component::input::TextareaState>,
    text: &str,
    cx: &mut VisualTestContext,
) {
    cx.update(|window, cx| field.focus_handle(cx).focus(window, cx));
    cx.simulate_input(text);
    settle(cx);
}

fn first_answer(
    view: &Entity<WorkflowsView>,
    cx: &VisualTestContext,
) -> Entity<gpui_kit::component::input::TextareaState> {
    view.read_with(cx, |v, _| v.planning.fields[0].0.clone())
}

fn kept(cx: &mut TestAppContext, file: &std::path::Path) {
    cx.executor().advance_clock(Duration::from_secs(1));
    cx.run_until_parked();
    // As the next start reads them.
    cx.update(|cx| drafts::open(Some(file.to_owned()), cx));
}

#[gpui_kit::test]
fn answers_outlive_the_view_and_go_when_sent_or_their_question_does(cx: &mut TestAppContext) {
    let dir = crate::TestDir::new();
    let file = dir.0.join("drafts.json");
    cx.update(gpui_kit::init);
    cx.update(|cx| drafts::open(Some(file.clone()), cx));
    let service = serve(asking(&["Which store?", "When?"]));
    let (view, window) = view_of(cx, Some("a"), None);
    typed(&first_answer(&view, window), "Files", window);
    kept(cx, &file);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        let mode = std::fs::metadata(&file).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
    }
    let (view, window) = view_of(cx, Some("a"), None);
    assert_eq!(answers(&view, window), ["Files", ""]);
    // The question is gone: so is its draft, also when it comes back.
    for questions in [&["Where?"][..], &["Which store?", "When?"]] {
        service.borrow_mut().run = edit(asking(questions), |run| {
            run["seq"] = json!(4 + questions.len())
        });
        settle(window);
    }
    assert_eq!(answers(&view, window), ["", ""]);
    // Sent, they go.
    cx.update(|cx| drafts::set(["".into(), "a".into(), "q:When?".into()], "Now", cx));
    let (view, window) = view_of(cx, Some("a"), None);
    typed(&first_answer(&view, window), "Disk", window);
    service.borrow_mut().run = edit(asking(&["Which store?", "When?"]), |run| {
        run["seq"] = json!(9)
    });
    settle(window);
    click(window, "answers.submit");
    settle(window);
    assert_eq!(sent(&service).len(), 1);
    kept(cx, &file);
    assert_eq!(std::fs::read_to_string(&file).unwrap(), "[]");
}

/// A paused run shows no note field, and asks again when it goes on.
#[gpui_kit::test]
fn a_pause_keeps_an_unsent_note(cx: &mut TestAppContext) {
    let dir = crate::TestDir::new();
    let file = dir.0.join("drafts.json");
    cx.update(gpui_kit::init);
    cx.update(|cx| drafts::open(Some(file.clone()), cx));
    let key = || ["".into(), "a".into(), "note:gate".into()];
    for (status, left) in [("paused", Some("Keep the API")), ("completed", None)] {
        cx.update(|cx| drafts::set(key(), "Keep the API", cx));
        serve(edit(asking(&[]), |run| {
            run["run"]["status"] = json!(status);
            run.as_object_mut().unwrap().remove("questions");
        }));
        let (_, window) = view_of(cx, Some("a"), None);
        settle(window);
        let kept = cx.update(|cx| drafts::get(&key(), cx));
        assert_eq!(kept.as_deref(), left, "{status}");
    }
}

#[gpui_kit::test]
fn a_new_forms_goal_comes_back_with_its_pane_and_no_other(cx: &mut TestAppContext) {
    let dir = crate::TestDir::new();
    let file = dir.0.join("drafts.json");
    cx.update(gpui_kit::init);
    cx.update(|cx| drafts::open(Some(file.clone()), cx));
    serve(gate());
    let (view, window) = view_of(cx, None, None);
    let draft = view.read_with(window, |v, _| v.draft().unwrap().to_owned());
    let field = view.read_with(window, |v, _| v.goal.clone());
    typed(&field, "Ship it", window);
    kept(cx, &file);
    let goal = |view: &Entity<WorkflowsView>, cx: &VisualTestContext| {
        view.read_with(cx, |v, cx| v.goal.read(cx).value().to_string())
    };
    let (view, window) = view_of(cx, None, Some(&draft));
    assert_eq!(goal(&view, window), "Ship it");
    let (view, window) = view_of(cx, None, None);
    assert_eq!(goal(&view, window), "");
}
