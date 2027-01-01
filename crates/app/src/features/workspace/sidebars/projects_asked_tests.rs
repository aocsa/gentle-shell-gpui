//! What a person meets of a question after comparing with the original
//! (odd/tasks/projects.md, L63): the question's card where it was asked, a
//! long question whose answers stay in reach, the new dot of a thread whose
//! tab is behind another, and names for screen readers.

use super::machines::launcher_tests::redraw_until;
use super::projects::tests::{Scratch, click, drawn, panel_with, sel, thread, view};
use crate::features::projects;
use gpui_kit::{Bounds, Entity, Pixels, TestAppContext, VisualTestContext};
use pi_rpc::remote::Connection;
use pi_rpc::remote::relay::projects::{QuestionView, RunView, ThreadView, project_answer};
use serde_json::{Value, json};

use super::super::Workspace;

/// Gentle AI's review consent, as Gentle Shell asks it in a thread (a dialog
/// with a `method`): long, with long choices.
const CONSENT: &str = "Gentle AI can review this change before you call it done.

Reason: Review can help identify potential security issues.
Value: Reviewing takes a little longer and makes the result safer.
Risk: high; 5 changed file(s), 770 changed line(s).
Target:
sha256:7d383dd0acbe53911b959dab39f6583f0afc22c8b9453115e5d0c6abd0edd8c1
Projection: workspace
Risk evidence:
- an executable permission change in cpp/build.sh
- code that starts other processes in cpp/build.sh
- shell scripting in cpp/build.sh

Ownership: The first two actions are provider-owned and apply only to this candidate. The third action is owned by the Pi host. It runs the current provider grant for this frozen candidate and lets the host use one fresh validated provider grant for each later candidate while this exact Pi session and canonical Git repository identity, including sibling worktrees, remain active. THE END.";

const CONSENT_CHOICES: [&str; 3] = [
    "1. Review this change\nEffect: Reviews only this change; later medium- or high-risk changes ask again, and delivery needs separate approval.",
    "2. Skip this time\nEffect: Skips only this change; no review record is created, and future reviews stay enabled.",
    "3. Always allow (this session and repository)\nEffect: Reviews this change and allows later reviews in this session and repository; revoke anytime.",
];

fn question(dialog: &str, text: &str) -> QuestionView {
    QuestionView {
        dialog: dialog.into(),
        text: text.into(),
        options: vec!["Yes".into(), "No".into()],
        ..Default::default()
    }
}

/// The conversation of session `session`, in a tab, hears `events`.
fn hear(
    workspace: &Entity<Workspace>,
    session: &str,
    events: Vec<Value>,
    cx: &mut VisualTestContext,
) {
    cx.update(|window, cx| {
        let agent = workspace
            .read(cx)
            .panes
            .values()
            .find_map(|pane| {
                let agent = pane.session.as_ref()?;
                (agent.read(cx).served() == Some(session)).then(|| agent.clone())
            })
            .expect("the session's tab");
        agent.update(cx, |agent, cx| {
            agent.handle_batch(
                events
                    .into_iter()
                    .map(pi_rpc::Incoming::Event)
                    .collect::<Vec<_>>(),
                window,
                cx,
            )
        });
    });
    redraw_until(cx, |_| true);
}

/// An assistant message that says `text`.
fn says(text: &str) -> Vec<Value> {
    let message = json!({"role": "assistant", "content": [{"type": "text", "text": text}],
        "timestamp": 1, "stopReason": "stop"});
    vec![
        json!({"type": "message_start", "message": message}),
        json!({"type": "message_end", "message": message}),
    ]
}

/// A call of `project_ask` asking `text`, answered by the engine with the
/// question's id `request`.
fn asks(request: &str, text: &str) -> Vec<Value> {
    let arguments = json!({"question": text, "choices": ["Yes", "No"]});
    let message = json!({"role": "assistant", "content": [{"type": "toolCall", "id": "k1",
        "name": "project_ask", "arguments": arguments}], "timestamp": 1, "stopReason": "toolUse"});
    let open = json!({"request": request, "status": "open"}).to_string();
    vec![
        json!({"type": "message_start", "message": message}),
        json!({"type": "message_end", "message": message}),
        json!({"type": "tool_execution_start", "toolCallId": "k1", "toolName": "project_ask",
            "args": arguments}),
        json!({"type": "tool_execution_end", "toolCallId": "k1", "toolName": "project_ask",
            "isError": false, "result": {"content": [{"type": "text", "text": open}]}}),
    ]
}

/// The engine's delivery of kind `kind` from `from`.
fn delivered(kind: &str, from: &str, session: &str, text: &str) -> Value {
    json!({"type": "message_end", "message": {
        "role": "custom", "customType": "gentle-projects", "content": text, "display": true,
        "details": {"kind": kind, "from": from, "session": session}}})
}

/// The person's answer to `request`: their words, or declined.
fn answer(request: &str, words: Option<&str>, session: &str) -> Value {
    let text = match words {
        Some(words) => format!(
            "Your question is settled: {}",
            json!({"request": request, "status": "resolved", "answer": {"text": words}})
        ),
        None => format!(
            "Your question is settled: {}",
            json!({"request": request, "status": "declined"})
        ),
    };
    delivered("answer", "person", session, &text)
}

/// The server's project `p1` now has `threads` and the orchestrator's own
/// `questions`, at `revision`.
fn now_is(
    cx: &mut VisualTestContext,
    relay: &Connection,
    revision: u64,
    threads: Vec<ThreadView>,
    questions: Vec<QuestionView>,
) {
    relay
        .send(&json!({"type": "projects_changed", "project": "p1", "revision": revision}))
        .unwrap();
    let get = super::projects::tests::next_of(cx, relay, "project_get");
    let mut now = view("p1", "o1", threads);
    now.questions = questions;
    now.revision = revision;
    relay
        .send(&project_answer(get["id"].as_str().unwrap(), &now))
        .unwrap();
    redraw_until(cx, |cx| {
        cx.update(|_, cx| {
            projects::get(cx)
                .and_then(|p| p.view("p1"))
                .is_some_and(|v| v.revision == revision)
        })
    });
}

/// Where in the conversation a card of `prefix` is, when one is drawn.
fn card_at(cx: &mut VisualTestContext, prefix: &str) -> Option<usize> {
    (0..16).find(|ix| drawn(cx, &format!("{prefix}-{ix}")))
}

/// The accessibility node whose element id is exactly `id`.
fn node(id: &str, cx: &mut VisualTestContext) -> Value {
    let named = format!("\"{id}\"");
    super::super::command_center::tests::nodes(id, cx)
        .into_iter()
        .find(|node| {
            node["element_id"]
                .as_str()
                .is_some_and(|e| e.contains(&named))
        })
        .unwrap_or_else(|| panic!("no node {id}"))
}

fn label(id: &str, cx: &mut VisualTestContext) -> String {
    node(id, cx)["aria"]["label"]
        .as_str()
        .unwrap_or_default()
        .to_string()
}

fn bounds(cx: &mut VisualTestContext, selector: &str) -> Bounds<Pixels> {
    cx.debug_bounds(sel(selector.into()))
        .unwrap_or_else(|| panic!("{selector} is drawn"))
}

/// 1 (B1, G15): the orchestrator's question stays in its conversation as a
/// card: while open it says it waits, with no second set of controls (the
/// card above the composer answers it); once answered it says what, and the
/// answer isn't drawn a second time under it.
#[gpui_kit::test]
fn a_question_stays_as_a_card_where_it_was_asked(cx: &mut TestAppContext) {
    let scratch = Scratch::new("asked-card");
    let (workspace, mut cx, relay) = panel_with(cx, &scratch, vec![], vec![]);
    now_is(
        &mut cx,
        &relay,
        2,
        vec![],
        vec![question("q-1", "Ship it on Friday?")],
    );
    let mut events = asks("q-1", "Ship it on Friday?");
    events.extend(says("Asked the person."));
    hear(&workspace, "o1", events, &mut cx);
    redraw_until(&mut cx, |cx| card_at(cx, "project-asked").is_some());
    let at = card_at(&mut cx, "project-asked").unwrap();
    let card = format!("project-asked-{at}");
    let said = label(&card, &mut cx);
    for part in ["Question", "Waiting on you", "Ship it on Friday?"] {
        assert!(said.contains(part), "{part} in {said}");
    }
    assert_eq!(node(&card, &mut cx)["aria"]["role"], "Group");
    // Its controls are the composer card's alone.
    assert!(drawn(&mut cx, "project-ask-q-1-answer-0"));
    let radios: Vec<Value> = super::super::command_center::tests::nodes(&card, &mut cx)
        .into_iter()
        .filter(|node| node["aria"]["role"] == "RadioButton")
        .collect();
    assert!(radios.is_empty(), "no second set of choices: {radios:?}");
    // Answered: the card says what, and the answer has no card of its own.
    now_is(&mut cx, &relay, 3, vec![], vec![]);
    let mut events = vec![answer("q-1", Some("Yes"), "o1")];
    events.extend(says("Going on with Yes."));
    hear(&workspace, "o1", events, &mut cx);
    redraw_until(&mut cx, |cx| drawn(cx, &format!("{card}-said")));
    let said = label(&card, &mut cx);
    for part in ["Answered", "You answered: Yes", "Ship it on Friday?"] {
        assert!(said.contains(part), "{part} in {said}");
    }
    assert!(!said.contains("Waiting on you"), "{said}");
    assert_eq!(card_at(&mut cx, "project-answer"), None, "said once");
    assert!(
        !drawn(&mut cx, "project-ask-q-1-answer-0"),
        "nothing to answer"
    );
}

/// 1: a question asked with other steps in one message keeps its card
/// under the run's folded line; the run counts only the other steps.
#[gpui_kit::test]
fn a_question_among_steps_keeps_its_card(cx: &mut TestAppContext) {
    let scratch = Scratch::new("asked-run");
    let mut alpha = thread("t1", RunView::Idle, projects::now_ms() - 1000);
    alpha.name = "Alpha".into();
    alpha.questions = vec![question("q-3", "Ship it?")];
    let (workspace, mut cx, _relay) = panel_with(cx, &scratch, vec![alpha], vec![]);
    click(&mut cx, "project-thread-t1-open");
    redraw_until(&mut cx, |cx| drawn(cx, "project-ask-q-3-answer-0"));
    let asked = json!({"question": "Ship it?", "choices": ["Yes", "No"]});
    let message = json!({"role": "assistant", "content": [
        {"type": "toolCall", "id": "b1", "name": "bash", "arguments": {"command": "ls"}},
        {"type": "toolCall", "id": "k1", "name": "project_ask", "arguments": asked}],
        "timestamp": 1, "stopReason": "toolUse"});
    let open = json!({"request": "q-3", "status": "open"}).to_string();
    let mut events = vec![
        json!({"type": "message_start", "message": message}),
        json!({"type": "message_end", "message": message}),
    ];
    for (call, tool, args, said) in [
        ("b1", "bash", json!({"command": "ls"}), "src".to_string()),
        ("k1", "project_ask", asked.clone(), open),
    ] {
        events.push(json!({"type": "tool_execution_start", "toolCallId": call,
            "toolName": tool, "args": args}));
        events.push(
            json!({"type": "tool_execution_end", "toolCallId": call, "toolName": tool,
            "isError": false, "result": {"content": [{"type": "text", "text": said}]}}),
        );
    }
    events.extend(says("Asked the person."));
    hear(&workspace, "t1", events, &mut cx);
    redraw_until(&mut cx, |cx| card_at(cx, "project-asked").is_some());
    let card = format!(
        "project-asked-{}",
        card_at(&mut cx, "project-asked").unwrap()
    );
    assert!(label(&card, &mut cx).contains("Waiting on you"));
}

/// 1: a thread's question declined says so in its card; an answer whose
/// question isn't in the conversation (an older one) keeps its own card.
#[gpui_kit::test]
fn a_thread_s_declined_question_says_so(cx: &mut TestAppContext) {
    let scratch = Scratch::new("asked-declined");
    let mut alpha = thread("t1", RunView::Idle, projects::now_ms() - 1000);
    alpha.name = "Alpha".into();
    alpha.questions = vec![question("q-2", "Ship it?")];
    let (workspace, mut cx, relay) = panel_with(cx, &scratch, vec![alpha.clone()], vec![]);
    click(&mut cx, "project-thread-t1-open");
    redraw_until(&mut cx, |cx| drawn(cx, "project-ask-q-2-answer-0"));
    let mut events = vec![delivered("task", "main", "o1", "alpha: do the Alpha part.")];
    events.extend(asks("q-2", "Ship it?"));
    hear(&workspace, "t1", events, &mut cx);
    redraw_until(&mut cx, |cx| card_at(cx, "project-asked").is_some());
    let card = format!(
        "project-asked-{}",
        card_at(&mut cx, "project-asked").unwrap()
    );
    assert!(label(&card, &mut cx).contains("Waiting on you"));
    alpha.questions.clear();
    now_is(&mut cx, &relay, 2, vec![alpha], vec![]);
    hear(&workspace, "t1", vec![answer("q-2", None, "t1")], &mut cx);
    redraw_until(&mut cx, |cx| drawn(cx, &format!("{card}-said")));
    let said = label(&card, &mut cx);
    assert!(
        said.contains("Declined") && said.contains("You declined to answer."),
        "{said}"
    );
    assert_eq!(card_at(&mut cx, "project-answer"), None, "said once");
    // An answer to a question this conversation doesn't have.
    hear(
        &workspace,
        "t1",
        vec![answer("q-0", Some("Blue"), "t1")],
        &mut cx,
    );
    redraw_until(&mut cx, |cx| card_at(cx, "project-answer").is_some());
}

/// 4: the quoted blocks and the person's answer have a role and a name.
#[gpui_kit::test]
fn the_blocks_of_a_conversation_have_names(cx: &mut TestAppContext) {
    let scratch = Scratch::new("asked-names");
    let mut alpha = thread("t1", RunView::Idle, projects::now_ms() - 1000);
    alpha.name = "Alpha".into();
    let (workspace, mut cx, _relay) = panel_with(cx, &scratch, vec![alpha], vec![]);
    click(&mut cx, "project-thread-t1-open");
    redraw_until(&mut cx, |_| true);
    hear(
        &workspace,
        "t1",
        vec![
            delivered("task", "main", "o1", "alpha: do the Alpha part."),
            delivered(
                "pull",
                "Projects",
                "t1",
                "Pull request #7 failed its checks.",
            ),
            answer("q-0", Some("Blue"), "t1"),
        ],
        &mut cx,
    );
    redraw_until(&mut cx, |cx| card_at(cx, "project-answer").is_some());
    let mut quoted = Vec::new();
    for ix in 0..8 {
        let id = format!("project-delivery-{ix}");
        if drawn(&mut cx, &id) {
            assert_eq!(node(&id, &mut cx)["aria"]["role"], "Group", "{id}");
            quoted.push(label(&id, &mut cx));
        }
    }
    assert!(
        quoted.contains(&"From the orchestrator: alpha: do the Alpha part.".to_string()),
        "{quoted:?}"
    );
    assert!(
        quoted
            .contains(&"News of its pull request: Pull request #7 failed its checks.".to_string()),
        "{quoted:?}"
    );
    let answer = format!(
        "project-answer-{}",
        card_at(&mut cx, "project-answer").unwrap()
    );
    assert_eq!(node(&answer, &mut cx)["aria"]["role"], "Group");
    assert_eq!(label(&answer, &mut cx), "Your answer: Blue");
}

/// 2 (R6): a provider's long consent, shown whole, keeps every choice, the
/// field for own words, Decline and Submit inside a window 820 high, in the
/// panel and in the card above the thread's composer: the text scrolls in
/// its own bounds, and none of its choices is left out.
#[gpui_kit::test]
fn a_long_question_keeps_its_answers_in_reach(cx: &mut TestAppContext) {
    let scratch = Scratch::new("asked-long");
    let mut alpha = thread("t1", RunView::Idle, projects::now_ms() - 1000);
    alpha.name = "Alpha".into();
    alpha.questions = vec![QuestionView {
        dialog: "c1".into(),
        text: CONSENT.into(),
        method: Some("select".into()),
        options: CONSENT_CHOICES.map(String::from).to_vec(),
        ..Default::default()
    }];
    let (_workspace, mut cx, _relay) = panel_with(cx, &scratch, vec![alpha], vec![]);
    cx.simulate_resize(gpui_kit::size(gpui_kit::px(1280.), gpui_kit::px(820.)));
    let window = gpui_kit::px(820.);
    let in_reach = |cx: &mut VisualTestContext, prefix: &str| {
        let mut parts: Vec<String> = (0..CONSENT_CHOICES.len())
            .map(|n| format!("{prefix}-answer-{n}"))
            .collect();
        parts.extend(["decline", "submit"].map(|part| format!("{prefix}-{part}")));
        for part in parts {
            let at = bounds(cx, &part);
            assert!(
                at.top() >= gpui_kit::px(0.) && at.bottom() <= window,
                "{part} at {at:?} in a window 820 high"
            );
        }
    };
    // The panel.
    redraw_until(&mut cx, |cx| drawn(cx, "project-thread-t1-more"));
    click(&mut cx, "project-thread-t1-more");
    redraw_until(&mut cx, |cx| drawn(cx, "project-thread-t1-text"));
    in_reach(&mut cx, "project-thread-t1");
    // The card above the thread's composer.
    click(&mut cx, "project-thread-t1-open");
    redraw_until(&mut cx, |cx| drawn(cx, "project-ask-c1-more"));
    click(&mut cx, "project-ask-c1-more");
    redraw_until(&mut cx, |cx| drawn(cx, "project-ask-c1-text"));
    in_reach(&mut cx, "project-ask-c1");
    let text = bounds(&mut cx, "project-ask-c1-text");
    assert!(
        text.top() >= gpui_kit::px(0.),
        "the text's top in sight: {text:?}"
    );
    // Every choice in its own words, in its order.
    for (n, choice) in CONSENT_CHOICES.iter().enumerate() {
        assert_eq!(
            label(&format!("project-ask-c1-answer-{n}"), &mut cx),
            *choice
        );
    }
}

/// 3 (G15): a thread whose tab is behind another isn't seen: its news
/// shows the new dot.
#[gpui_kit::test]
fn a_thread_behind_another_tab_isn_t_seen(cx: &mut TestAppContext) {
    let scratch = Scratch::new("asked-behind");
    let now = projects::now_ms();
    let threads = |at: i64| {
        let mut twice = thread("t1", RunView::Idle, at);
        twice.name = "Twice".into();
        let mut stopped = thread("t2", RunView::Idle, now - 5000);
        stopped.name = "Stopped".into();
        vec![twice, stopped]
    };
    let (_workspace, mut cx, relay) = panel_with(cx, &scratch, threads(now - 4000), vec![]);
    click(&mut cx, "project-thread-t1-open");
    redraw_until(&mut cx, |cx| !drawn(cx, "project-thread-t1-new"));
    click(&mut cx, "project-thread-t2-open");
    redraw_until(&mut cx, |_| true);
    // Twice answers while Stopped is in front.
    now_is(&mut cx, &relay, 2, threads(now - 1000), vec![]);
    redraw_until(&mut cx, |cx| drawn(cx, "project-thread-t1-new"));
}
