//! A text whose reviewer asked for changes: fixed in one press, or with a note
//! the person adds.
use super::reading::name;
use super::*;
use gpui_kit::Modifiers;

/// A text run that waits after its review asked for changes.
fn reviewed() -> Value {
    edit(gate(), |run| {
        run["run"]["node"] = json!("needs_attention");
        run["run"]["template"] = json!({"name":"Standard Development","entry":"implement",
            "limits":{"maxAttemptsPerNode":3},"nodes":[
            {"id":"implement","type":"agent","next":{"success":"review"}},
            {"id":"review","type":"agent","input":"implementation",
                "next":{"success":"end","changes_requested":"needs_attention"}},
            {"id":"needs_attention","type":"approval","input":"review",
                "next":{"rework":"implement","cancel":"end"}},
            {"id":"end","type":"terminal"}]});
    })
}

/// Whether anything on screen is named `label`.
fn labelled(cx: &mut VisualTestContext, label: &str) -> bool {
    cx.simulate_accessibility_activation();
    cx.update(|window, _| window.refresh());
    settle(cx);
    let tree: Value = cx
        .update(|window, _| window.debug_a11y_tree_json())
        .and_then(|json| serde_json::from_str(&json).ok())
        .expect("an accessibility tree");
    let mut nodes = tree["nodes"].as_object().unwrap().values();
    nodes.any(|node| node["aria"]["label"] == label)
}

fn reworked(seq: u64) -> Value {
    json!({"id":"a","seq":seq,"decision":"rework"})
}

#[gpui_kit::test]
fn a_reviewed_text_is_fixed_in_one_press_or_with_a_note(cx: &mut TestAppContext) {
    let service = serve(reviewed());
    let (view, cx) = open(cx);
    assert_eq!(name(cx, "rework").as_deref(), Some("Fix these points"));
    assert_eq!(name(cx, "session-changes").as_deref(), Some("Add a note"));
    assert!(labelled(cx, "What should change?"), "no suggestion");
    hidden(cx, &["workflow-note"]);
    decide(cx, "rework");
    assert_eq!(sent(&service), one("approvals.respond", reworked(3)));
    // The note box sends what is written in it, and nothing while empty.
    decide(cx, "session-changes");
    shown(cx, &["workflow-note", "rework-disabled", "session-back"]);
    hidden(cx, &["rework", "session-changes"]);
    assert!(sent(&service).is_empty());
    write(&view, cx, "planning", "Name the file");
    decide(cx, "session-back");
    // A draft left in the box does not ride along with one press.
    decide(cx, "rework");
    assert_eq!(sent(&service), one("approvals.respond", reworked(3)));
    decide(cx, "session-changes");
    decide(cx, "rework");
    let mut noted = reworked(3);
    noted["note"] = json!("Name the file");
    assert_eq!(sent(&service), one("approvals.respond", noted));
    hidden(cx, &["workflow-note"]);
}

#[gpui_kit::test]
fn a_text_no_reviewer_sent_back_still_requests_changes(cx: &mut TestAppContext) {
    let mut run = reviewed();
    run["run"]["template"]["nodes"][1]["next"] = json!({"success":"needs_attention"});
    serve(run);
    let (_, cx) = open(cx);
    assert_eq!(name(cx, "rework").as_deref(), Some("Request changes"));
    assert_eq!(name(cx, "session-changes").as_deref(), Some("Add a note"));
}

#[gpui_kit::test]
fn a_text_run_says_it_goes_on_and_does_after_a_note_or_without(cx: &mut TestAppContext) {
    let service = serve(reviewed());
    let (view, cx) = open(cx);
    decide(cx, "session-changes");
    assert_eq!(
        name(cx, "session-consequence-text").as_deref(),
        Some("Sending your note continues the run until it needs you.")
    );
    decide(cx, "session-back");
    for (seq, note) in [(3, None), (5, Some("Name the file"))] {
        service.borrow_mut().run = edit(reviewed(), |run| run["seq"] = json!(seq));
        settle(cx);
        if let Some(note) = note {
            decide(cx, "session-changes");
            write(&view, cx, "planning", note);
        }
        // The service answers with the run at work, as it does after `rework`.
        service.borrow_mut().run = edit(reviewed(), |run| {
            run["seq"] = json!(seq + 1);
            run["run"]["status"] = json!("running");
            run["run"]["node"] = json!("implement");
        });
        // The buttons on screen are still the gate's: no read came between.
        let at = cx.debug_bounds("rework").unwrap().center();
        cx.simulate_click(at, Modifiers::none());
        settle(cx);
        let sent: Vec<_> = sent(&service).into_iter().map(|(m, _)| m).collect();
        assert_eq!(sent, ["approvals.respond", "runs.continue"], "{note:?}");
    }
}

#[gpui_kit::test]
fn a_step_out_of_tries_is_not_asked_for_changes(cx: &mut TestAppContext) {
    // Its note would go back to a step that cannot run again.
    let spent = |mut run: Value| {
        run["attempts"]["implement"] = json!(3);
        run["attempts"]["draft"] = json!(3);
        run
    };
    let service = serve(spent(reviewed()));
    let (_, cx) = open(cx);
    hidden(cx, &["rework", "session-changes"]);
    shown(cx, &["session-consequence"]);
    service.borrow_mut().run = edit(spent(gate()), |run| run["seq"] = json!(4));
    settle(cx);
    hidden(cx, &["rework", "session-changes"]);
    shown(cx, &["approved", "rejected", "session-consequence"]);
    // With tries left both are back.
    service.borrow_mut().run = edit(gate(), |run| run["seq"] = json!(5));
    settle(cx);
    shown(cx, &["session-changes"]);
    assert!(sent(&service).is_empty());
}
