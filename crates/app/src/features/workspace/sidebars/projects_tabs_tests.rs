//! The Project panel's Context, Machines, settings and custom views, and the
//! Threads tab's artifacts, and threads on other machines, driven through
//! their element ids.

use std::time::Duration;

use super::machines::launcher_tests::redraw_until;
use super::projects::tests::{
    Scratch, attach, click, drain, drawn, id, next_of, projects_hello, serve_list, summary, thread,
    view, window,
};
use crate::features::projects;
use crate::features::remote::{self, SavedMachine};
use gentle_core::projects::model::{Place, ProjectFile, View};
use gentle_core::remote_machines::SshAddress;
use gpui_kit::{AppContext as _, Entity, TestAppContext, VisualTestContext};
use pi_rpc::remote::relay::projects::{ArtifactView, ProjectView, RunView};
use pi_rpc::remote::{Connection, plain};
use serde_json::{Value, json};

use super::super::{Overlay, Workspace};

fn local(path: &str) -> ProjectFile {
    ProjectFile {
        machine: "local".into(),
        path: path.into(),
    }
}

fn artifact(path: &str, kind: &str, version: &str) -> ArtifactView {
    ArtifactView {
        id: path.into(),
        machine: "local".into(),
        name: path.rsplit('/').next().unwrap().into(),
        kind: kind.into(),
        added: projects::now_ms() - 60_000,
        version: Some(version.into()),
        ..Default::default()
    }
}

/// Project `p1` (orchestrator `o1`) as `view` says it, its chat open and
/// its panel on `tab`; the server's end.
fn opened(
    cx: &mut TestAppContext,
    scratch: &Scratch,
    view: ProjectView,
    tab: &str,
) -> (Entity<Workspace>, VisualTestContext, Connection) {
    let (workspace, mut cx) = window(cx, scratch, 1280., 1.);
    let relay = attach(&mut cx, &projects_hello());
    let list = [summary("p1", "Shop", "o1", 10, 0)];
    serve_list(&mut cx, &relay, &list, &[view]);
    click(&mut cx, "project-row-p1");
    redraw_until(&mut cx, |cx| drawn(cx, "project-panel"));
    click(&mut cx, &format!("project-tab-{tab}"));
    (workspace, cx, relay)
}

/// The next `project_edit`'s edit.
fn edit(cx: &mut VisualTestContext, relay: &Connection) -> Value {
    next_of(cx, relay, "project_edit")["edit"].clone()
}

/// Shows custom view `view` of `p1`, as its tab does.
fn show_view(cx: &mut VisualTestContext, view: &str) {
    assert!(drawn(cx, &format!("project-tab-{view}")));
    cx.update(|_, cx| projects::change_own(cx, |own| own.show_view("p1", view)));
    redraw_until(cx, |_| true);
}

/// Types `text` into the field `selector`, at its end.
fn type_into(cx: &mut VisualTestContext, selector: &str, text: &str) {
    click(cx, selector);
    cx.simulate_keystrokes(if cfg!(target_os = "macos") {
        "cmd-end"
    } else {
        "ctrl-end"
    });
    cx.simulate_input(text);
}

/// Instructions, counted against their limit, saved with Save or a
/// moment after the last key.
#[gpui_kit::test]
fn instructions_are_counted_and_saved(cx: &mut TestAppContext) {
    let scratch = Scratch::new("instructions");
    let mut shown = view("p1", "o1", vec![]);
    shown.record.instructions = "Ship inline comments".into();
    let (_workspace, mut cx, relay) = opened(cx, &scratch, shown, "context");
    redraw_until(&mut cx, |cx| drawn(cx, "project-instructions-count"));
    type_into(&mut cx, "project-instructions", " today");
    click(&mut cx, "project-instructions-save");
    let saved = next_of(&mut cx, &relay, "project_edit");
    assert_eq!(
        saved["edit"],
        json!({"do": "instructions", "text": "Ship inline comments today"})
    );
    relay
        .send(&json!({"type": "project_edited", "id": saved["id"], "revision": 2}))
        .unwrap();
    redraw_until(&mut cx, |_| true);
    // A moment after the last key, without Save.
    type_into(&mut cx, "project-instructions", "!");
    std::thread::sleep(Duration::from_millis(900));
    cx.executor().advance_clock(Duration::from_millis(900));
    assert_eq!(
        edit(&mut cx, &relay),
        json!({"do": "instructions", "text": "Ship inline comments today!"})
    );
}

/// An edit of the memory sends what it started from, so an agent's line
/// added meanwhile isn't lost; one that can't be joined says so.
#[gpui_kit::test]
fn the_memory_sends_its_base_and_says_when_it_changed(cx: &mut TestAppContext) {
    let scratch = Scratch::new("memory");
    let mut shown = view("p1", "o1", vec![]);
    shown.record.memory = "- Films are 1080p".into();
    let (_workspace, mut cx, relay) = opened(cx, &scratch, shown, "context");
    type_into(&mut cx, "project-memory", " and 24 fps");
    click(&mut cx, "project-memory-save");
    let request = next_of(&mut cx, &relay, "project_edit");
    assert_eq!(
        request["edit"],
        json!({"do": "memory", "memory": "- Films are 1080p and 24 fps", "was": "- Films are 1080p"})
    );
    relay
        .send(&json!({"type": "error", "id": request["id"],
            "message": "projects: the memory changed meanwhile"}))
        .unwrap();
    redraw_until(&mut cx, |cx| drawn(cx, "project-memory-changed"));
}

const FILMS: &str = "- Films are 1080p";
const SAVED: &str = "- Films are 1080p and 24 fps";
const AGENT: &str = "\n- The agent's line";

/// Project `p1`, whose memory is `FILMS`, on its Context tab.
fn memory_opened(
    cx: &mut TestAppContext,
    scratch: &Scratch,
) -> (Entity<Workspace>, VisualTestContext, Connection) {
    let mut shown = view("p1", "o1", vec![]);
    shown.record.memory = FILMS.into();
    opened(cx, scratch, shown, "context")
}

/// The server's view of `p1` at `revision`, its memory `memory`, drawn.
fn memory_at(cx: &mut VisualTestContext, relay: &Connection, revision: u64, memory: &str) {
    relay
        .send(&json!({"type": "projects_changed", "project": "p1", "revision": revision}))
        .unwrap();
    let get = next_of(cx, relay, "project_get");
    let mut now = view("p1", "o1", vec![]);
    now.revision = revision;
    now.record.memory = memory.into();
    relay
        .send(&pi_rpc::remote::relay::projects::project_answer(
            id(&get),
            &now,
        ))
        .unwrap();
    redraw_until(cx, |cx| {
        cx.update(|_, cx| {
            projects::get(cx)
                .and_then(|p| p.view("p1"))
                .is_some_and(|v| v.revision == revision)
        })
    });
    redraw_until(cx, |_| true);
}

/// Says `request` was made, at `revision`.
fn edited(relay: &Connection, request: &Value, revision: u64) {
    relay
        .send(&json!({"type": "project_edited", "id": request["id"], "revision": revision}))
        .unwrap();
}

/// A save the server joined with an agent's line: once the view has it,
/// the field shows it, and the next edit starts from it and keeps it.
#[gpui_kit::test]
fn a_saved_memory_joined_with_an_agents_line_keeps_it(cx: &mut TestAppContext) {
    let scratch = Scratch::new("memory-joined");
    let (_workspace, mut cx, relay) = memory_opened(cx, &scratch);
    type_into(&mut cx, "project-memory", " and 24 fps");
    click(&mut cx, "project-memory-save");
    let request = next_of(&mut cx, &relay, "project_edit");
    assert_eq!(request["edit"]["memory"], SAVED);
    edited(&relay, &request, 2);
    memory_at(&mut cx, &relay, 2, &format!("{SAVED}{AGENT}"));
    type_into(&mut cx, "project-memory", "!");
    click(&mut cx, "project-memory-save");
    assert_eq!(
        edit(&mut cx, &relay),
        json!({"do": "memory", "memory": format!("{SAVED}{AGENT}!"),
            "was": format!("{SAVED}{AGENT}")})
    );
}

/// A key typed while a save is under way is saved after it from the text
/// saved, and the agent's line the server joined survives that too.
#[gpui_kit::test]
fn a_key_during_a_save_keeps_the_agents_line(cx: &mut TestAppContext) {
    let scratch = Scratch::new("memory-during");
    let (_workspace, mut cx, relay) = memory_opened(cx, &scratch);
    type_into(&mut cx, "project-memory", " and 24 fps");
    click(&mut cx, "project-memory-save");
    let first = next_of(&mut cx, &relay, "project_edit");
    type_into(&mut cx, "project-memory", "!");
    edited(&relay, &first, 2);
    let second = next_of(&mut cx, &relay, "project_edit");
    assert_eq!(
        second["edit"],
        json!({"do": "memory", "memory": format!("{SAVED}!"), "was": SAVED})
    );
    memory_at(&mut cx, &relay, 2, &format!("{SAVED}{AGENT}"));
    edited(&relay, &second, 3);
    memory_at(&mut cx, &relay, 3, &format!("{SAVED}!{AGENT}"));
    type_into(&mut cx, "project-memory", "?");
    click(&mut cx, "project-memory-save");
    assert_eq!(
        edit(&mut cx, &relay),
        json!({"do": "memory", "memory": format!("{SAVED}!{AGENT}?"),
            "was": format!("{SAVED}!{AGENT}")})
    );
}

/// A view from before the save doesn't put the old text back, nor become
/// the base of the next edit.
#[gpui_kit::test]
fn an_old_view_after_a_save_keeps_the_saved_text(cx: &mut TestAppContext) {
    let scratch = Scratch::new("memory-old");
    let (_workspace, mut cx, relay) = memory_opened(cx, &scratch);
    type_into(&mut cx, "project-memory", " and 24 fps");
    click(&mut cx, "project-memory-save");
    let request = next_of(&mut cx, &relay, "project_edit");
    edited(&relay, &request, 3);
    memory_at(&mut cx, &relay, 2, &format!("{FILMS}{AGENT}"));
    type_into(&mut cx, "project-memory", "!");
    click(&mut cx, "project-memory-save");
    assert_eq!(
        edit(&mut cx, &relay),
        json!({"do": "memory", "memory": format!("{SAVED}!"), "was": SAVED})
    );
}

/// The files, pinned ones first; pin, remove, open, missing ones
/// marked, + adds one picked on this computer, and the sort.
#[gpui_kit::test]
fn files_are_pinned_removed_opened_and_added(cx: &mut TestAppContext) {
    let scratch = Scratch::new("files");
    let notes = scratch.0.join("notes.md");
    std::fs::write(&notes, "# Notes").unwrap();
    let notes = notes.to_string_lossy().into_owned();
    let mut shown = view("p1", "o1", vec![]);
    shown.record.files = vec![local(&notes), local("/gone/plan.md")];
    shown.artifacts = vec![artifact(&notes, "document", "1"), {
        let mut gone = artifact("/gone/plan.md", "document", "1");
        gone.missing = true;
        gone
    }];
    let (workspace, mut cx, relay) = opened(cx, &scratch, shown, "context");
    // An inert file pane, which says what it opened.
    let opens: std::rc::Rc<std::cell::RefCell<Vec<std::path::PathBuf>>> = Default::default();
    let seen = opens.clone();
    cx.update(|_, cx| {
        use crate::shared::pane::{PaneFactories, PaneItem};
        cx.set_global(PaneFactories {
            file: Some(std::rc::Rc::new(move |path, _, cx| {
                seen.borrow_mut().push(path);
                PaneItem {
                    kind: super::super::PaneKind::File,
                    view: cx.new(|_| super::super::Invisible).into(),
                    focus: cx.focus_handle(),
                    title: std::rc::Rc::new(|_| "notes.md".into()),
                    unsaved: Some(std::rc::Rc::new(|_| false)),
                }
            })),
            ..PaneFactories::get(cx)
        })
    });
    redraw_until(&mut cx, |cx| {
        drawn(cx, "project-file-0") && drawn(cx, "project-file-1")
    });
    let missing = (0..2).find(|n| drawn(&mut cx, &format!("project-file-{n}-missing")));
    let there = 1 - missing.expect("the gone one is marked");
    click(&mut cx, &format!("project-file-{there}-pin"));
    assert_eq!(
        edit(&mut cx, &relay),
        json!({"do": "pin", "pin": {"kind": "file", "file": {"machine": "local", "path": notes}},
            "pinned": true})
    );
    click(&mut cx, &format!("project-file-{there}-remove"));
    assert_eq!(
        edit(&mut cx, &relay),
        json!({"do": "remove_file", "file": {"machine": "local", "path": notes}})
    );
    click(&mut cx, &format!("project-file-{there}-open"));
    redraw_until(&mut cx, |_| {
        opens
            .borrow()
            .iter()
            .any(|p| p == std::path::Path::new(&notes))
    });
    // + picks a file of this computer.
    click(&mut cx, "project-files-add");
    redraw_until(&mut cx, |cx| {
        workspace.read_with(cx, |ws, _| {
            matches!(ws.overlay, Some((Overlay::Explorer(_), _)))
        }) && drawn(cx, "explorer-pick")
    });
    click(&mut cx, "explorer-pick");
    let added = edit(&mut cx, &relay);
    assert_eq!(added["do"], "add_files");
    assert_eq!(added["files"][0]["machine"], "local");
    // By name, notes.md comes before plan.md; again, the other way.
    click(&mut cx, "project-files-sort-name");
    redraw_until(&mut cx, |cx| drawn(cx, "project-file-1-missing"));
    click(&mut cx, "project-files-sort-name");
    redraw_until(&mut cx, |cx| drawn(cx, "project-file-0-missing"));
}

/// The Machines tab of a project with a place on another machine lists
/// that machine beside the home; the last one ticked can't be unticked, and
/// the home is ticked again.
#[gpui_kit::test]
fn machines_are_ticked_with_the_home_kept(cx: &mut TestAppContext) {
    let scratch = Scratch::new("machines");
    let (_workspace, mut cx) = window(cx, &scratch, 1280., 1.);
    let relay = attach(&mut cx, &projects_hello());
    let box_machine = SavedMachine::over_ssh(&SshAddress::parse("ssh://me@box").unwrap());
    let (placeholder, _peer) = super::projects::tests::ipc();
    cx.update(|_, cx| {
        remote::serve_machine(
            box_machine.clone(),
            placeholder,
            &plain::hello(),
            vec![],
            cx,
        )
    });
    let list = [summary("p1", "Shop", "o1", 10, 0)];
    let mut shown = view("p1", "o1", vec![]);
    shown.places = vec![Place {
        machine: box_machine.fingerprint.clone(),
        name: box_machine.name.clone(),
        folder: "/srv".into(),
        vms: false,
    }];
    serve_list(&mut cx, &relay, &list, &[shown]);
    click(&mut cx, "project-row-p1");
    click(&mut cx, "project-tab-machines");
    let home = "project-machine-local";
    let other = format!("project-machine-{}", box_machine.fingerprint);
    redraw_until(&mut cx, |cx| drawn(cx, home) && drawn(cx, &other));
    // Only the other is ticked, so it is the last: it stays.
    assert!(drawn(&mut cx, &format!("{other}-last")));
    click(&mut cx, &format!("{other}-tick"));
    click(&mut cx, &format!("{home}-tick"));
    let first = edit(&mut cx, &relay);
    assert_eq!(
        (first["do"].clone(), first["machine"].clone()),
        (json!("place"), json!("local"))
    );
    assert_eq!(first["place"]["folder"], json!("/w"));
    let _ = id;
}

/// A machine paired with this computer can't run threads, and says why.
#[gpui_kit::test]
fn a_paired_machine_says_why_it_cant_be_used(cx: &mut TestAppContext) {
    let scratch = Scratch::new("paired");
    let (_workspace, mut cx) = window(cx, &scratch, 1280., 1.);
    let relay = attach(&mut cx, &projects_hello());
    let paired = SavedMachine {
        name: "phone".into(),
        host: "10.0.0.9".into(),
        port: 7777,
        fingerprint: "ab:cd:ef".into(),
    };
    let (placeholder, _peer) = super::projects::tests::ipc();
    cx.update(|_, cx| {
        remote::serve_machine(paired.clone(), placeholder, &plain::hello(), vec![], cx)
    });
    let mut shown = view("p1", "o1", vec![]);
    shown.places = vec![Place {
        machine: paired.fingerprint.clone(),
        name: paired.name.clone(),
        folder: "/".into(),
        vms: false,
    }];
    serve_list(
        &mut cx,
        &relay,
        &[summary("p1", "Shop", "o1", 10, 0)],
        &[shown],
    );
    click(&mut cx, "project-row-p1");
    click(&mut cx, "project-tab-machines");
    redraw_until(&mut cx, |cx| drawn(cx, "project-machine-ab:cd:ef-why"));
    click(&mut cx, "project-machine-ab:cd:ef-tick");
    assert!(
        drain(&mut cx, &relay)
            .iter()
            .all(|m| m["type"] != "project_edit")
    );
}

/// A ticked machine's folder and Boxery box.
#[gpui_kit::test]
fn a_ticked_machine_shows_its_folder_and_box(cx: &mut TestAppContext) {
    let scratch = Scratch::new("place");
    let mut shown = view("p1", "o1", vec![]);
    shown.places = vec![
        Place {
            machine: "local".into(),
            name: "This machine".into(),
            folder: "/w".into(),
            vms: false,
        },
        Place {
            machine: "ssh://me@box".into(),
            name: "box".into(),
            folder: "/srv".into(),
            vms: false,
        },
    ];
    let (_workspace, mut cx, relay) = opened(cx, &scratch, shown, "machines");
    redraw_until(&mut cx, |cx| drawn(cx, "project-machine-local-folder"));
    click(&mut cx, "project-machine-local-vms");
    let changed = edit(&mut cx, &relay);
    assert_eq!(
        (changed["machine"].clone(), changed["place"]["vms"].clone()),
        (json!("local"), json!(true))
    );
}

/// The gear: follow up on pull requests.
#[gpui_kit::test]
fn the_gear_follows_up_on_pull_requests(cx: &mut TestAppContext) {
    let scratch = Scratch::new("gear");
    let (_workspace, mut cx, relay) = opened(cx, &scratch, view("p1", "o1", vec![]), "settings");
    click(&mut cx, "project-setting-reacts");
    assert_eq!(edit(&mut cx, &relay), json!({"do": "reacts", "on": false}));
}

/// + adds a view; an empty one picks an artifact or asks the agent; a
/// page shows only after a press; rename and remove.
#[gpui_kit::test]
fn custom_views_pick_ask_rename_and_remove(cx: &mut TestAppContext) {
    let scratch = Scratch::new("views");
    let page = scratch.0.join("board.html");
    std::fs::write(&page, "<p>Budget</p>").unwrap();
    let page = page.to_string_lossy().into_owned();
    let mut shown = view("p1", "o1", vec![]);
    shown.views = vec![View {
        id: "0a1b2c3d".into(),
        name: None,
        artifact: None,
    }];
    shown.artifacts = vec![artifact(&page, "widget", "7")];
    let (workspace, mut cx, relay) = opened(cx, &scratch, shown, "threads");
    click(&mut cx, "project-view-add");
    assert_eq!(edit(&mut cx, &relay), json!({"do": "add_view"}));
    show_view(&mut cx, "0a1b2c3d");
    redraw_until(&mut cx, |cx| drawn(cx, "project-view-0a1b2c3d-ask"));
    click(&mut cx, "project-view-0a1b2c3d-ask");
    let asked = workspace.read_with(&cx, |ws, cx| {
        ws.panes.values().find_map(|pane| {
            let agent = pane.session.as_ref()?.read(cx);
            (agent.served() == Some("o1")).then(|| agent.composer().read(cx).value().to_string())
        })
    });
    assert!(
        asked.is_some_and(|text| !text.is_empty()),
        "the request waits in the composer"
    );
    click(&mut cx, "project-view-0a1b2c3d-menu");
    click(&mut cx, "project-view-0a1b2c3d-pick");
    redraw_until(&mut cx, |cx| drawn(cx, "project-artifact-pick-0"));
    click(&mut cx, "project-artifact-pick-0");
    assert_eq!(
        edit(&mut cx, &relay),
        json!({"do": "view", "view": "0a1b2c3d",
            "artifact": {"thing": page, "name": "board.html"}})
    );
    click(&mut cx, "project-view-0a1b2c3d-menu");
    click(&mut cx, "project-view-0a1b2c3d-remove");
    assert_eq!(
        edit(&mut cx, &relay),
        json!({"do": "remove_view", "view": "0a1b2c3d"})
    );
}

/// A page waits for a press, and again once it changed.
#[gpui_kit::test]
fn a_page_in_a_view_waits_for_a_press(cx: &mut TestAppContext) {
    let scratch = Scratch::new("page");
    let page = scratch.0.join("board.html");
    std::fs::write(&page, "<p>Budget</p>").unwrap();
    let page = page.to_string_lossy().into_owned();
    let mut shown = view("p1", "o1", vec![]);
    shown.views = vec![View {
        id: "0a1b2c3d".into(),
        name: Some("Budget".into()),
        artifact: Some(gentle_core::projects::model::ViewArtifact {
            thing: page.clone(),
            name: "board.html".into(),
        }),
    }];
    shown.artifacts = vec![artifact(&page, "widget", "7")];
    let (_workspace, mut cx, relay) = opened(cx, &scratch, shown.clone(), "threads");
    show_view(&mut cx, "0a1b2c3d");
    redraw_until(&mut cx, |cx| drawn(cx, "project-view-0a1b2c3d-open"));
    click(&mut cx, "project-view-0a1b2c3d-open");
    redraw_until(&mut cx, |cx| !drawn(cx, "project-view-0a1b2c3d-open"));
    // It changed: it waits again.
    relay
        .send(&json!({"type": "projects_changed", "project": "p1", "revision": 2}))
        .unwrap();
    let get = next_of(&mut cx, &relay, "project_get");
    let mut changed = shown;
    changed.revision = 2;
    changed.artifacts[0].version = Some("8".into());
    relay
        .send(&pi_rpc::remote::relay::projects::project_answer(
            get["id"].as_str().unwrap(),
            &changed,
        ))
        .unwrap();
    redraw_until(&mut cx, |cx| drawn(cx, "project-view-0a1b2c3d-open"));
    // Its name is its tab's; Rename changes it.
    click(&mut cx, "project-view-0a1b2c3d-menu");
    click(&mut cx, "project-view-0a1b2c3d-rename");
    cx.simulate_keystrokes(if cfg!(target_os = "macos") {
        "cmd-a"
    } else {
        "ctrl-a"
    });
    cx.simulate_input("Money");
    cx.simulate_keystrokes("enter");
    assert_eq!(
        edit(&mut cx, &relay),
        json!({"do": "view", "view": "0a1b2c3d", "name": "Money"})
    );
}

/// The Threads tab's artifacts: each with its kind, "New" until opened, and
/// its time.
#[gpui_kit::test]
fn the_artifacts_strip_says_kind_new_and_time(cx: &mut TestAppContext) {
    let scratch = Scratch::new("strip");
    let notes = scratch.0.join("notes.md");
    std::fs::write(&notes, "# Notes").unwrap();
    let notes = notes.to_string_lossy().into_owned();
    let mut shown = view("p1", "o1", vec![]);
    shown.artifacts = vec![artifact(&notes, "document", "1")];
    let (_workspace, mut cx, _relay) = opened(cx, &scratch, shown, "threads");
    redraw_until(&mut cx, |cx| drawn(cx, "project-artifact-0"));
    assert!(drawn(&mut cx, "project-artifact-0-new"));
    assert!(drawn(&mut cx, "project-artifact-0-time"));
    click(&mut cx, "project-artifact-0");
    redraw_until(&mut cx, |cx| !drawn(cx, "project-artifact-0-new"));
}

/// A thread on another machine opens attached to its session there.
#[gpui_kit::test]
fn a_thread_elsewhere_opens_on_its_machine(cx: &mut TestAppContext) {
    let scratch = Scratch::new("elsewhere");
    let (workspace, mut cx) = window(cx, &scratch, 1280., 1.);
    let relay = attach(&mut cx, &projects_hello());
    let box_machine = SavedMachine::over_ssh(&SshAddress::parse("ssh://me@box").unwrap());
    let (placeholder, _peer) = super::projects::tests::ipc();
    cx.update(|_, cx| {
        remote::serve_machine(
            box_machine.clone(),
            placeholder,
            &plain::hello(),
            vec![],
            cx,
        )
    });
    let mut away = thread("t9", RunView::Idle, 5);
    away.machine = box_machine.fingerprint.clone();
    serve_list(
        &mut cx,
        &relay,
        &[summary("p1", "Shop", "o1", 10, 0)],
        &[view("p1", "o1", vec![away])],
    );
    click(&mut cx, "project-row-p1");
    click(&mut cx, "project-thread-t9-open");
    redraw_until(&mut cx, |cx| {
        workspace.read_with(cx, |ws, cx| {
            ws.panes.values().any(|pane| {
                pane.session.as_ref().is_some_and(|s| {
                    s.read(cx).on_server(cx).is_some_and(|(machine, id)| {
                        machine == box_machine.fingerprint && id == "t9"
                    })
                })
            })
        })
    });
}

/// The instructions stop at their limit while typing or
/// pasting, counted in characters (an emoji is one).
#[gpui_kit::test]
fn the_instructions_stop_at_their_limit(cx: &mut TestAppContext) {
    let scratch = Scratch::new("limit");
    let (_workspace, mut cx, relay) = opened(cx, &scratch, view("p1", "o1", vec![]), "context");
    redraw_until(&mut cx, |cx| drawn(cx, "project-instructions"));
    let long = "é".repeat(3_998) + "🎬🎬🎬";
    type_into(&mut cx, "project-instructions", &long);
    click(&mut cx, "project-instructions-save");
    let saved = edit(&mut cx, &relay);
    let text = saved["text"].as_str().unwrap();
    assert_eq!(text.chars().count(), 4_000);
    assert!(text.ends_with("🎬🎬"));
}

/// A new project's name stops at its limit too.
#[gpui_kit::test]
fn a_project_name_stops_at_its_limit(cx: &mut TestAppContext) {
    let scratch = Scratch::new("name-limit");
    let (_workspace, mut cx) = window(cx, &scratch, 1280., 1.);
    let relay = attach(&mut cx, &projects_hello());
    serve_list(&mut cx, &relay, &[], &[]);
    click(&mut cx, "projects-new");
    redraw_until(&mut cx, |cx| drawn(cx, "new-project-name"));
    cx.simulate_input(&"n".repeat(130));
    click(&mut cx, "new-project-create");
    let made = next_of(&mut cx, &relay, "project_create");
    assert_eq!(made["name"].as_str().unwrap().chars().count(), 120);
}

/// Keys the way GPUI Kit's driver sends them: each a keystroke carrying its
/// character, through the window's input handler, with a frame drawn right
/// after it, before anything else runs.
fn keys_with_frames(cx: &mut VisualTestContext, text: &str) {
    for character in text.chars() {
        cx.update(|window, cx| {
            let typed = character.to_string();
            let mut key =
                gpui_kit::Keystroke::parse(Box::leak(typed.clone().into_boxed_str())).unwrap();
            key.key_char = Some(character.to_string());
            window.dispatch_keystroke(key, cx);
            let _ = window.draw(cx);
        });
    }
    cx.run_until_parked();
}

/// The instructions and the memory keep what is typed fast, also when the
/// window draws between a key and what the field says of it.
#[gpui_kit::test]
fn the_texts_keep_keys_drawn_at_once(cx: &mut TestAppContext) {
    let scratch = Scratch::new("keys-at-once");
    let (_workspace, mut cx, _relay) = opened(cx, &scratch, view("p1", "o1", vec![]), "context");
    redraw_until(&mut cx, |cx| drawn(cx, "project-instructions"));
    click(&mut cx, "project-instructions");
    keys_with_frames(&mut cx, "hi");
    redraw_until(&mut cx, |_| true);
    let count = |cx: &mut VisualTestContext, id: &str| {
        let named = format!("\"project-{id}\"");
        super::super::command_center::tests::nodes(&format!("project-{id}"), cx)
            .into_iter()
            .find(|n| n["element_id"].as_str().is_some_and(|e| e.contains(&named)))
            .map(|n| n["aria"]["label"].as_str().unwrap_or_default().to_string())
            .unwrap_or_default()
    };
    assert!(
        count(&mut cx, "instructions").contains("2 / 4000"),
        "{}",
        count(&mut cx, "instructions")
    );
    click(&mut cx, "project-memory");
    keys_with_frames(&mut cx, "abc");
    redraw_until(&mut cx, |_| true);
    assert!(
        count(&mut cx, "memory").contains("3 / 12000"),
        "{}",
        count(&mut cx, "memory")
    );
}
