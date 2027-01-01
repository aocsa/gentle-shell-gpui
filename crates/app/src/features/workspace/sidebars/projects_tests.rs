//! The Project panel and the sidebar's Projects, driven as the person meets
//! them: the polish of slice 5 and the panel's other tabs (T9).

use std::time::Duration;

use super::machines::launcher_tests::redraw_until;
use super::projects::tests::{Scratch, click, drain, drawn, next_of, panel_with, thread, window};
use crate::features::projects;
use gpui_kit::{Entity, TestAppContext, VisualTestContext};
use pi_rpc::remote::relay::projects::{QuestionView, RunView, ThreadView, project_answer};
use serde_json::json;

use super::super::Workspace;

/// Whether Submit of thread `session`'s question can be pressed.
fn can_submit(workspace: &Entity<Workspace>, session: &str, cx: &mut VisualTestContext) -> bool {
    cx.update(|_, cx| {
        let panel = workspace
            .read(cx)
            .projects_dock
            .panel
            .as_ref()
            .unwrap()
            .0
            .clone();
        panel.read(cx).can_submit(session, cx)
    })
}

fn question(dialog: &str, text: &str) -> QuestionView {
    QuestionView {
        dialog: dialog.into(),
        text: text.into(),
        options: vec!["Yes".into(), "No".into()],
        ..Default::default()
    }
}

fn asks(session: &str, dialog: &str) -> ThreadView {
    let mut asks = thread(session, RunView::Idle, 5);
    asks.questions = vec![question(dialog, "Ship it?")];
    asks
}

/// Polish 2: Submit can't be pressed until there is an answer.
#[gpui_kit::test]
fn submit_waits_for_an_answer(cx: &mut TestAppContext) {
    let scratch = Scratch::new("submit");
    let (workspace, mut cx, relay) = panel_with(cx, &scratch, vec![asks("t1", "d1")], vec![]);
    redraw_until(&mut cx, |cx| drawn(cx, "project-thread-t1-submit"));
    assert!(!can_submit(&workspace, "t1", &mut cx));
    click(&mut cx, "project-thread-t1-submit");
    assert!(drain(&mut cx, &relay).iter().all(|m| m["type"] != "answer"));
    click(&mut cx, "project-thread-t1-answer-0");
    redraw_until(&mut cx, |_| true);
    assert!(can_submit(&workspace, "t1", &mut cx));
}

/// The title of the tab whose session is `session`.
fn tab_title(workspace: &Entity<Workspace>, session: &str, cx: &mut VisualTestContext) -> String {
    redraw_until(cx, |_| true);
    workspace.read_with(cx, |ws, cx| {
        let (id, _) = ws
            .panes
            .iter()
            .find(|(_, pane)| {
                pane.session
                    .as_ref()
                    .is_some_and(|s| s.read(cx).served() == Some(session))
            })
            .expect("a tab");
        ws.pane_title(*id).to_string()
    })
}

/// Polish 4: the orchestrator's tab is named after the project, a thread's
/// after the thread, and follows a rename.
#[gpui_kit::test]
fn tabs_are_named_after_the_project_and_the_thread(cx: &mut TestAppContext) {
    let scratch = Scratch::new("titles");
    let (workspace, mut cx, relay) =
        panel_with(cx, &scratch, vec![thread("t1", RunView::Idle, 5)], vec![]);
    assert_eq!(tab_title(&workspace, "o1", &mut cx), "Shop");
    click(&mut cx, "project-thread-t1-open");
    assert_eq!(tab_title(&workspace, "t1", &mut cx), "t1");
    relay
        .send(&json!({"type": "projects_changed", "project": "p1", "revision": 2}))
        .unwrap();
    let get = next_of(&mut cx, &relay, "project_get");
    let mut renamed =
        super::projects::tests::view("p1", "o1", vec![thread("t1", RunView::Idle, 5)]);
    renamed.revision = 2;
    renamed.threads[0].name = "Docs".into();
    relay
        .send(&project_answer(get["id"].as_str().unwrap(), &renamed))
        .unwrap();
    redraw_until(&mut cx, |cx| {
        cx.update(|_, cx| {
            projects::get(cx)
                .and_then(|p| p.view("p1"))
                .is_some_and(|v| v.revision == 2)
        })
    });
    assert_eq!(tab_title(&workspace, "t1", &mut cx), "Docs");
}

/// Polish 5: Rename is in the row's menu, which the ⋯ and the keyboard open;
/// the acts stay beside the row.
#[gpui_kit::test]
fn rename_is_in_the_row_menu(cx: &mut TestAppContext) {
    let scratch = Scratch::new("menu");
    let (workspace, mut cx, relay) = panel_with(
        cx,
        &scratch,
        vec![thread("rests", RunView::Idle, 5)],
        vec![],
    );
    redraw_until(&mut cx, |cx| drawn(cx, "project-thread-rests-menu"));
    assert!(
        !drawn(&mut cx, "project-thread-rests-rename"),
        "not on the row"
    );
    click(&mut cx, "project-thread-rests-menu");
    redraw_until(&mut cx, |cx| drawn(cx, "project-thread-rests-rename"));
    // The keyboard goes into the menu.
    assert!(cx.update(|window, cx| {
        let panel = workspace
            .read(cx)
            .projects_dock
            .panel
            .as_ref()
            .unwrap()
            .0
            .clone();
        panel.read(cx).menu_has_keyboard(window)
    }));
    cx.simulate_keystrokes("escape");
    redraw_until(&mut cx, |cx| !drawn(cx, "project-thread-rests-rename"));
    // By keyboard: from the row, Shift-F10 opens it.
    cx.update(|window, cx| {
        let panel = workspace
            .read(cx)
            .projects_dock
            .panel
            .as_ref()
            .unwrap()
            .0
            .clone();
        panel.update(cx, |panel, cx| panel.focus_thread("rests", window, cx));
    });
    cx.simulate_keystrokes("shift-f10");
    redraw_until(&mut cx, |cx| drawn(cx, "project-thread-rests-rename"));
    click(&mut cx, "project-thread-rests-rename");
    redraw_until(&mut cx, |cx| drawn(cx, "project-thread-rests-name"));
    cx.simulate_keystrokes(if cfg!(target_os = "macos") {
        "cmd-a"
    } else {
        "ctrl-a"
    });
    cx.simulate_input("Docs");
    cx.simulate_keystrokes("enter");
    let rename = next_of(&mut cx, &relay, "project_thread");
    assert_eq!(rename["name"], "Docs");
}

/// The thread whose row has the keyboard.
fn focused_thread(workspace: &Entity<Workspace>, cx: &mut VisualTestContext) -> Option<String> {
    cx.update(|window, cx| {
        let panel = workspace.read(cx).projects_dock.panel.as_ref()?.0.clone();
        panel.read(cx).focused_thread(window, cx)
    })
}

/// Polish 7: the arrows go from one thread to the next and back.
#[gpui_kit::test]
fn arrows_go_between_threads(cx: &mut TestAppContext) {
    let scratch = Scratch::new("arrows");
    let now = projects::now_ms();
    let threads = vec![
        thread("a", RunView::Idle, now - 1000),
        thread("b", RunView::Idle, now - 2000),
        thread("c", RunView::Idle, now - 3000),
    ];
    let (workspace, mut cx, _relay) = panel_with(cx, &scratch, threads, vec![]);
    click(&mut cx, "project-thread-a-open");
    // A click opens the thread; the keyboard goes back to its row.
    cx.update(|window, cx| {
        let panel = workspace
            .read(cx)
            .projects_dock
            .panel
            .as_ref()
            .unwrap()
            .0
            .clone();
        panel.update(cx, |panel, cx| panel.focus_thread("a", window, cx));
    });
    cx.simulate_keystrokes("down");
    assert_eq!(focused_thread(&workspace, &mut cx).as_deref(), Some("b"));
    cx.simulate_keystrokes("down down");
    assert_eq!(
        focused_thread(&workspace, &mut cx).as_deref(),
        Some("c"),
        "stays at the end"
    );
    cx.simulate_keystrokes("up");
    assert_eq!(focused_thread(&workspace, &mut cx).as_deref(), Some("b"));
}

/// Polish 7: the Working line stays a moment after the last thread rests.
#[gpui_kit::test]
fn the_working_line_stays_a_moment(cx: &mut TestAppContext) {
    let scratch = Scratch::new("linger");
    let (_workspace, mut cx, relay) =
        panel_with(cx, &scratch, vec![thread("t1", RunView::Busy, 5)], vec![]);
    redraw_until(&mut cx, |cx| drawn(cx, "project-working"));
    relay
        .send(&json!({"type": "projects_changed", "project": "p1", "revision": 2}))
        .unwrap();
    let get = next_of(&mut cx, &relay, "project_get");
    let mut rests = super::projects::tests::view("p1", "o1", vec![thread("t1", RunView::Idle, 6)]);
    rests.revision = 2;
    relay
        .send(&project_answer(get["id"].as_str().unwrap(), &rests))
        .unwrap();
    redraw_until(&mut cx, |cx| {
        cx.update(|_, cx| {
            projects::get(cx)
                .and_then(|p| p.view("p1"))
                .is_some_and(|v| v.revision == 2)
        })
    });
    assert!(drawn(&mut cx, "project-working"), "it stays");
    // On the test clock: no real time passes.
    cx.executor().advance_clock(Duration::from_millis(1000));
    redraw_until(&mut cx, |_| true);
    assert!(drawn(&mut cx, "project-working"), "still within its moment");
    cx.executor().advance_clock(Duration::from_millis(600));
    redraw_until(&mut cx, |cx| !drawn(cx, "project-working"));
    let _ = window;
}

/// Questions: several open ones are normal; two show, the rest on request,
/// each answered on its own.
#[gpui_kit::test]
fn every_open_question_shows_two_at_first(cx: &mut TestAppContext) {
    let scratch = Scratch::new("many");
    let mut many = thread("t1", RunView::Idle, 5);
    many.questions = vec![
        question("q1", "One?"),
        question("q2", "Two?"),
        question("q3", "Three?"),
    ];
    let (_workspace, mut cx, relay) = panel_with(cx, &scratch, vec![many], vec![]);
    redraw_until(&mut cx, |cx| drawn(cx, "project-thread-t1-ask1-answer-0"));
    assert!(drawn(&mut cx, "project-thread-t1-answer-0"));
    assert!(!drawn(&mut cx, "project-thread-t1-ask2-answer-0"));
    click(&mut cx, "project-thread-t1-asks-more");
    redraw_until(&mut cx, |cx| drawn(cx, "project-thread-t1-ask2-answer-0"));
    click(&mut cx, "project-thread-t1-ask1-decline");
    let declined = next_of(&mut cx, &relay, "project_answer");
    assert_eq!(
        (declined["dialog"].clone(), declined["cancelled"].clone()),
        (json!("q2"), json!(true))
    );
}

/// Questions: a thread's open question is a card above its own chat's
/// composer, answered there as in the panel; once settled it goes from both.
#[gpui_kit::test]
fn a_question_is_a_card_in_its_thread_s_chat(cx: &mut TestAppContext) {
    let scratch = Scratch::new("card");
    let (workspace, mut cx, relay) = panel_with(cx, &scratch, vec![asks("t1", "q1")], vec![]);
    click(&mut cx, "project-thread-t1-open");
    redraw_until(&mut cx, |cx| drawn(cx, "project-ask-q1-answer-1"));
    click(&mut cx, "project-ask-q1-answer-1");
    click(&mut cx, "project-ask-q1-submit");
    let answer = next_of(&mut cx, &relay, "project_answer");
    assert_eq!(
        (
            answer["thread"].clone(),
            answer["dialog"].clone(),
            answer["value"].clone()
        ),
        (json!("t1"), json!("q1"), json!("No"))
    );
    relay
        .send(&json!({"type": "project_answered", "id": answer["id"]}))
        .unwrap();
    relay
        .send(&json!({"type": "projects_changed", "project": "p1", "revision": 2}))
        .unwrap();
    let get = next_of(&mut cx, &relay, "project_get");
    let mut settled =
        super::projects::tests::view("p1", "o1", vec![thread("t1", RunView::Busy, 6)]);
    settled.revision = 2;
    relay
        .send(&project_answer(get["id"].as_str().unwrap(), &settled))
        .unwrap();
    redraw_until(&mut cx, |cx| !drawn(cx, "project-ask-q1-answer-1"));
    let _ = workspace;
}

/// Questions: the orchestrator's own question is a card in its chat, and
/// the project's row has the dot; it is answered with its session.
#[gpui_kit::test]
fn the_orchestrator_s_own_question_is_a_card_in_its_chat(cx: &mut TestAppContext) {
    let scratch = Scratch::new("own");
    let (_workspace, mut cx) = window(cx, &scratch, 1280., 1.);
    let relay = super::projects::tests::attach(&mut cx, &super::projects::tests::projects_hello());
    let mut asking = super::projects::tests::view("p1", "o1", vec![]);
    asking.questions = vec![question("q0", "Which repository?")];
    super::projects::tests::serve_list(
        &mut cx,
        &relay,
        &[super::projects::tests::summary("p1", "Shop", "o1", 10, 1)],
        &[asking],
    );
    assert!(cx.update(|_, cx| projects::get(cx).unwrap().waits("p1")));
    click(&mut cx, "project-row-p1");
    redraw_until(&mut cx, |cx| drawn(cx, "project-ask-q0-answer-0"));
    click(&mut cx, "project-ask-q0-answer-0");
    click(&mut cx, "project-ask-q0-submit");
    let answer = next_of(&mut cx, &relay, "project_answer");
    assert_eq!(
        (answer["thread"].clone(), answer["value"].clone()),
        (json!("o1"), json!("Yes"))
    );
}

/// Sends project `p1` at `revision` with `threads` as the server's view.
fn changed(
    cx: &mut VisualTestContext,
    relay: &pi_rpc::remote::Connection,
    revision: u64,
    threads: Vec<ThreadView>,
) {
    relay
        .send(&json!({"type": "projects_changed", "project": "p1", "revision": revision}))
        .unwrap();
    let get = next_of(cx, relay, "project_get");
    let mut now = super::projects::tests::view("p1", "o1", threads);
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

/// B8: the blue dot shows for news in a thread that isn't open, goes once
/// it is opened, stays away while it is open, and never shows while it works.
#[gpui_kit::test]
fn the_blue_dot_follows_the_news(cx: &mut TestAppContext) {
    let scratch = Scratch::new("dot");
    let now = projects::now_ms();
    let (workspace, mut cx, relay) = panel_with(
        cx,
        &scratch,
        vec![thread("t1", RunView::Busy, now - 1000)],
        vec![],
    );
    assert!(
        !drawn(&mut cx, "project-thread-t1-new"),
        "not while it works"
    );
    changed(
        &mut cx,
        &relay,
        2,
        vec![thread("t1", RunView::Idle, now - 500)],
    );
    assert!(
        drawn(&mut cx, "project-thread-t1-new"),
        "news while it isn't open"
    );
    click(&mut cx, "project-thread-t1-open");
    redraw_until(&mut cx, |cx| !drawn(cx, "project-thread-t1-new"));
    // News while it is the open tab is seen at once.
    changed(
        &mut cx,
        &relay,
        3,
        vec![thread("t1", RunView::Idle, now - 100)],
    );
    redraw_until(&mut cx, |_| true);
    assert!(!drawn(&mut cx, "project-thread-t1-new"));
    // Back on the orchestrator, news shows again.
    click(&mut cx, "project-row-p1");
    changed(&mut cx, &relay, 4, vec![thread("t1", RunView::Idle, now)]);
    redraw_until(&mut cx, |cx| drawn(cx, "project-thread-t1-new"));
    let _ = workspace;
}

/// The node whose element id is exactly `id`, as a screen reader and the
/// A/B harness's driver read it.
fn node(id: &str, cx: &mut VisualTestContext) -> serde_json::Value {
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

/// A whole panel reads through the accessibility tree: the tabs with the
/// count, each group's heading and whether it is open, each thread's name,
/// state, line, steps, machine, pull request and news, and the question
/// with its choices.
#[gpui_kit::test]
fn the_panel_reads_through_accessibility(cx: &mut TestAppContext) {
    let scratch = Scratch::new("a11y");
    let now = projects::now_ms();
    let mut asking = asks("t1", "q1");
    asking.name = "Make trail search faster".into();
    let mut busy = thread("t2", RunView::Busy, now - 1000);
    busy.name = "Check battery".into();
    busy.machine = "ssh://me@box".into();
    busy.offline = Some("box is down".into());
    let (_workspace, mut cx, _relay) = panel_with(cx, &scratch, vec![asking, busy], vec![]);
    redraw_until(&mut cx, |cx| drawn(cx, "project-thread-t2"));
    let panel = node("project-panel", &mut cx);
    assert_eq!(panel["aria"]["role"], "Region");
    assert!(
        label("project-tab-threads", &mut cx).contains('1'),
        "the count"
    );
    let heading = node("project-group-needs", &mut cx);
    assert!(heading["aria"]["label"].as_str().unwrap().contains("1"));
    assert_eq!(heading["aria"]["expanded"], true);
    let row = label("project-thread-t2", &mut cx);
    for part in ["Check battery", "Working", "ssh://me@box", "box is down"] {
        assert!(row.contains(part), "{part} in {row}");
    }
    let asked = label("project-thread-t1", &mut cx);
    assert!(
        asked.contains("Make trail search faster") && asked.contains("Waiting on you"),
        "{asked}"
    );
    assert_eq!(label("project-thread-t1-answer-0", &mut cx), "Yes");
    assert_eq!(
        node("project-thread-t1-answer-1", &mut cx)["aria"]["role"],
        "RadioButton"
    );
    assert!(!label("project-thread-t1-submit", &mut cx).is_empty());
    assert!(!label("projects-new", &mut cx).is_empty());
    assert!(label("project-row-p1", &mut cx).contains("Shop"));
}
