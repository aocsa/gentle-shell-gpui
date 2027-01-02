//! A project's orchestrator and threads list in Projects and in its
//! panel, never among the workspace's sessions, nor in what is derived from
//! that list (its count, the rail, the keyboard's steps, Search tabs, the
//! Command center). Known by their sessions, from the start. Their tabs
//! are let go by a bounded rule, never with something unsent in them.

use super::super::command_center::tests::saved_agent;
use super::super::{
    CloseTab, PaneTree, SavedTab, SessionKey, Space, TabLayout, TabState, Workspace,
};
use super::machines::launcher_tests::redraw_until;
use super::projects::tests::{
    Scratch, attach, click, drain, drawn, next_of, projects_hello, serve_list, served_tabs,
    summary, thread, view, window,
};
use crate::features::projects;
use crate::features::session::{InertTestBackend, SessionView};
use gentle_core::remote_machines::THIS_MACHINE;
use gpui_kit::{AppContext as _, Entity, TestAppContext, VisualTestContext};
use pi_rpc::remote::Connection;
use pi_rpc::remote::relay::projects::{ProjectSummary, ProjectView, RunView, project_answer};
use pi_rpc::remote::relay::{self as wire, SessionInfo};
use serde_json::{Value, json};

/// The threads of `p1`.
const THREADS: [&str; 6] = ["t1", "t2", "t3", "t4", "t5", "t6"];

/// Project `p1`: orchestrator `o1`, threads `t1` to `t6`.
fn shop() -> (ProjectSummary, ProjectView) {
    let summary = ProjectSummary {
        sessions: THREADS.iter().map(|t| t.to_string()).collect(),
        ..summary("p1", "Shop", "o1", 10, 0)
    };
    let now = projects::now_ms();
    let threads = (THREADS.iter().enumerate())
        .map(|(at, t)| thread(t, RunView::Idle, now - 6000 + at as i64 * 1000))
        .collect();
    (summary, view("p1", "o1", threads))
}

/// The chat of the open tab that follows `session`.
fn agent_of(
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

/// Starts no agent in the tabs opened from now on: a computer with no
/// Gentle Shell (CI) fails the start, which disables the composer.
fn no_agent(cx: &mut TestAppContext) {
    cx.update(|cx| cx.set_global(InertTestBackend(Default::default())));
}

/// Types `text` into the composer of `session`'s chat, as a person does.
fn type_into(workspace: &Entity<Workspace>, session: &str, text: &str, cx: &mut VisualTestContext) {
    let agent = agent_of(workspace, session, cx).unwrap();
    cx.update(|_, cx| agent.update(cx, |view, cx| view.enable_test_composer(cx)));
    cx.run_until_parked();
    cx.update(|window, cx| {
        let target = agent.read(cx).keyboard_target(cx);
        window.focus(&target, cx);
    });
    cx.simulate_input(text);
    redraw_until(cx, |_| true);
}

fn composer_text(agent: &Entity<SessionView>, cx: &mut VisualTestContext) -> String {
    cx.update(|_, cx| agent.read(cx).composer().read(cx).value().to_string())
}

fn sorted(mut sessions: Vec<String>) -> Vec<String> {
    sessions.sort();
    sessions
}

/// The sessions workspace `space` lists, in their order.
fn listed(workspace: &Entity<Workspace>, space: usize, cx: &mut VisualTestContext) -> Vec<String> {
    workspace.read_with(cx, |ws, cx| {
        ws.accordion_tabs(space, cx)
            .iter()
            .map(|tab| session_of(ws, space, tab.index, cx))
            .collect()
    })
}

/// The session tab `index` of workspace `space` follows, built or not.
fn session_of(ws: &Workspace, space: usize, index: usize, cx: &gpui_kit::App) -> String {
    let tab = &ws.spaces[space].tabs[index];
    match &tab.state {
        TabState::Unbuilt(saved) => saved.layout.leaves()[0].served.clone(),
        TabState::Built { focused, .. } => ws
            .panes
            .get(focused)
            .and_then(|pane| Some(pane.session.as_ref()?.read(cx).served()?.to_string())),
    }
    .unwrap_or_default()
}

/// The session a Command center entry opens.
fn session_of_key(ws: &Workspace, key: &SessionKey, cx: &gpui_kit::App) -> String {
    match key {
        SessionKey::Pane(pane) => ws
            .panes
            .get(pane)
            .and_then(|pane| Some(pane.session.as_ref()?.read(cx).served()?.to_string()))
            .unwrap_or_default(),
        SessionKey::Saved { tab, .. } => ws
            .spaces
            .iter()
            .enumerate()
            .find_map(|(space, s)| {
                let index = s.tabs.iter().position(|t| t.id == *tab)?;
                Some(session_of(ws, space, index, cx))
            })
            .unwrap_or_default(),
        SessionKey::Detached { session, .. } => session.clone(),
    }
}

/// What the workspace row of `space` says: its count, and whether it looks
/// chosen.
fn row(workspace: &Entity<Workspace>, space: usize, cx: &mut VisualTestContext) -> (usize, bool) {
    workspace.read_with(cx, |ws, cx| {
        let entry = ws
            .sidebar_spaces(cx)
            .into_iter()
            .find(|entry| entry.index == space)
            .unwrap();
        (ws.accordion_tab_count(space, cx), entry.current)
    })
}

fn open(workspace: &Entity<Workspace>, session: &str, cx: &mut VisualTestContext) {
    let session = session.to_string();
    cx.update(|window, cx| {
        workspace.update(cx, |ws, cx| {
            ws.open_project_session(session.clone(), session, window, cx)
        })
    });
    redraw_until(cx, |_| true);
}

/// Whether any message the server got closes one of `sessions`.
fn closed_any(got: &[Value], sessions: &[&str]) -> bool {
    got.iter()
        .any(|m| m["type"] == "close" && sessions.iter().any(|s| m["session"].as_str() == Some(*s)))
}

/// The window with `p1` listed and this computer's server listing its
/// sessions and `plain`.
fn listed_shop(
    cx: &mut TestAppContext,
    scratch: &Scratch,
) -> (Entity<Workspace>, VisualTestContext, Connection) {
    let (workspace, mut cx) = window(cx, scratch, 1280., 1.);
    let relay = attach(&mut cx, &projects_hello());
    let (summary, view) = shop();
    serve_list(&mut cx, &relay, &[summary], &[view]);
    let sessions: Vec<SessionInfo> = (["o1", "plain"].iter().chain(&THREADS))
        .map(|id| SessionInfo::named(*id, *id))
        .collect();
    relay.send(&wire::sessions(&sessions)).unwrap();
    redraw_until(&mut cx, |_| true);
    (workspace, cx, relay)
}

/// A plain agent, the orchestrator and two threads: only the plain agent
/// lists, and counts; the shown thread chooses its project's row, not the
/// workspace's; Search tabs, the Command center and the keyboard leave them
/// out; an orchestrator whose project no longer shows is let go, never
/// stopped.
#[gpui_kit::test]
fn only_the_plain_agent_lists_among_a_project_s_sessions(cx: &mut TestAppContext) {
    let scratch = Scratch::new("apart-list");
    let (workspace, mut cx, relay) = listed_shop(cx, &scratch);
    open(&workspace, "plain", &mut cx);
    assert_eq!(listed(&workspace, 0, &mut cx), ["plain"]);
    assert_eq!(row(&workspace, 0, &mut cx), (1, true));

    open(&workspace, "o1", &mut cx);
    assert_eq!(listed(&workspace, 0, &mut cx), ["plain"]);
    assert_eq!(
        row(&workspace, 0, &mut cx),
        (1, false),
        "the project is chosen"
    );
    assert_eq!(
        workspace.read_with(&cx, |ws, cx| ws.shown_project(cx)),
        Some("p1".into())
    );
    let _ = drain(&mut cx, &relay);
    open(&workspace, "t1", &mut cx);
    open(&workspace, "t2", &mut cx);
    assert_eq!(listed(&workspace, 0, &mut cx), ["plain"]);
    assert_eq!(row(&workspace, 0, &mut cx), (1, false));
    assert_eq!(
        workspace.read_with(&cx, |ws, cx| ws.shown_project(cx)),
        Some("p1".into()),
        "a thread shown chooses its project"
    );
    // The project shown keeps its orchestrator, and the threads stay.
    assert_eq!(
        sorted(served_tabs(&workspace, &mut cx)),
        ["o1", "plain", "t1", "t2"]
    );
    assert!(!closed_any(&drain(&mut cx, &relay), &["o1", "t1"]));

    // Search tabs and the Command center list the plain agent alone.
    let (palette, everything) = workspace.read_with(&cx, |ws, cx| {
        let palette: Vec<String> = ws.palette_tabs(cx).into_iter().map(|t| t.title).collect();
        let (sessions, _) = ws.all_sessions(cx);
        let everything: Vec<String> = sessions
            .iter()
            .map(|entry| session_of_key(ws, &entry.key, cx))
            .collect();
        (palette, everything)
    });
    assert_eq!(palette.len(), 1, "{palette:?}");
    assert_eq!(everything, ["plain"]);

    // The keyboard steps out of the thread to a listed tab; the
    // orchestrator of a project no longer shown is let go, never stopped.
    cx.update(|window, cx| workspace.update(cx, |ws, cx| ws.step_drawn(true, window, cx)));
    redraw_until(&mut cx, |_| true);
    assert_eq!(
        sorted(served_tabs(&workspace, &mut cx)),
        ["plain", "t1", "t2"]
    );
    assert_eq!(row(&workspace, 0, &mut cx), (1, true));
    assert!(!closed_any(&drain(&mut cx, &relay), &["o1", "t1", "t2"]));
}

/// A workspace holding only a project's sessions counts none and says it
/// has none; closing the one shown lets it go without stopping it.
#[gpui_kit::test]
fn a_workspace_of_project_sessions_only_has_none_listed(cx: &mut TestAppContext) {
    let scratch = Scratch::new("apart-only");
    let (workspace, mut cx, relay) = listed_shop(cx, &scratch);
    open(&workspace, "t1", &mut cx);
    assert_eq!(served_tabs(&workspace, &mut cx), ["t1"]);
    assert!(listed(&workspace, 0, &mut cx).is_empty());
    assert_eq!(row(&workspace, 0, &mut cx), (0, false));
    assert!(cx.debug_bounds("sidebar-tab-0-0").is_none());
    assert!(cx.debug_bounds("sidebar-no-sessions-0").is_some());
    // The rail has no tile for it either.
    cx.update(|_, cx| workspace.update(cx, |ws, cx| ws.toggle_sidebar_compact(cx)));
    redraw_until(&mut cx, |cx| cx.debug_bounds("compact-projects").is_some());
    assert!(cx.debug_bounds("sidebar-tab-0-0").is_none());
    assert_eq!(row(&workspace, 0, &mut cx), (0, false));
    let _ = drain(&mut cx, &relay);
    cx.update(|window, cx| workspace.update(cx, |ws, cx| ws.on_close_tab(&CloseTab, window, cx)));
    redraw_until(&mut cx, |_| true);
    assert!(served_tabs(&workspace, &mut cx).is_empty());
    assert!(!closed_any(&drain(&mut cx, &relay), &["t1"]));
}

/// An unbuilt tab that follows `served`.
fn saved(id: usize, served: &str) -> super::super::Tab {
    let mut tab = saved_agent(id);
    if let TabState::Unbuilt(SavedTab {
        layout: PaneTree::Leaf(pane),
        ..
    }) = &mut tab.state
    {
        pane.served = Some(served.into());
        pane.title = Some(format!("Agent · {served}"));
    }
    tab
}

/// Restored at the next start, before the server listed its projects: the
/// project's sessions stay out of the list from the first frame; the
/// orchestrator of a project not shown is let go, and of threads the four
/// newest; once the list says the project was deleted, its sessions list as
/// ordinary ones.
#[gpui_kit::test]
fn restored_sessions_stay_apart_before_the_list_and_list_once_deleted(cx: &mut TestAppContext) {
    let scratch = Scratch::new("apart-restore");
    let (workspace, mut cx, relay) = listed_shop(cx, &scratch);
    // The next start: nothing heard of the projects yet.
    cx.update(|window, cx| {
        projects::load(Some(scratch.own()), cx);
        workspace.update(cx, |ws, cx| {
            let mut git = Space::new("git".into(), scratch.0.clone());
            git.tabs = vec![saved(20, "o1")];
            git.tabs
                .extend((0..5).map(|at| saved(21 + at, THREADS[at])));
            git.tabs.push(saved(26, "plain"));
            git.active = 6;
            ws.spaces.push(git);
            let _ = window;
            cx.notify();
        })
    });
    assert!(cx.update(|_, cx| projects::get(cx).unwrap().listed().is_none()));
    cx.update(|window, cx| {
        let _ = window.draw(cx);
    });
    assert_eq!(listed(&workspace, 1, &mut cx), ["plain"]);
    assert_eq!(row(&workspace, 1, &mut cx), (1, false));
    redraw_until(&mut cx, |cx| {
        workspace.read_with(cx, |ws, _| ws.spaces[1].tabs.len() == 5)
    });
    let kept: Vec<String> = workspace.read_with(&cx, |ws, cx| {
        (0..ws.spaces[1].tabs.len())
            .map(|i| session_of(ws, 1, i, cx))
            .collect()
    });
    assert_eq!(kept, ["t2", "t3", "t4", "t5", "plain"]);
    assert_eq!(workspace.read_with(&cx, |ws, _| ws.spaces[1].active), 4);

    // The list comes: the project was deleted.
    cx.update(|_, cx| projects::connected(THIS_MACHINE, &projects_hello(), cx));
    let asked = next_of(&mut cx, &relay, "project_list");
    relay
        .send(&json!({"type": "projects", "id": asked["id"], "projects": [], "unreadable": []}))
        .unwrap();
    redraw_until(&mut cx, |cx| listed(&workspace, 1, cx).len() == 5);
    assert_eq!(
        sorted(listed(&workspace, 1, &mut cx)),
        ["plain", "t2", "t3", "t4", "t5"]
    );
    assert_eq!(row(&workspace, 1, &mut cx).0, 5);
}

/// A thread the engine moved away (another machine: a new session) is
/// no longer its project's: its open tab lists as an ordinary one.
#[gpui_kit::test]
fn a_moved_thread_s_old_session_lists_again(cx: &mut TestAppContext) {
    let scratch = Scratch::new("apart-moved");
    let (workspace, mut cx, relay) = listed_shop(cx, &scratch);
    open(&workspace, "plain", &mut cx);
    open(&workspace, "t2", &mut cx);
    assert_eq!(listed(&workspace, 0, &mut cx), ["plain"]);
    let (mut moved, mut now) = shop();
    moved.revision = 2;
    moved.sessions = vec!["t1".into(), "t2-box".into()];
    now.revision = 2;
    now.threads[1].session = "t2-box".into();
    now.threads[1].machine = "box".into();
    relay
        .send(&json!({"type": "projects_changed", "project": "p1", "revision": 2}))
        .unwrap();
    let asked = next_of(&mut cx, &relay, "project_list");
    relay
        .send(
            &json!({"type": "projects", "id": asked["id"], "projects": [moved], "unreadable": []}),
        )
        .unwrap();
    let get = next_of(&mut cx, &relay, "project_get");
    relay
        .send(&project_answer(get["id"].as_str().unwrap(), &now))
        .unwrap();
    redraw_until(&mut cx, |cx| listed(&workspace, 0, cx).len() == 2);
    let mut shown = listed(&workspace, 0, &mut cx);
    shown.sort();
    assert_eq!(shown, ["plain", "t2"]);
}

/// Taken off Projects, an orchestrator is an ordinary session again: its
/// tab lists, counts, and is its workspace's choice.
#[gpui_kit::test]
fn an_orchestrator_taken_off_projects_lists_again(cx: &mut TestAppContext) {
    let scratch = Scratch::new("apart-off");
    let (workspace, mut cx, _relay) = listed_shop(cx, &scratch);
    open(&workspace, "o1", &mut cx);
    assert!(listed(&workspace, 0, &mut cx).is_empty());
    cx.update(|_, cx| projects::change_own(cx, |own| own.set_removed("p1", true)));
    redraw_until(&mut cx, |cx| listed(&workspace, 0, cx) == ["o1"]);
    assert_eq!(row(&workspace, 0, &mut cx), (1, true));
}

/// Words typed in the orchestrator and not sent are there after a thread was
/// opened and the project's row brought it back: the same chat, not one
/// loaded again, so it also shows where it was scrolled.
#[gpui_kit::test]
fn a_draft_in_the_orchestrator_is_there_after_a_thread(cx: &mut TestAppContext) {
    let scratch = Scratch::new("apart-draft");
    no_agent(cx);
    let (workspace, mut cx, _relay) = listed_shop(cx, &scratch);
    open(&workspace, "o1", &mut cx);
    type_into(&workspace, "o1", "half a thought", &mut cx);
    let before = agent_of(&workspace, "o1", &mut cx).unwrap();
    open(&workspace, "t1", &mut cx);
    click(&mut cx, "project-row-p1");
    redraw_until(&mut cx, |_| true);
    let after = agent_of(&workspace, "o1", &mut cx).unwrap();
    assert_eq!(after.entity_id(), before.entity_id(), "the same chat");
    assert_eq!(composer_text(&after, &mut cx), "half a thought");
}

/// A project's tab holding words not sent is never let go, whatever shows;
/// once they are gone it is, by the rule.
#[gpui_kit::test]
fn unsent_words_keep_a_project_tab(cx: &mut TestAppContext) {
    let scratch = Scratch::new("apart-unsent");
    no_agent(cx);
    let (workspace, mut cx, relay) = listed_shop(cx, &scratch);
    open(&workspace, "o1", &mut cx);
    type_into(&workspace, "o1", "not yet", &mut cx);
    open(&workspace, "plain", &mut cx);
    redraw_until(&mut cx, |_| true);
    let kept = agent_of(&workspace, "o1", &mut cx).expect("kept with its draft");
    assert_eq!(composer_text(&kept, &mut cx), "not yet");
    cx.update(|window, cx| {
        let composer = kept.read(cx).composer();
        composer.update(cx, |state, cx| state.set_value("", window, cx));
    });
    redraw_until(&mut cx, |cx| agent_of(&workspace, "o1", cx).is_none());
    assert!(!closed_any(&drain(&mut cx, &relay), &["o1"]));
}

/// Of threads, a workspace keeps the four last shown, by when they were
/// shown and not by where their tabs sit.
#[gpui_kit::test]
fn a_workspace_keeps_its_four_last_shown_threads(cx: &mut TestAppContext) {
    let scratch = Scratch::new("apart-four");
    let (workspace, mut cx, relay) = listed_shop(cx, &scratch);
    for thread in &THREADS[..5] {
        open(&workspace, thread, &mut cx);
    }
    redraw_until(&mut cx, |_| true);
    assert_eq!(
        sorted(served_tabs(&workspace, &mut cx)),
        ["t2", "t3", "t4", "t5"]
    );
    // t2 shown again is newer than t3, whose tab sits after it.
    open(&workspace, "t2", &mut cx);
    open(&workspace, "t6", &mut cx);
    redraw_until(&mut cx, |_| true);
    assert_eq!(
        sorted(served_tabs(&workspace, &mut cx)),
        ["t2", "t4", "t5", "t6"]
    );
    assert!(!closed_any(&drain(&mut cx, &relay), &THREADS));
}

/// With horizontal tabs there is no Projects section and the strip shows a
/// project's tabs: they count, list in Search tabs and the Command center,
/// and stay open, as before.
#[gpui_kit::test]
fn with_horizontal_tabs_project_tabs_count_as_before(cx: &mut TestAppContext) {
    let scratch = Scratch::new("apart-horizontal");
    let (workspace, mut cx, _relay) = listed_shop(cx, &scratch);
    cx.update(|_, cx| workspace.update(cx, |ws, cx| ws.set_tab_layout(TabLayout::Horizontal, cx)));
    open(&workspace, "o1", &mut cx);
    open(&workspace, "t1", &mut cx);
    open(&workspace, "plain", &mut cx);
    redraw_until(&mut cx, |_| true);
    assert_eq!(
        sorted(served_tabs(&workspace, &mut cx)),
        ["o1", "plain", "t1"]
    );
    let (count, palette, everything) = workspace.read_with(&cx, |ws, cx| {
        let count = ws.sidebar_spaces(cx)[0].tabs;
        let palette = ws.palette_tabs(cx).len();
        let (sessions, _) = ws.all_sessions(cx);
        let everything: Vec<String> = sessions
            .iter()
            .map(|entry| session_of_key(ws, &entry.key, cx))
            .collect();
        (count, palette, everything)
    });
    assert_eq!(count, 3);
    assert_eq!(palette, 3);
    assert!(
        ["o1", "t1", "t2"]
            .iter()
            .all(|s| everything.iter().any(|e| e == s)),
        "{everything:?}"
    );
}

/// A file opened from the panel while the orchestrator shows gets a tab of
/// its own: the orchestrator never joins the workspace's tabs with it, in
/// the sidebar or in the rail.
#[gpui_kit::test]
fn a_file_from_the_panel_keeps_the_orchestrator_apart(cx: &mut TestAppContext) {
    let scratch = Scratch::new("apart-file");
    let notes = scratch.0.join("notes.md");
    std::fs::write(&notes, "# Notes").unwrap();
    let (workspace, mut cx) = window(cx, &scratch, 1280., 1.);
    // An inert file pane.
    cx.update(|_, cx| {
        use crate::shared::pane::{PaneFactories, PaneItem};
        cx.set_global(PaneFactories {
            file: Some(std::rc::Rc::new(move |_, _, cx| PaneItem {
                kind: super::super::PaneKind::File,
                view: cx.new(|_| super::super::Invisible).into(),
                focus: cx.focus_handle(),
                title: std::rc::Rc::new(|_| "notes.md".into()),
                unsaved: Some(std::rc::Rc::new(|_| false)),
            })),
            ..PaneFactories::get(cx)
        })
    });
    let relay = attach(&mut cx, &projects_hello());
    let (summary, mut view) = shop();
    view.record.files = vec![gentle_core::projects::model::ProjectFile {
        machine: "local".into(),
        path: notes.to_string_lossy().into_owned(),
    }];
    serve_list(&mut cx, &relay, &[summary], &[view]);
    open(&workspace, "o1", &mut cx);
    click(&mut cx, "project-tab-context");
    click(&mut cx, "project-file-0-open");
    redraw_until(&mut cx, |cx| {
        workspace.read_with(cx, |ws, _| {
            (ws.panes.values()).any(|pane| pane.path.as_ref() == Some(&notes))
        })
    });
    let orchestrator_listed = |cx: &mut VisualTestContext| {
        workspace.read_with(cx, |ws, cx| {
            (ws.spaces[0].tabs.iter())
                .filter(|tab| ws.tab_listed(tab, cx))
                .flat_map(|tab| tab.leaves())
                .any(|pane| ws.pane_server_session(pane, cx).as_deref() == Some("o1"))
        })
    };
    assert!(!orchestrator_listed(&mut cx));
    assert_eq!(listed(&workspace, 0, &mut cx), [""], "the file's own tab");
    // The rail has the file's tile alone.
    cx.update(|_, cx| workspace.update(cx, |ws, cx| ws.toggle_sidebar_compact(cx)));
    redraw_until(&mut cx, |cx| cx.debug_bounds("compact-projects").is_some());
    assert!(!orchestrator_listed(&mut cx));
    let tiles = (0..3).filter(|n| drawn(&mut cx, &format!("sidebar-tab-0-{n}")));
    assert_eq!(tiles.count(), 1);
}
