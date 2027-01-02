//! "Ask on the side": a question is answered in the dock and reaches no run.
//! The engine is the fake one, so no model is ever called.
use super::*;
use crate::features::side_question::{Error as AskError, fake as engine};
use gpui_kit::{AppContext as _, Focusable as _, KeyUpEvent, Keystroke, WindowOptions};

/// A session on `run`, on a computer that can ask.
fn aside(
    cx: &mut TestAppContext,
    run: Value,
) -> (
    Rc<RefCell<Service>>,
    Entity<WorkflowsView>,
    &mut VisualTestContext,
) {
    engine::reset(true);
    let service = serve(run);
    let (view, cx) = open(cx);
    (service, view, cx)
}

fn draft(view: &Entity<WorkflowsView>, cx: &mut VisualTestContext) -> String {
    view.read_with(cx, |v, cx| v.aside_draft(cx))
}

/// Empties the focused box: select all, then delete.
const CLEAR: &str = if cfg!(target_os = "macos") {
    "cmd-a backspace"
} else {
    "ctrl-a backspace"
};

/// Each key down and up: a button is pressed when its key is let go.
fn keys(cx: &mut VisualTestContext, keys: &'static str) {
    for key in keys.split(' ') {
        cx.simulate_keystrokes(key);
        cx.simulate_event(KeyUpEvent {
            keystroke: Keystroke::parse(key).unwrap(),
        });
        settle(cx);
    }
}

/// The same session in a real window root, which gives Tab its meaning.
fn rooted(
    cx: &mut TestAppContext,
    run: Value,
) -> (
    Rc<RefCell<Service>>,
    Entity<WorkflowsView>,
    VisualTestContext,
) {
    engine::reset(true);
    let service = serve(run);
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
    cx.simulate_resize(size(px(1200.), px(1800.)));
    settle(&mut cx);
    cx.update(|window, cx| view.focus_handle(cx).focus(window, cx));
    settle(&mut cx);
    (service, view, cx)
}

/// Write a question in the side field, from the keyboard.
fn type_question(cx: &mut VisualTestContext, question: &str) {
    click(cx, "side-field");
    cx.simulate_input(question);
    settle(cx);
}

/// Ask for a quick answer and take what the engine was asked.
fn asked(cx: &mut VisualTestContext, question: &str) -> engine::Asked {
    type_question(cx, question);
    click(cx, "side-ask");
    let mut asked = engine::take();
    assert_eq!(asked.len(), 1, "{question}");
    asked.remove(0)
}

fn answer(cx: &mut VisualTestContext, asked: &engine::Asked, said: Result<&str, AskError>) {
    asked.reply.try_send(said.map(str::to_owned)).unwrap();
    settle(cx);
}

fn note(view: &Entity<WorkflowsView>, cx: &mut VisualTestContext) -> String {
    view.read_with(cx, |v, cx| {
        v.planning.fields[0].0.read(cx).value().to_string()
    })
}

#[gpui_kit::test]
fn a_question_is_answered_in_a_card_above_the_decision_and_sends_nothing(cx: &mut TestAppContext) {
    let (service, view, cx) = aside(cx, gate());
    shown(cx, &["side-field", "side-ask"]);
    hidden(cx, &["side-card", "side-stop", "side-unavailable"]);
    // What the two buttons do is said before anything is typed, and typing
    // moves neither.
    shown(cx, &["next-note"]);
    let before = cx.debug_bounds("side-ask").unwrap().top();
    type_question(cx, "Why this");
    assert!(cx.debug_bounds("side-ask").unwrap().top() >= before);
    keys(cx, CLEAR);
    let question = asked(cx, "Why this step?");
    assert_eq!(question.question, "Why this step?");
    shown(cx, &["side-stop"]);
    // The field keeps the question until it is answered.
    assert_eq!(draft(&view, cx), "Why this step?");
    // An answer that says so approves nothing.
    answer(cx, &question, Ok("approve"));
    shown(
        cx,
        &["side-card", "side-question", "side-answer", "approved"],
    );
    hidden(cx, &["side-stop", "side-step", "side-error"]);
    assert_eq!(draft(&view, cx), "");
    let dock = cx.debug_bounds("session-dock").unwrap();
    let card = cx.debug_bounds("side-card").unwrap();
    assert!(dock.contains(&card.center()));
    assert!(card.bottom() <= cx.debug_bounds("session-ask").unwrap().top());
    assert!(
        cx.debug_bounds("side-field").unwrap().top()
            >= cx.debug_bounds("approved").unwrap().bottom()
    );
    // Markdown goes through the session's reader.
    let question = asked(cx, "List it");
    answer(cx, &question, Ok("# Because\n\n- one"));
    shown(cx, &["side-doc-2"]);
    decide(cx, "side-close");
    hidden(cx, &["side-card"]);
    assert!(sent(&service).is_empty());
}

#[gpui_kit::test]
fn errors_stop_and_polls_send_nothing(cx: &mut TestAppContext) {
    let (service, view, cx) = aside(cx, gate());
    for error in [
        AskError::Failed("no model".into()),
        AskError::TimedOut,
        AskError::EmptyAnswer,
    ] {
        engine::take();
        click(cx, "side-field");
        keys(cx, CLEAR);
        let question = asked(cx, "Why?");
        answer(cx, &question, Err(error));
        shown(cx, &["side-error", "side-card"]);
        hidden(cx, &["side-use", "side-copy", "side-stop"]);
        // Kept, to ask again.
        assert_eq!(draft(&view, cx), "Why?");
    }
    // The button asks too; Stop stops it and drops a late answer.
    decide(cx, "side-close");
    decide(cx, "side-ask");
    let question = engine::take().remove(0);
    assert!(!question.cancel.load(std::sync::atomic::Ordering::Relaxed));
    decide(cx, "side-stop");
    assert!(question.cancel.load(std::sync::atomic::Ordering::Relaxed));
    _ = question.reply.try_send(Ok("late".into()));
    settle(cx);
    hidden(cx, &["side-stop", "side-card"]);
    assert_eq!(draft(&view, cx), "Why?");
    assert!(sent(&service).is_empty());
    // None of it stood in the way of the decision.
    decide(cx, "approved");
    assert_eq!(
        sent(&service),
        one(
            "approvals.respond",
            json!({"id":"a","seq":3,"decision":"approved"})
        )
    );
}

#[gpui_kit::test]
fn enter_in_the_question_never_decides(cx: &mut TestAppContext) {
    let (service, view, cx) = aside(cx, gate());
    click(cx, "side-field");
    keys(cx, "enter");
    keys(cx, "cmd-enter");
    assert!(engine::take().is_empty(), "an empty question asked");
    cx.simulate_input("approved");
    settle(cx);
    // It goes to the run's chat, which no one opens here.
    keys(cx, "enter");
    keys(cx, "enter");
    keys(cx, "cmd-enter");
    assert!(engine::take().is_empty(), "a quick answer is its button's");
    assert_eq!(draft(&view, cx), "approved");
    assert!(sent(&service).is_empty());
}

#[gpui_kit::test]
fn use_in_my_note_opens_the_note_and_only_fills_its_draft(cx: &mut TestAppContext) {
    let (service, view, cx) = aside(cx, gate());
    let question = asked(cx, "What is missing?");
    answer(cx, &question, Ok("Name the file."));
    hidden(cx, &["workflow-note"]);
    decide(cx, "side-use");
    shown(cx, &["workflow-note", "session-back"]);
    assert_eq!(note(&view, cx), "Name the file.");
    assert!(sent(&service).is_empty());
    // What the person wrote stays.
    write(&view, cx, "planning", "Mine");
    decide(cx, "side-use");
    assert_eq!(note(&view, cx), "Mine\n\nName the file.");
    assert!(sent(&service).is_empty());
    // Offline there is no note to write in.
    service.borrow_mut().offline = true;
    settle(cx);
    hidden(cx, &["side-use"]);
    shown(cx, &["side-card", "side-copy", "side-field"]);
}

#[gpui_kit::test]
fn use_in_my_note_is_only_offered_where_a_note_exists(cx: &mut TestAppContext) {
    // A step with nothing to send back.
    let (_, _, cx) = aside(cx, planning("agent", json!({"questions":["Why?"]})));
    let question = asked(cx, "Why?");
    answer(cx, &question, Ok("Because."));
    shown(cx, &["side-copy"]);
    hidden(cx, &["side-use"]);
}

#[gpui_kit::test]
fn an_implementation_note_is_filled_once_its_offer_was_reviewed(cx: &mut TestAppContext) {
    let (service, view, cx) = aside(cx, implementation());
    let question = asked(cx, "Is it small enough?");
    answer(cx, &question, Ok("Use one pass."));
    hidden(cx, &["side-use", "impl-comment"]);
    decide(cx, "impl-review-offer");
    decide(cx, "side-use");
    shown(cx, &["impl-comment", "impl-send-back"]);
    let written = view.read_with(cx, |v, cx| {
        v.implementation.comment.as_ref().unwrap().read(cx).value()
    });
    assert_eq!(written.as_ref(), "Use one pass.");
    assert!(sent(&service).is_empty());
    // What was read is what the offer says, never the changed files.
    let question = asked(cx, "Which commit?");
    assert!(
        question.context.contains(&COMMIT[..12]),
        "{}",
        question.context
    );
    assert!(question.context.contains("check-1"));
    assert!(!question.context.contains("+good"), "{}", question.context);
}

#[gpui_kit::test]
fn a_benchmark_list_is_asked_about_and_its_note_filled(cx: &mut TestAppContext) {
    let (service, view, cx) = aside(cx, optimization("picking", "pick", json!({"list":"l"})));
    click(cx, "opt-proposal-p1");
    let question = asked(cx, "Which one?");
    assert!(question.context.contains("Cache"), "{}", question.context);
    answer(cx, &question, Ok("Look at the parser."));
    decide(cx, "side-use");
    shown(cx, &["opt-comment", "opt-send-back"]);
    let written = view.read_with(cx, |v, cx| {
        v.optimization.comment.as_ref().unwrap().read(cx).value()
    });
    assert_eq!(written.as_ref(), "Look at the parser.");
    assert!(sent(&service).is_empty());
}

#[gpui_kit::test]
fn what_is_typed_survives_polls_and_a_new_step_and_a_late_answer_names_its_step(
    cx: &mut TestAppContext,
) {
    let (service, view, cx) = aside(cx, gate());
    type_question(cx, "Half a quest");
    for _ in 0..3 {
        settle(cx);
    }
    let shipping = edit(gate(), |run| {
        run["seq"] = json!(4);
        run["run"]["node"] = json!("ship");
        run["run"]["status"] = json!("running");
    });
    service.borrow_mut().run = shipping;
    settle(cx);
    assert_eq!(draft(&view, cx), "Half a quest");
    // Still typing where the person was.
    cx.simulate_input("ion");
    settle(cx);
    assert_eq!(draft(&view, cx), "Half a question");
    decide(cx, "side-ask");
    click(cx, "side-field");
    keys(cx, "end");
    let question = engine::take().remove(0);
    service.borrow_mut().run = edit(gate(), |run| run["seq"] = json!(5));
    settle(cx);
    // Typed while waiting: the answer does not clear it.
    cx.simulate_input(" and more");
    settle(cx);
    answer(cx, &question, Ok("It ships."));
    shown(cx, &["side-card", "side-step"]);
    assert_eq!(draft(&view, cx), "Half a question and more");
    assert!(sent(&service).is_empty());
}

#[gpui_kit::test]
fn the_context_is_what_is_shown_without_outside_paths_or_credentials(cx: &mut TestAppContext) {
    let run = edit(gate(), |run| {
        run["artifacts"]["plan"] = json!(
            "Change /code/sirius/src/a.rs, not /Users/ann/private/notes.\nAPI_TOKEN=abc123def"
        );
    });
    let (_, _, cx) = aside(cx, run);
    let context = asked(cx, "Why?").context;
    for expected in [
        "Text draft",
        "Check",
        "approve this",
        "Goal a",
        "Why?",
        "Because",
        "Keep it small",
        "Change ./src/a.rs",
        "Draft",
    ] {
        assert!(context.contains(expected), "{expected}: {context}");
    }
    for excluded in ["/code/sirius", "/Users/ann", "abc123def", COMMIT] {
        assert!(!context.contains(excluded), "{excluded}: {context}");
    }
    // The current output comes before the goal and the answers.
    assert!(
        context.find("src/a.rs") < context.find("Goal a"),
        "{context}"
    );
}

#[gpui_kit::test]
fn a_planning_context_lists_its_topics_and_questions(cx: &mut TestAppContext) {
    let items = json!({"structured":{"list":{"items":[{"name":"API","complexity":"complex"}]}}});
    let (_, _, cx) = aside(cx, planning("items", items));
    let context = asked(cx, "Which topics?").context;
    assert!(context.contains("API"), "{context}");
}

#[gpui_kit::test]
fn it_is_there_while_offline_paused_and_ended(cx: &mut TestAppContext) {
    let (service, _, cx) = aside(cx, gate());
    for (seq, status) in [(4, "completed"), (5, "running"), (6, "paused")] {
        service.borrow_mut().run = edit(gate(), |run| {
            run["seq"] = json!(seq);
            run["run"]["status"] = json!(status);
        });
        settle(cx);
        // A finished run has its chat instead of side questions.
        match status {
            "completed" => hidden(cx, &["side-field", "side-ask"]),
            _ => shown(cx, &["side-field", "side-ask"]),
        }
    }
    service.borrow_mut().offline = true;
    settle(cx);
    let question = asked(cx, "What now?");
    assert!(
        question.context.contains("last state"),
        "{}",
        question.context
    );
    answer(cx, &question, Ok("Wait."));
    shown(cx, &["side-card"]);
    assert!(sent(&service).is_empty());
}

#[gpui_kit::test]
fn without_a_bundled_cli_only_the_chat_is_asked(cx: &mut TestAppContext) {
    engine::reset(false);
    let service = serve(gate());
    let (_, cx) = open(cx);
    shown(cx, &["side-field", "next-open", "approved"]);
    hidden(cx, &["side-unavailable", "side-ask", "side-card"]);
    assert!(engine::take().is_empty());
    assert!(sent(&service).is_empty());
}

#[gpui_kit::test]
fn the_keyboard_asks_closes_and_reaches_earlier_answers(cx: &mut TestAppContext) {
    let (service, view, mut cx) = rooted(cx, gate());
    let cx = &mut cx;
    let focused = |view: &Entity<WorkflowsView>, cx: &mut VisualTestContext| {
        cx.update(|window, cx| view.read(cx).aside_focused(window, cx))
    };
    // Tab reaches the field.
    let mut tabs = 0;
    while !focused(&view, cx) {
        keys(cx, "tab");
        tabs += 1;
        assert!(tabs < 30, "Tab never reaches the field");
    }
    cx.simulate_input("First");
    settle(cx);
    // Then the chat's button and the quick answer's, which the keyboard
    // presses.
    keys(cx, "tab tab");
    assert!(!focused(&view, cx));
    keys(cx, "enter");
    let question = engine::take().remove(0);
    answer(cx, &question, Ok("One."));
    let question = asked(cx, "Second");
    answer(cx, &question, Ok("Two."));
    shown(cx, &["side-card"]);
    // Escape from the field closes the answer, and the field keeps the focus.
    keys(cx, "escape");
    hidden(cx, &["side-card"]);
    assert!(focused(&view, cx));
    // Closed, they are still reachable.
    decide(cx, "side-earlier");
    shown(cx, &["side-card", "side-previous", "side-next"]);
    decide(cx, "side-previous");
    shown(cx, &["side-exchange-1"]);
    decide(cx, "side-next");
    shown(cx, &["side-exchange-2"]);
    // From the card too.
    keys(cx, "escape");
    hidden(cx, &["side-card"]);
    assert!(focused(&view, cx));
    // Only a few are kept.
    for _ in 3..=7 {
        let question = asked(cx, "More");
        answer(cx, &question, Ok("More."));
    }
    for _ in 0..4 {
        decide(cx, "side-previous");
    }
    shown(cx, &["side-exchange-3"]);
    decide(cx, "side-previous");
    shown(cx, &["side-exchange-3"]);
    assert!(sent(&service).is_empty());
}

#[gpui_kit::test]
fn a_long_answer_keeps_the_decision_and_the_line_in_a_short_pane(cx: &mut TestAppContext) {
    let (_, _, cx) = aside(cx, gate());
    let question = asked(cx, &"Why is that? ".repeat(20));
    answer(cx, &question, Ok(&"One more line.\n\n".repeat(80)));
    for (rem, width, height) in [
        (12.8, 500., 600.),
        (16., 1200., 650.),
        (16., 400., 700.),
        (24., 700., 900.),
    ] {
        cx.update(|window, _| window.set_rem_size(px(rem)));
        cx.simulate_resize(size(px(width), px(height)));
        settle(cx);
        for id in [
            "side-answer",
            "side-copy",
            "approved",
            "side-field",
            "next-open",
        ] {
            let at = cx
                .debug_bounds(id)
                .unwrap_or_else(|| panic!("missing {id}"));
            assert!(
                at.top() >= px(0.) && at.bottom() <= px(height) && at.right() <= px(width),
                "{rem} {width}x{height} {id}: {at:?}"
            );
        }
    }
}
