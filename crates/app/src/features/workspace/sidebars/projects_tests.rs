//! The Project panel and the sidebar's Projects, driven as the person meets
//! them: the sidebar's section, the panel's tabs, rows and questions.

use std::time::Duration;

use super::machines::launcher_tests::redraw_until;
use super::projects::tests::{
    Scratch, attach, click, drain, drawn, next_of, panel_with, projects_hello, serve_list, summary,
    thread, window,
};
use crate::features::projects;
use crate::features::session::SessionView;
use gentle_core::projects::model::{ProjectFile, View, ViewArtifact};
use gpui_kit::{Entity, Modifiers, MouseButton, TestAppContext, VisualTestContext, px};
use pi_rpc::Incoming;
use pi_rpc::remote::Connection;
use pi_rpc::remote::relay::SessionInfo;
use pi_rpc::remote::relay::projects::{
    ArtifactView, ProjectView, QuestionView, RunView, ThreadView, project_answer,
};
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

/// Submit can't be pressed until there is an answer.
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

/// The orchestrator's tab is named after the project, a thread's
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

/// Rename is in the row's menu, which the ⋯ and the keyboard open;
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

/// The arrows go from one thread to the next and back.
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

/// The Working line stays a moment after the last thread rests.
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

/// A list of projects that can't be read, as from a newer server, takes
/// nothing away of what was shown.
#[gpui_kit::test]
fn a_list_that_cannot_be_read_keeps_what_was_shown(cx: &mut TestAppContext) {
    let scratch = Scratch::new("unread-list");
    let (_workspace, mut cx, relay) = panel_with(cx, &scratch, vec![], vec![]);
    relay
        .send(&json!({"type": "projects_changed", "project": "p2", "revision": 1}))
        .unwrap();
    let ask = next_of(&mut cx, &relay, "project_list");
    relay
        .send(&json!({"type": "projects", "id": ask["id"], "projects": [{"id": 7}]}))
        .unwrap();
    // Asked again only once that answer was taken in.
    relay
        .send(&json!({"type": "projects_changed", "project": "p2", "revision": 1}))
        .unwrap();
    next_of(&mut cx, &relay, "project_list");
    assert!(cx.update(|_, cx| projects::get(cx).unwrap().view("p1").is_some()));
}

/// A dialog of `method`, as Gentle Shell's own ask tools open it.
fn dialog(id: &str, method: &str, options: &[&str]) -> QuestionView {
    QuestionView {
        method: Some(method.into()),
        options: options.iter().map(|o| o.to_string()).collect(),
        ..question(id, "Which name?")
    }
}

/// Questions: the person's own words for a list, which win over a choice
/// clicked before, go to the question that list opens next, not to another
/// one that was open already, and stay in its field until it is settled.
#[gpui_kit::test]
fn own_words_go_to_the_question_their_list_opens(cx: &mut TestAppContext) {
    let scratch = Scratch::new("own-words");
    let busy = |questions: Vec<QuestionView>| {
        let mut busy = thread("t1", RunView::Busy, 5);
        busy.questions = questions;
        busy
    };
    let (older, input) = (question("q1", "Ship it?"), dialog("i1", "input", &[]));
    let list = dialog("d1", "select", &["Alba", "Brisa", "Type your answer"]);
    let (_workspace, mut cx, relay) =
        panel_with(cx, &scratch, vec![busy(vec![older.clone(), list])], vec![]);
    click(&mut cx, "project-thread-t1-open");
    redraw_until(&mut cx, |cx| drawn(cx, "project-ask-d1-answer-0"));
    click(&mut cx, "project-ask-d1-answer-0");
    click(&mut cx, "project-ask-d1-words");
    cx.simulate_input("Cielo");
    click(&mut cx, "project-ask-d1-submit");
    let listed = next_of(&mut cx, &relay, "project_answer");
    assert_eq!(
        (listed["dialog"].clone(), listed["value"].clone()),
        (json!("d1"), json!("Type your answer"))
    );
    relay
        .send(&json!({"type": "project_answered", "id": listed["id"]}))
        .unwrap();
    // The list is settled; the question it opens isn't there yet.
    changed(&mut cx, &relay, 2, vec![busy(vec![older.clone()])]);
    let sent = drain(&mut cx, &relay);
    assert!(sent.iter().all(|m| m["type"] != "project_answer"));
    changed(&mut cx, &relay, 3, vec![busy(vec![older.clone(), input])]);
    let words = next_of(&mut cx, &relay, "project_answer");
    assert_eq!(
        (words["dialog"].clone(), words["value"].clone()),
        (json!("i1"), json!("Cielo"))
    );
    // They didn't count: they are still in its field, and go from there.
    relay
        .send(&json!({"type": "error", "id": words["id"], "message": "Not now."}))
        .unwrap();
    redraw_until(&mut cx, |cx| drawn(cx, "project-ask-i1-submit"));
    click(&mut cx, "project-ask-i1-submit");
    let again = next_of(&mut cx, &relay, "project_answer");
    assert_eq!(
        (again["dialog"].clone(), again["value"].clone()),
        (json!("i1"), json!("Cielo"))
    );
    // Settled: a later question of the thread gets nothing.
    let later = dialog("i2", "input", &[]);
    changed(&mut cx, &relay, 4, vec![busy(vec![older, later])]);
    let sent = drain(&mut cx, &relay);
    assert!(sent.iter().all(|m| m["type"] != "project_answer"));
}

/// Questions: own words whose list another answer settled first go nowhere,
/// and neither do those of a run that ended before it asked for them.
#[gpui_kit::test]
fn own_words_of_a_settled_list_answer_no_other_question(cx: &mut TestAppContext) {
    let scratch = Scratch::new("own-words-stale");
    let asking = |run: RunView, questions: Vec<QuestionView>| {
        let mut asking = thread("t1", run, 5);
        asking.questions = questions;
        asking
    };
    let list = |id: &str| dialog(id, "select", &["Alba", "Type your answer"]);
    let first = asking(RunView::Busy, vec![list("d1")]);
    let (_workspace, mut cx, relay) = panel_with(cx, &scratch, vec![first], vec![]);
    click(&mut cx, "project-thread-t1-open");
    for (n, (id, refused)) in [("d1", true), ("d2", false)].into_iter().enumerate() {
        let revision = 2 + 4 * n as u64;
        changed(
            &mut cx,
            &relay,
            revision,
            vec![asking(RunView::Busy, vec![list(id)])],
        );
        let part = |part: &str| -> &'static str {
            Box::leak(format!("project-ask-{id}-{part}").into_boxed_str())
        };
        redraw_until(&mut cx, |cx| drawn(cx, part("words")));
        click(&mut cx, part("words"));
        cx.simulate_input("Cielo");
        click(&mut cx, part("submit"));
        let answer = next_of(&mut cx, &relay, "project_answer");
        let said = if refused {
            json!({"type": "error", "id": answer["id"], "message": "Answered already."})
        } else {
            json!({"type": "project_answered", "id": answer["id"]})
        };
        relay.send(&said).unwrap();
        redraw_until(&mut cx, |_| true);
        let between = if refused {
            RunView::Busy
        } else {
            RunView::Idle
        };
        changed(&mut cx, &relay, revision + 1, vec![asking(between, vec![])]);
        let input = dialog(&format!("i{n}"), "input", &[]);
        changed(
            &mut cx,
            &relay,
            revision + 2,
            vec![asking(RunView::Busy, vec![input])],
        );
        let sent = drain(&mut cx, &relay);
        assert!(sent.iter().all(|m| m["type"] != "project_answer"), "{id}");
    }
}

/// The blue dot shows for news in a thread that isn't open, goes once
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

/// The node whose element id is exactly `id`, as a screen reader reads it.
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

/// Project `p1` (orchestrator `o1`) as `shown` says it, its chat open with
/// its panel; the server's end.
fn shop(
    cx: &mut TestAppContext,
    scratch: &Scratch,
    shown: ProjectView,
) -> (Entity<Workspace>, VisualTestContext, Connection) {
    let (workspace, mut cx) = window(cx, scratch, 1280., 1.);
    let relay = attach(&mut cx, &projects_hello());
    serve_list(
        &mut cx,
        &relay,
        &[summary("p1", "Shop", "o1", 10, 0)],
        &[shown],
    );
    let listed = [SessionInfo::named("o1", "o1")];
    relay
        .send(&pi_rpc::remote::relay::sessions(&listed))
        .unwrap();
    click(&mut cx, "project-row-p1");
    redraw_until(&mut cx, |cx| drawn(cx, "project-panel"));
    (workspace, cx, relay)
}

/// The chat of the open tab on `session` of this computer's server.
fn chat_of(
    workspace: &Entity<Workspace>,
    session: &str,
    cx: &mut VisualTestContext,
) -> Option<Entity<SessionView>> {
    workspace.read_with(cx, |ws, cx| {
        ws.panes.values().find_map(|pane| {
            let agent = pane.session.clone()?;
            (agent.read(cx).served() == Some(session)).then_some(agent)
        })
    })
}

/// What the composer of `session`'s chat holds.
fn composer_of(workspace: &Entity<Workspace>, session: &str, cx: &mut VisualTestContext) -> String {
    let agent = chat_of(workspace, session, cx).expect("its chat");
    cx.update(|_, cx| agent.read(cx).composer().read(cx).value().to_string())
}

fn text(key: &'static str, cx: &mut VisualTestContext) -> String {
    cx.update(|_, cx| crate::shared::language::text(cx, key))
}

/// Shows custom view `id` of `p1`, as its tab does.
fn show(cx: &mut VisualTestContext, id: &str) {
    cx.update(|_, cx| projects::change_own(cx, |own| own.show_view("p1", id)));
    redraw_until(cx, |_| true);
}

fn empty_view(id: &str) -> View {
    View {
        id: id.into(),
        name: None,
        artifact: None,
    }
}

/// A starter and an empty view's request go in the orchestrator's composer
/// with what the person had typed there, which stays.
#[gpui_kit::test]
fn a_request_in_the_chat_keeps_the_draft(cx: &mut TestAppContext) {
    let scratch = Scratch::new("keeps-draft");
    let mut shown = super::projects::tests::view("p1", "o1", vec![]);
    shown.views = vec![empty_view("v1")];
    // No agent starts: a computer with no Gentle Shell (CI) fails the
    // start, which disables the composer.
    cx.update(|cx| {
        cx.set_global(crate::features::session::InertTestBackend(
            Default::default(),
        ))
    });
    let (workspace, mut cx, _relay) = shop(cx, &scratch, shown);
    redraw_until(&mut cx, |_| true);
    let agent = chat_of(&workspace, "o1", &mut cx).unwrap();
    cx.update(|_, cx| agent.update(cx, |view, cx| view.enable_test_composer(cx)));
    cx.run_until_parked();
    cx.update(|window, cx| {
        let target = agent.read(cx).keyboard_target(cx);
        window.focus(&target, cx);
    });
    cx.simulate_input("half a thought");
    redraw_until(&mut cx, |_| true);
    assert_eq!(composer_of(&workspace, "o1", &mut cx), "half a thought");
    click(&mut cx, "project-start-plan");
    let (plan, ask) = (
        text("projects.start.plan_text", &mut cx),
        text("projects.ask_text", &mut cx),
    );
    let held = composer_of(&workspace, "o1", &mut cx);
    assert!(
        held.contains("half a thought") && held.contains(&plan),
        "{held}"
    );
    show(&mut cx, "v1");
    click(&mut cx, "project-view-v1-ask");
    let held = composer_of(&workspace, "o1", &mut cx);
    assert!(
        held.contains("half a thought") && held.contains(&plan) && held.contains(&ask),
        "{held}"
    );
}

/// A file a thread made on another machine isn't opened here: its row says
/// it can't be shown.
#[gpui_kit::test]
fn a_file_on_another_machine_opens_nothing_here(cx: &mut TestAppContext) {
    let scratch = Scratch::new("file-away");
    let path = scratch.0.join("notes.md");
    std::fs::write(&path, "# Notes").unwrap();
    let mut away = thread("t1", RunView::Idle, 5);
    away.machine = "ssh://box".into();
    let mut shown = super::projects::tests::view("p1", "o1", vec![away]);
    shown.record.outputs.insert(
        "t1".into(),
        gentle_core::projects::model::Output {
            status: None,
            files: vec![ProjectFile {
                machine: "ssh://box".into(),
                path: path.to_string_lossy().into_owned(),
            }],
            pulls: vec![],
        },
    );
    let (workspace, mut cx, _relay) = shop(cx, &scratch, shown);
    redraw_until(&mut cx, |cx| drawn(cx, "project-thread-t1-file-0"));
    let opened = std::rc::Rc::new(std::cell::Cell::new(0));
    let _heard = cx.update(|_, cx| {
        let panel = workspace
            .read(cx)
            .projects_dock
            .panel
            .as_ref()
            .unwrap()
            .0
            .clone();
        let opened = opened.clone();
        cx.subscribe(&panel, move |_, event: &projects::PanelEvent, _| {
            if matches!(event, projects::PanelEvent::OpenFile(_)) {
                opened.set(opened.get() + 1);
            }
        })
    });
    click(&mut cx, "project-thread-t1-file-0");
    redraw_until(&mut cx, |_| true);
    assert_eq!(opened.get(), 0, "nothing of this computer opens");
    let said = label("project-thread-t1-file-0", &mut cx);
    assert!(
        said.contains(&text("projects.elsewhere", &mut cx)),
        "{said}"
    );
}

fn artifact(path: &std::path::Path, machine: &str, kind: &str) -> ArtifactView {
    ArtifactView {
        id: path.to_string_lossy().into_owned(),
        machine: machine.into(),
        name: "plan.md".into(),
        kind: kind.into(),
        version: Some("1".into()),
        ..Default::default()
    }
}

fn view_of(id: &str, artifact: &ArtifactView) -> View {
    View {
        artifact: Some(ViewArtifact {
            thing: artifact.id.clone(),
            name: artifact.name.clone(),
        }),
        ..empty_view(id)
    }
}

/// Redraws the window until `ready`, each view drawn again.
fn refresh_until(
    cx: &mut VisualTestContext,
    mut ready: impl FnMut(&mut VisualTestContext) -> bool,
) {
    redraw_until(cx, |cx| {
        cx.update(|window, _| window.refresh());
        ready(cx)
    });
}

/// A document or page of another machine isn't read here, and one that
/// can't be read says so and is read again, its version the same.
#[gpui_kit::test]
fn an_artifact_shows_only_where_it_can_be_read(cx: &mut TestAppContext) {
    let scratch = Scratch::new("artifact-away");
    let away = scratch.0.join("away.md");
    std::fs::write(&away, "# Secret").unwrap();
    let later = scratch.0.join("later.md");
    let page = scratch.0.join("away.html");
    std::fs::write(&page, "<p>Budget</p>").unwrap();
    let artifacts = vec![
        artifact(&away, "ssh://box", "document"),
        artifact(&later, "local", "document"),
        artifact(&page, "ssh://box", "widget"),
    ];
    let mut shown = super::projects::tests::view("p1", "o1", vec![]);
    shown.views = vec![
        view_of("v1", &artifacts[0]),
        view_of("v2", &artifacts[1]),
        view_of("v3", &artifacts[2]),
    ];
    shown.artifacts = artifacts;
    let (_workspace, mut cx, _relay) = shop(cx, &scratch, shown);
    show(&mut cx, "v1");
    redraw_until(&mut cx, |cx| drawn(cx, "project-view-v1-cannot"));
    show(&mut cx, "v3");
    redraw_until(&mut cx, |cx| drawn(cx, "project-view-v3-cannot"));
    assert!(!drawn(&mut cx, "project-view-v3-open"));
    show(&mut cx, "v2");
    redraw_until(&mut cx, |cx| drawn(cx, "project-view-v2-cannot"));
    std::fs::write(&later, "# Later").unwrap();
    refresh_until(&mut cx, |cx| !drawn(cx, "project-view-v2-cannot"));
}

/// A thread nothing was heard of since it started has Stop on its row.
#[gpui_kit::test]
fn a_thread_never_heard_of_can_be_stopped(cx: &mut TestAppContext) {
    let scratch = Scratch::new("unheard");
    let (_workspace, mut cx, relay) =
        panel_with(cx, &scratch, vec![thread("u", RunView::Idle, 0)], vec![]);
    cx.update(|_, cx| {
        projects::threads::unheard_since("p1", "u", projects::now_ms() - 3 * 60_000, cx)
    });
    refresh_until(&mut cx, |cx| drawn(cx, "project-thread-u-quiet"));
    click(&mut cx, "project-thread-u-stop");
    let stop = next_of(&mut cx, &relay, "project_thread");
    assert_eq!(
        (stop["thread"].clone(), stop["do"].clone()),
        (json!("u"), json!("stop"))
    );
}

/// An open thread of another machine at work goes on there: quitting asks
/// nothing of it.
#[gpui_kit::test]
fn quitting_says_nothing_of_an_open_thread_elsewhere(cx: &mut TestAppContext) {
    let scratch = Scratch::new("quit-away");
    let mut away = thread("t9", RunView::Busy, projects::now_ms());
    away.machine = "ssh://box".into();
    let (workspace, mut cx, _relay) = panel_with(cx, &scratch, vec![away], vec![]);
    click(&mut cx, "project-thread-t9-open");
    let remote = |cx: &mut VisualTestContext| {
        workspace.read_with(cx, |ws, cx| {
            ws.panes.values().find_map(|pane| {
                let agent = pane.session.clone()?;
                (agent.read(cx).remote_session()?.session == "t9").then_some(agent)
            })
        })
    };
    redraw_until(&mut cx, |cx| remote(cx).is_some());
    let agent = remote(&mut cx).unwrap();
    cx.update(|window, cx| {
        let start = Incoming::Event(json!({"type": "agent_start"}));
        agent.update(cx, |agent, cx| agent.handle_batch(vec![start], window, cx))
    });
    redraw_until(&mut cx, |_| true);
    let running = workspace.read_with(&cx, |ws, cx| ws.running_work(cx));
    assert!(running.is_empty(), "{running:?}");
}

/// S10, S11: a project's row, open or hovered, and its rail tile take the
/// sidebar's fills on a theme that names them.
#[gpui_kit::test]
fn project_rows_take_the_sidebar_fills(cx: &mut TestAppContext) {
    use crate::shared::themes;
    use crate::shared::ui::{self, painted};

    let _theme = themes::palette_for_test(themes::builtin_palette_for_test("Paper Dark"));
    let scratch = Scratch::new("fills");
    let (workspace, mut cx) = window(cx, &scratch, 1280., 1.);
    let relay = attach(&mut cx, &projects_hello());
    serve_list(&mut cx, &relay, &[summary("p1", "Shop", "o1", 10, 0)], &[]);
    let at = cx.debug_bounds("project-row-p1").unwrap().center();
    cx.simulate_mouse_move(at, None, Modifiers::none());
    redraw_until(&mut cx, |_| true);
    assert_eq!(
        painted("project-row-p1", &mut cx).fill,
        [ui::sidebar_hover()]
    );
    click(&mut cx, "project-row-p1");
    let away = gpui_kit::point(gpui_kit::px(900.), gpui_kit::px(300.));
    cx.simulate_mouse_move(away, None, Modifiers::none());
    redraw_until(&mut cx, |cx| {
        painted("project-row-p1", cx).fill == [ui::sidebar_selected()]
    });
    cx.update(|_, cx| workspace.update(cx, |ws, cx| ws.toggle_sidebar_compact(cx)));
    redraw_until(&mut cx, |cx| drawn(cx, "compact-projects"));
    redraw_until(&mut cx, |cx| {
        painted("project-row-p1", cx).fill == [ui::sidebar_selected()]
    });
}

/// The compact rail's + opens the new project's sheet there.
#[gpui_kit::test]
fn the_rail_s_plus_opens_the_sheet(cx: &mut TestAppContext) {
    let scratch = Scratch::new("rail-new");
    let (workspace, mut cx) = window(cx, &scratch, 1280., 1.);
    let relay = attach(&mut cx, &projects_hello());
    serve_list(&mut cx, &relay, &[summary("p1", "Shop", "o1", 10, 0)], &[]);
    cx.update(|_, cx| workspace.update(cx, |ws, cx| ws.toggle_sidebar_compact(cx)));
    redraw_until(&mut cx, |cx| drawn(cx, "compact-projects"));
    click(&mut cx, "projects-new");
    redraw_until(&mut cx, |cx| drawn(cx, "new-project-name"));
}

/// Opens the project row's menu with the keyboard, from the row, with the
/// pointer `away`.
fn menu_by_keys(cx: &mut VisualTestContext, away: gpui_kit::Point<gpui_kit::Pixels>) {
    let row = cx.debug_bounds("project-row-p1").unwrap();
    // Pressed on the row and let go away from it: the row has the keyboard,
    // nothing is clicked.
    cx.simulate_mouse_down(row.center(), MouseButton::Left, Modifiers::none());
    cx.simulate_mouse_up(away, MouseButton::Left, Modifiers::none());
    cx.simulate_mouse_move(away, None, Modifiers::none());
    cx.simulate_keystrokes("shift-f10");
    redraw_until(cx, |_| true);
}

/// The row's menu opened with the keyboard opens at the row: its first
/// item, Rename, is under it.
#[gpui_kit::test]
fn the_row_menu_by_keyboard_opens_at_the_row(cx: &mut TestAppContext) {
    let scratch = Scratch::new("menu-keys");
    let (_workspace, mut cx) = window(cx, &scratch, 1280., 1.);
    let relay = attach(&mut cx, &projects_hello());
    serve_list(&mut cx, &relay, &[summary("p1", "Shop", "o1", 10, 0)], &[]);
    redraw_until(&mut cx, |cx| drawn(cx, "project-row-p1"));
    menu_by_keys(&mut cx, gpui_kit::point(px(1200.), px(700.)));
    let row = cx.debug_bounds("project-row-p1").unwrap();
    cx.simulate_click(
        gpui_kit::point(row.left() + px(30.), row.bottom() + px(14.)),
        Modifiers::none(),
    );
    redraw_until(&mut cx, |cx| drawn(cx, "project-row-p1-name"));
}

/// A click in a project's name being typed stays there: its chat doesn't
/// open, and the name can still be typed.
#[gpui_kit::test]
fn a_click_in_the_name_being_typed_stays_there(cx: &mut TestAppContext) {
    let scratch = Scratch::new("rename-click");
    let (workspace, mut cx) = window(cx, &scratch, 1280., 1.);
    let relay = attach(&mut cx, &projects_hello());
    serve_list(&mut cx, &relay, &[summary("p1", "Shop", "o1", 10, 0)], &[]);
    redraw_until(&mut cx, |cx| drawn(cx, "project-row-p1"));
    let at = cx.debug_bounds("project-row-p1").unwrap().center();
    cx.simulate_mouse_down(at, MouseButton::Right, Modifiers::none());
    cx.simulate_mouse_up(at, MouseButton::Right, Modifiers::none());
    redraw_until(&mut cx, |_| true);
    cx.simulate_click(at + gpui_kit::point(px(30.), px(14.)), Modifiers::none());
    redraw_until(&mut cx, |cx| drawn(cx, "project-row-p1-name"));
    click(&mut cx, "project-row-p1-name");
    redraw_until(&mut cx, |_| true);
    assert!(drawn(&mut cx, "project-row-p1-name"), "still renaming");
    let tabs = super::projects::tests::served_tabs(&workspace, &mut cx);
    assert!(!tabs.contains(&"o1".to_string()), "{tabs:?}");
}
