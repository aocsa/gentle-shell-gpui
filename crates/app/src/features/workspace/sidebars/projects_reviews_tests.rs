//! S12 (odd/tasks/projects.md): Gentle AI's review question inside a
//! project. The person may skip reviews in the whole project, from the card
//! of such a question or from the project's settings; what was skipped is
//! one quiet line in the Threads tab; and a question the server answers for
//! them doesn't show in their chat meanwhile.

use std::time::Duration;

use super::machines::launcher_tests::redraw_until;
use super::projects::tests::{
    Scratch, attach, click, drain, drawn, next_of, panel_with, projects_hello, scroll_to_end,
    serve_list, summary, thread, view, window,
};
use crate::features::projects;
use gentle_core::projects::reviews::{Reviews, SkippedReview};
use gpui_kit::{Entity, TestAppContext, VisualTestContext};
use pi_rpc::remote::Connection;
use pi_rpc::remote::relay::projects::{ProjectView, QuestionView, RunView};
use pi_rpc::{Incoming, UiMethod, UiRequest};
use serde_json::{Value, json};

use super::super::Workspace;

/// Gentle AI's review question as Gentle Shell asks it (the scripted runs'
/// words, scripts/projects-real/lib/choices.mjs).
const TITLE: &str = "Gentle AI can review this change before you call it done.

Reason: Review can help identify potential security issues.
Value: Reviewing takes a little longer and makes the result safer.
Risk: high; 5 changed file(s), 770 changed line(s).
Target:
sha256:7d383dd0acbe53911b959dab39f6583f0afc22c8b9453115e5d0c6abd0edd8c1

Ownership: The first two actions are provider-owned and apply only to this candidate. The third action is owned by the Pi host. It runs the current provider grant for this frozen candidate.";

const OPTIONS: [&str; 3] = [
    "1. Review this change\nEffect: Reviews only this change; later medium- or high-risk changes ask again, and delivery needs separate approval.",
    "2. Skip this time\nEffect: Skips only this change; no review record is created, and future reviews stay enabled.",
    "3. Always allow (this session and repository)\nEffect: Reviews this change and allows later reviews in this session and repository; revoke anytime.",
];

fn review(dialog: &str) -> QuestionView {
    QuestionView {
        dialog: dialog.into(),
        text: TITLE.into(),
        method: Some("select".into()),
        options: OPTIONS.map(String::from).to_vec(),
        ..Default::default()
    }
}

/// Project `p1` (orchestrator `o1`) as `shown` says, its panel on `tab`.
fn opened(
    cx: &mut TestAppContext,
    scratch: &Scratch,
    shown: ProjectView,
    tab: &str,
) -> (Entity<Workspace>, VisualTestContext, Connection) {
    let (workspace, mut cx) = window(cx, scratch, 1280., 1.);
    let relay = attach(&mut cx, &projects_hello());
    serve_list(
        &mut cx,
        &relay,
        &[summary("p1", "Shop", "o1", 10, 0)],
        &[shown],
    );
    click(&mut cx, "project-row-p1");
    redraw_until(&mut cx, |cx| drawn(cx, "project-panel"));
    click(&mut cx, &format!("project-tab-{tab}"));
    (workspace, cx, relay)
}

fn edit(cx: &mut VisualTestContext, relay: &Connection) -> Value {
    next_of(cx, relay, "project_edit")["edit"].clone()
}

fn no_edit(cx: &mut VisualTestContext, relay: &Connection) {
    let sent = drain(cx, relay);
    assert!(sent.iter().all(|m| m["type"] != "project_edit"), "{sent:?}");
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

fn toggled(id: &str, cx: &mut VisualTestContext) -> bool {
    node(id, cx)["aria"]["toggled"] == "True"
}

/// The gear: "Ask each time" by default; "Skip in this project" sends the
/// person's edit. An older server that refuses it leaves "Ask each time",
/// and says why.
#[gpui_kit::test]
fn the_gear_skips_reviews_and_a_refusal_keeps_ask(cx: &mut TestAppContext) {
    let scratch = Scratch::new("reviews-gear");
    let (_workspace, mut cx, relay) = opened(cx, &scratch, view("p1", "o1", vec![]), "settings");
    redraw_until(&mut cx, |cx| drawn(cx, "project-setting-reviews-ask"));
    assert!(toggled("project-setting-reviews-ask", &mut cx));
    assert!(!toggled("project-setting-reviews-skip", &mut cx));
    click(&mut cx, "project-setting-reviews-skip");
    let sent = next_of(&mut cx, &relay, "project_edit");
    assert_eq!(sent["edit"], json!({"do": "reviews", "reviews": "skip"}));
    relay
        .send(&json!({"type": "error", "id": sent["id"],
            "message": "edit's do is not a change of a project"}))
        .unwrap();
    redraw_until(&mut cx, |cx| drawn(cx, "project-settings-refused"));
    assert!(toggled("project-setting-reviews-ask", &mut cx));
}

/// The gear, once skipping: back to asking from the next question on.
#[gpui_kit::test]
fn the_gear_asks_again(cx: &mut TestAppContext) {
    let scratch = Scratch::new("reviews-gear-ask");
    let mut shown = view("p1", "o1", vec![]);
    shown.record.reviews = Reviews::Skip;
    let (_workspace, mut cx, relay) = opened(cx, &scratch, shown, "settings");
    redraw_until(&mut cx, |cx| drawn(cx, "project-setting-reviews-skip"));
    assert!(toggled("project-setting-reviews-skip", &mut cx));
    click(&mut cx, "project-setting-reviews-skip");
    no_edit(&mut cx, &relay);
    click(&mut cx, "project-setting-reviews-ask");
    assert_eq!(
        edit(&mut cx, &relay),
        json!({"do": "reviews", "reviews": "ask"})
    );
}

fn skipped(n: usize, thread: &str, name: &str) -> SkippedReview {
    SkippedReview {
        thread: thread.into(),
        name: name.into(),
        dialog: format!("d{n}"),
        at: projects::now_ms() - 60_000,
        risk: "high; 5 changed file(s), 770 changed line(s).".into(),
        target: "sha256:7d38".into(),
    }
}

/// One quiet line in the Threads tab says how many were skipped; it opens
/// a small list (thread, when, risk) with "Ask again from now on".
#[gpui_kit::test]
fn skipped_reviews_are_a_quiet_line_that_opens_a_list(cx: &mut TestAppContext) {
    let scratch = Scratch::new("reviews-line");
    let mut build = thread("t1", RunView::Idle, 5);
    build.name = "Build".into();
    let mut shown = view("p1", "o1", vec![build]);
    shown.record.reviews = Reviews::Skip;
    shown.record.skipped = vec![
        skipped(1, "t1", "Old name"),
        skipped(2, "t1", "Build"),
        skipped(3, "o1", "p1"),
    ];
    let (_workspace, mut cx, relay) = opened(cx, &scratch, shown, "threads");
    redraw_until(&mut cx, |cx| drawn(cx, "project-reviews-skipped"));
    assert_eq!(
        node("project-reviews-skipped", &mut cx)["aria"]["label"],
        "3 code reviews skipped"
    );
    assert!(!drawn(&mut cx, "project-reviews-skipped-0"), "folded");
    click(&mut cx, "project-reviews-skipped");
    redraw_until(&mut cx, |cx| drawn(cx, "project-reviews-skipped-2"));
    // The newest first: the thread by its name now, when, and the risk.
    let newest = node("project-reviews-skipped-0", &mut cx)["aria"]["label"].to_string();
    assert!(
        newest.contains("p1 · 1m ago"),
        "the orchestrator's: {newest}"
    );
    let oldest = node("project-reviews-skipped-2", &mut cx)["aria"]["label"].to_string();
    assert!(oldest.contains("Build · 1m ago"), "renamed since: {oldest}");
    assert!(
        oldest.contains("high; 5 changed file(s), 770 changed line(s)."),
        "{oldest}"
    );
    click(&mut cx, "project-reviews-ask-again");
    assert_eq!(
        edit(&mut cx, &relay),
        json!({"do": "reviews", "reviews": "ask"})
    );
}

/// Nothing skipped: no line.
#[gpui_kit::test]
fn no_line_while_nothing_was_skipped(cx: &mut TestAppContext) {
    let scratch = Scratch::new("reviews-none");
    let (_workspace, mut cx, _relay) = opened(
        cx,
        &scratch,
        view("p1", "o1", vec![thread("t1", RunView::Idle, 5)]),
        "threads",
    );
    redraw_until(&mut cx, |cx| drawn(cx, "project-threads"));
    assert!(!drawn(&mut cx, "project-reviews-skipped"));
}

/// The card of a review question under its thread: the provider's three
/// choices, word for word and in order, then our control, which does
/// something only with the skipping choice. Submit then sends the skip and
/// sets the project.
#[gpui_kit::test]
fn the_control_sets_the_project_only_with_the_skip(cx: &mut TestAppContext) {
    let scratch = Scratch::new("reviews-control");
    let mut build = thread("t1", RunView::Busy, 5);
    build.questions = vec![review("r1")];
    let (workspace, mut cx, relay) = panel_with(cx, &scratch, vec![build], vec![]);
    redraw_until(&mut cx, |cx| drawn(cx, "project-thread-t1-answer-2"));
    for (n, option) in OPTIONS.iter().enumerate() {
        assert_eq!(
            node(&format!("project-thread-t1-answer-{n}"), &mut cx)["aria"]["label"],
            *option
        );
    }
    let control = "project-thread-t1-skip-project";
    scroll_to_end(&workspace, &mut cx);
    assert!(drawn(&mut cx, control));
    let below = |cx: &mut VisualTestContext| {
        let control = cx.debug_bounds(control).unwrap();
        // The choices scroll in their own bounds.
        let last = cx.debug_bounds("project-thread-t1-choices").unwrap();
        control.top() >= last.bottom()
    };
    assert!(below(&mut cx), "below the three choices");
    // Off until the skip is chosen: a click does nothing.
    click(&mut cx, control);
    assert!(!toggled(control, &mut cx));
    click(&mut cx, "project-thread-t1-answer-0");
    click(&mut cx, control);
    assert!(!toggled(control, &mut cx));
    click(&mut cx, "project-thread-t1-answer-1");
    click(&mut cx, control);
    assert!(toggled(control, &mut cx));
    click(&mut cx, "project-thread-t1-more");
    scroll_to_end(&workspace, &mut cx);
    click(&mut cx, "project-thread-t1-submit");
    let answer = next_of(&mut cx, &relay, "project_answer");
    assert_eq!(
        (answer["dialog"].clone(), answer["value"].clone()),
        (json!("r1"), json!(OPTIONS[1]))
    );
    assert_eq!(
        edit(&mut cx, &relay),
        json!({"do": "reviews", "reviews": "skip"})
    );
}

/// With the control on and then another choice, only that choice goes.
#[gpui_kit::test]
fn another_choice_gives_nothing_more(cx: &mut TestAppContext) {
    let scratch = Scratch::new("reviews-other");
    let mut build = thread("t1", RunView::Busy, 5);
    build.questions = vec![review("r1")];
    let (workspace, mut cx, relay) = panel_with(cx, &scratch, vec![build], vec![]);
    redraw_until(&mut cx, |cx| drawn(cx, "project-thread-t1-answer-2"));
    scroll_to_end(&workspace, &mut cx);
    click(&mut cx, "project-thread-t1-answer-0");
    click(&mut cx, "project-thread-t1-answer-1");
    assert!(toggled("project-thread-t1-answer-1", &mut cx));
    click(&mut cx, "project-thread-t1-skip-project");
    assert!(toggled("project-thread-t1-skip-project", &mut cx));
    click(&mut cx, "project-thread-t1-answer-0");
    assert!(
        !toggled("project-thread-t1-skip-project", &mut cx),
        "off with another choice"
    );
    click(&mut cx, "project-thread-t1-more");
    scroll_to_end(&workspace, &mut cx);
    click(&mut cx, "project-thread-t1-submit");
    let answer = next_of(&mut cx, &relay, "project_answer");
    assert_eq!(answer["value"], OPTIONS[0]);
    no_edit(&mut cx, &relay);
}

/// An ordinary question, and the review question of a thread on another
/// machine, have no control: the person decides here for this machine.
#[gpui_kit::test]
fn other_questions_have_no_control(cx: &mut TestAppContext) {
    let scratch = Scratch::new("reviews-none-control");
    let mut colors = thread("t2", RunView::Busy, 4);
    colors.questions = vec![QuestionView {
        dialog: "c1".into(),
        text: "Which color?".into(),
        method: Some("select".into()),
        options: vec!["Skip this time".into(), "Blue".into()],
        ..Default::default()
    }];
    let mut away = thread("t3", RunView::Busy, 3);
    away.machine = "ssh://box".into();
    away.questions = vec![review("r3")];
    let (_workspace, mut cx, _relay) = panel_at(cx, &scratch, vec![colors, away]);
    redraw_until(&mut cx, |cx| {
        drawn(cx, "project-thread-t2-answer-1") && drawn(cx, "project-thread-t3-answer-2")
    });
    assert!(!drawn(&mut cx, "project-thread-t2-skip-project"));
    assert!(!drawn(&mut cx, "project-thread-t3-skip-project"));
}

fn panel_at(
    cx: &mut TestAppContext,
    scratch: &Scratch,
    threads: Vec<pi_rpc::remote::relay::projects::ThreadView>,
) -> (Entity<Workspace>, VisualTestContext, Connection) {
    super::projects::tests::panel_at(cx, scratch, threads, vec![], 0.8)
}

/// The orchestrator's chat, `o1`, hears `request` from its agent.
fn asks(workspace: &Entity<Workspace>, request: UiRequest, cx: &mut VisualTestContext) {
    cx.update(|window, cx| {
        let agent = workspace
            .read(cx)
            .panes
            .values()
            .find_map(|pane| {
                let agent = pane.session.as_ref()?;
                (agent.read(cx).served() == Some("o1")).then(|| agent.clone())
            })
            .expect("the orchestrator's tab");
        agent.update(cx, |agent, cx| {
            agent.handle_batch(vec![Incoming::Ui(request)], window, cx)
        });
    });
    redraw_until(cx, |_| true);
}

/// Its server says dialog `id` was answered.
fn resolved(workspace: &Entity<Workspace>, id: &str, cx: &mut VisualTestContext) {
    cx.update(|window, cx| {
        let agent = workspace
            .read(cx)
            .panes
            .values()
            .find_map(|pane| {
                let agent = pane.session.as_ref()?;
                (agent.read(cx).served() == Some("o1")).then(|| agent.clone())
            })
            .unwrap();
        let event = json!({"type": pi_rpc::remote::RESOLVED, "id": id});
        agent.update(cx, |agent, cx| {
            agent.handle_batch(vec![Incoming::Event(event)], window, cx)
        });
    });
    redraw_until(cx, |_| true);
}

/// Turns the wheel over `selector`, to its end.
fn wheel(cx: &mut VisualTestContext, selector: &str) {
    let over = cx
        .debug_bounds(super::projects::tests::sel(selector.into()))
        .unwrap()
        .center();
    cx.simulate_event(gpui_kit::ScrollEvent {
        position: over,
        delta: gpui_kit::ScrollDelta::Pixels(gpui_kit::point(
            gpui_kit::px(0.),
            gpui_kit::px(-2000.),
        )),
        ..Default::default()
    });
    redraw_until(cx, |_| true);
}

/// The person picks `option` of the front question of `o1`'s chat, as a
/// click on its row does.
fn chooses(workspace: &Entity<Workspace>, option: &str, cx: &mut VisualTestContext) {
    cx.update(|window, cx| {
        let agent = workspace
            .read(cx)
            .panes
            .values()
            .find_map(|pane| {
                let agent = pane.session.as_ref()?;
                (agent.read(cx).served() == Some("o1")).then(|| agent.clone())
            })
            .unwrap();
        let answer = pi_rpc::UiAnswer::Value(option.into());
        agent.update(cx, |agent, cx| agent.answer_dialog(answer, window, cx));
    });
    redraw_until(cx, |_| true);
}

fn select(id: &str, title: &str, options: &[&str]) -> UiRequest {
    UiRequest {
        id: id.into(),
        timeout: None,
        method: UiMethod::Select {
            title: title.into(),
            options: options.iter().map(|o| o.to_string()).collect(),
        },
    }
}

fn wait(cx: &mut VisualTestContext, ms: u64) {
    cx.executor().advance_clock(Duration::from_millis(ms));
    redraw_until(cx, |_| true);
}

/// With "skip", the review question its server answers doesn't show in the
/// chat while that answer comes (up to 2 s); one that isn't answered by
/// then shows as any other. An ordinary question never waits.
#[gpui_kit::test]
fn a_skipped_review_does_not_show_and_an_unanswered_one_shows_after_two_seconds(
    cx: &mut TestAppContext,
) {
    let scratch = Scratch::new("reviews-held");
    let mut shown = view("p1", "o1", vec![]);
    shown.record.reviews = Reviews::Skip;
    let (workspace, mut cx, _relay) = opened(cx, &scratch, shown, "threads");
    asks(&workspace, select("r1", TITLE, &OPTIONS), &mut cx);
    assert!(!drawn(&mut cx, "extension-dialog"));
    wait(&mut cx, 1_500);
    assert!(!drawn(&mut cx, "extension-dialog"));
    resolved(&workspace, "r1", &mut cx);
    wait(&mut cx, 1_000);
    assert!(!drawn(&mut cx, "extension-dialog"), "answered: never shown");
    // Not answered in time: it shows.
    asks(&workspace, select("r2", TITLE, &OPTIONS), &mut cx);
    wait(&mut cx, 2_100);
    assert!(drawn(&mut cx, "extension-dialog"), "fails open");
    resolved(&workspace, "r2", &mut cx);
    redraw_until(&mut cx, |cx| !drawn(cx, "extension-dialog"));
    // An ordinary question shows at once.
    asks(
        &workspace,
        select("c1", "Which color?", &["Red", "Blue"]),
        &mut cx,
    );
    assert!(drawn(&mut cx, "extension-dialog"));
}

/// While the project asks, or its state isn't known, a review question
/// shows at once.
#[gpui_kit::test]
fn a_review_shows_at_once_while_the_project_asks(cx: &mut TestAppContext) {
    let scratch = Scratch::new("reviews-at-once");
    let (workspace, mut cx, _relay) = opened(cx, &scratch, view("p1", "o1", vec![]), "threads");
    asks(&workspace, select("r1", TITLE, &OPTIONS), &mut cx);
    assert!(drawn(&mut cx, "extension-dialog"));
}

/// In the orchestrator's chat: the same control under the three choices;
/// with it on, choosing the skip sets the project, and another choice
/// doesn't.
#[gpui_kit::test]
fn the_chats_card_sets_the_project_only_with_the_skip(cx: &mut TestAppContext) {
    let scratch = Scratch::new("reviews-chat");
    let (workspace, mut cx, relay) = opened(cx, &scratch, view("p1", "o1", vec![]), "threads");
    asks(&workspace, select("r1", TITLE, &OPTIONS), &mut cx);
    redraw_until(&mut cx, |cx| drawn(cx, "dialog-skip-project"));
    let control = cx.debug_bounds("dialog-skip-project").unwrap();
    let last = cx.debug_bounds("dialog-option-2").unwrap();
    assert!(control.top() >= last.bottom(), "below the three choices");
    wheel(&mut cx, "extension-dialog");
    click(&mut cx, "dialog-skip-project");
    assert!(
        toggled("dialog-skip-project", &mut cx),
        "on, with the skip chosen"
    );
    chooses(&workspace, OPTIONS[0], &mut cx);
    no_edit(&mut cx, &relay);
    asks(&workspace, select("r2", TITLE, &OPTIONS), &mut cx);
    redraw_until(&mut cx, |cx| drawn(cx, "dialog-skip-project"));
    assert!(
        !toggled("dialog-skip-project", &mut cx),
        "off for a new question"
    );
    wheel(&mut cx, "extension-dialog");
    click(&mut cx, "dialog-skip-project");
    chooses(&workspace, OPTIONS[1], &mut cx);
    assert_eq!(
        edit(&mut cx, &relay),
        json!({"do": "reviews", "reviews": "skip"})
    );
}
