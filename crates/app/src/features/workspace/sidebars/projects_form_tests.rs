//! The new project sheet's "Runs on", with this computer's server and another
//! machine's one the app reaches over SSH, driven through the window.

use super::super::command_center::tests::nodes;
use super::super::{Overlay, Workspace};
use super::machines::launcher_tests::redraw_until;
use super::projects::tests::{
    Scratch, attach, click, drain, drawn, id, ipc, next_of, projects_hello, summary, view, window,
};
use crate::features::explorer::ExplorerEvent;
use crate::features::projects;
use crate::features::remote;
use gentle_core::remote_machines::{Machine as Saved, SshAddress};
use gpui_kit::{Entity, TestAppContext, VisualTestContext};
use pi_rpc::remote::relay::projects::{
    ProjectSummary, ProjectView, project_answer, project_started,
};
use pi_rpc::remote::{Connection, plain};
use serde_json::{Value, json};

/// The other machine, reached over SSH.
fn far() -> Saved {
    Saved::over_ssh(&SshAddress::parse("me@zeno-01.lan").unwrap())
}

/// `saved` connected, saying `hello`: its end.
fn attach_far(cx: &mut VisualTestContext, saved: Saved, hello: &Value) -> Connection {
    let (placeholder, _peer) = ipc();
    let (desktop, relay) = ipc();
    let key = saved.fingerprint.clone();
    cx.update(|_, cx| {
        remote::serve_machine(saved, placeholder, hello, Vec::new(), cx);
        remote::reconnect(&key, Some(desktop), hello, cx);
    });
    relay
}

/// `relay`'s server answers its list with `list` and its views with `views`.
fn answer(
    cx: &mut VisualTestContext,
    relay: &Connection,
    list: &[ProjectSummary],
    views: &[ProjectView],
) {
    let asked = next_of(cx, relay, "project_list");
    let said = json!({"type": "projects", "id": id(&asked), "projects": list, "unreadable": []});
    relay.send(&said).unwrap();
    for _ in views {
        let get = next_of(cx, relay, "project_get");
        let wanted = get["project"].as_str().unwrap();
        let view = views.iter().find(|view| view.id == wanted).unwrap();
        relay.send(&project_answer(id(&get), view)).unwrap();
    }
    redraw_until(cx, |cx| {
        cx.update(|_, cx| {
            let p = projects::get(cx).unwrap();
            list.iter().all(|s| p.summary(&s.id).is_some())
                && views.iter().all(|v| p.view(&v.id).is_some())
        })
    });
}

/// The `project_create` requests `relay`'s server got, after the app settled.
fn creates(cx: &mut VisualTestContext, relay: &Connection) -> Vec<Value> {
    (drain(cx, relay).into_iter())
        .filter(|m| m["type"] == "project_create")
        .collect()
}

/// The other machine's sessions the window's tabs follow, with their machine.
fn remote_tabs(workspace: &Entity<Workspace>, cx: &mut VisualTestContext) -> Vec<(String, String)> {
    workspace.read_with(cx, |ws, cx| {
        (ws.panes.values())
            .filter_map(|pane| {
                let at = pane.session.as_ref()?.read(cx).remote_session()?.clone();
                Some((at.machine, at.session))
            })
            .collect()
    })
}

/// What a screen reader hears of the element `selector` ("name-3" is also
/// the row 3 of the list "name"): its label, value and description.
fn heard(cx: &mut VisualTestContext, selector: &str) -> (String, String, String) {
    let quoted = format!("\"{selector}\"");
    let (base, row) = selector.rsplit_once('-').unwrap_or((selector, ""));
    let in_list = format!("\"{base}\", {row})");
    let found = nodes(base, cx)
        .into_iter()
        .find(|n| {
            (n["element_id"].as_str()).is_some_and(|e| e.contains(&quoted) || e.contains(&in_list))
        })
        .unwrap_or_else(|| panic!("no node {selector}"));
    let aria = &found["aria"];
    let text = |key: &str| aria[key].as_str().unwrap_or_default().to_string();
    (text("label"), text("value"), text("description"))
}

/// The folder the sheet has, as its field says it.
fn folder(cx: &mut VisualTestContext) -> String {
    heard(cx, "new-project-folder").0
}

/// The machine the sheet has, as its field says it.
fn runs_on(cx: &mut VisualTestContext) -> String {
    heard(cx, "new-project-runs").1
}

/// Both machines running projects: this computer's `p1` and the other's `p2`;
/// the other one has a session in `/srv/app`.
fn two(
    cx: &mut TestAppContext,
    scratch: &Scratch,
) -> (Entity<Workspace>, VisualTestContext, Connection, Connection) {
    two_at(cx, scratch, 1280., 1.)
}

/// [`two`] in a window `width` px wide at `scale` times the text size.
fn two_at(
    cx: &mut TestAppContext,
    scratch: &Scratch,
    width: f32,
    scale: f32,
) -> (Entity<Workspace>, VisualTestContext, Connection, Connection) {
    let (workspace, mut cx) = window(cx, scratch, width, scale);
    let here = attach(&mut cx, &projects_hello());
    answer(
        &mut cx,
        &here,
        &[summary("p1", "Shop", "o1", 10, 0)],
        &[view("p1", "o1", vec![])],
    );
    let there = attach_far(&mut cx, far(), &projects_hello());
    answer(
        &mut cx,
        &there,
        &[summary("p2", "Far", "o2", 20, 0)],
        &[view("p2", "o2", vec![])],
    );
    there
        .send(&json!({"type": "sessions", "sessions": [
            {"id": "s1", "title": "App", "cwd": "/srv/app"}
        ]}))
        .unwrap();
    redraw_until(&mut cx, |cx| drawn(cx, "project-row-p2"));
    (workspace, cx, here, there)
}

fn open_sheet(cx: &mut VisualTestContext) {
    click(cx, "projects-new");
    redraw_until(cx, |cx| drawn(cx, "new-project-name"));
}

/// Made on the other machine: `project_create` with its folder goes there
/// only; a refusal is said and keeps what was typed; then its chat opens
/// there.
#[gpui_kit::test]
fn a_project_made_on_the_other_machine_goes_there_only(cx: &mut TestAppContext) {
    let scratch = Scratch::new("form-far");
    let (workspace, mut cx, here, there) = two(cx, &scratch);
    let _ = drain(&mut cx, &here);
    open_sheet(&mut cx);
    cx.simulate_input("Far work");
    assert_eq!(runs_on(&mut cx), "This machine");
    assert!(!drawn(&mut cx, "new-project-stays"));
    click(&mut cx, "new-project-runs");
    redraw_until(&mut cx, |cx| drawn(cx, "new-project-machine-1"));
    click(&mut cx, "new-project-machine-1");
    redraw_until(&mut cx, |cx| !drawn(cx, "new-project-machine-1"));
    assert_eq!(runs_on(&mut cx), "zeno-01.lan");
    assert!(drawn(&mut cx, "new-project-stays"));
    let browse = heard(&mut cx, "new-project-browse").0;
    assert_eq!(browse, "Browse zeno-01.lan…");
    assert_eq!(folder(&mut cx), "Your home folder");

    // Browse lists that machine's folders, from its home; a folder picked
    // there is the project's.
    click(&mut cx, "new-project-browse");
    assert_eq!(next_of(&mut cx, &there, "browse")["path"], "~");
    let explorer = workspace.read_with(&cx, |ws, _| match &ws.overlay {
        Some((Overlay::Explorer(view), _)) => view.clone(),
        _ => panic!("no explorer"),
    });
    cx.update(|_, cx| {
        explorer.update(cx, |_, cx| {
            cx.emit(ExplorerEvent::Pick(std::path::PathBuf::from("/srv/new")))
        })
    });
    redraw_until(&mut cx, |cx| drawn(cx, "new-project-create"));
    assert_eq!(folder(&mut cx), "/srv/new");

    click(&mut cx, "new-project-create");
    let made = next_of(&mut cx, &there, "project_create");
    assert_eq!(
        (made["name"].clone(), made["folder"].clone()),
        (json!("Far work"), json!("/srv/new"))
    );
    there
        .send(&json!({"type": "error", "id": id(&made), "message": "No room there."}))
        .unwrap();
    redraw_until(&mut cx, |cx| drawn(cx, "new-project-error"));
    assert!(creates(&mut cx, &here).is_empty());

    // Again, as typed.
    click(&mut cx, "new-project-create");
    let made = next_of(&mut cx, &there, "project_create");
    assert_eq!(made["name"], "Far work");
    there
        .send(&project_started(id(&made), false, "p9", "o9"))
        .unwrap();
    let opened = (far().fingerprint, "o9".to_string());
    redraw_until(&mut cx, |cx| remote_tabs(&workspace, cx).contains(&opened));
    assert!(!drawn(&mut cx, "new-project-sheet"));
    assert!(creates(&mut cx, &here).is_empty());
    // Its machine is known before that machine's list names it.
    cx.update(|_, cx| projects::rename("p9", "Farther", cx));
    assert_eq!(next_of(&mut cx, &there, "project_edit")["project"], "p9");
}

/// One too old and one offline are listed, say why, and can't be chosen,
/// by pointer or keys; one that refuses projects says it doesn't run them.
#[gpui_kit::test]
fn too_old_and_offline_machines_cant_be_chosen(cx: &mut TestAppContext) {
    let scratch = Scratch::new("form-cant");
    let (_workspace, mut cx, _here, _there) = two(cx, &scratch);
    let key = far().fingerprint;
    cx.update(|_, cx| remote::reconnect(&key, None, &projects_hello(), cx));
    let old = Saved::over_ssh(&SshAddress::parse("me@old-box").unwrap());
    let _old = attach_far(&mut cx, old, &plain::hello());
    let shy = Saved::over_ssh(&SshAddress::parse("me@shy-box").unwrap());
    let shy_end = attach_far(&mut cx, shy, &projects_hello());
    let asked = next_of(&mut cx, &shy_end, "project_list");
    shy_end
        .send(&json!({"type": "error", "id": id(&asked), "message": "a paired device may not use its projects"}))
        .unwrap();
    open_sheet(&mut cx);
    click(&mut cx, "new-project-runs");
    redraw_until(&mut cx, |cx| drawn(cx, "new-project-machine-3"));
    assert_eq!(
        heard(&mut cx, "new-project-machine-1"),
        ("zeno-01.lan".into(), String::new(), "offline".into())
    );
    assert_eq!(heard(&mut cx, "new-project-machine-2").2, "needs an update");
    assert_eq!(
        heard(&mut cx, "new-project-machine-3").2,
        "doesn't run projects"
    );
    click(&mut cx, "new-project-machine-1");
    click(&mut cx, "new-project-machine-2");
    assert_eq!(runs_on(&mut cx), "This machine");
    // By keys: down to the old one, Enter does nothing; Escape closes the
    // menu only.
    cx.simulate_keystrokes("down down enter");
    redraw_until(&mut cx, |_| true);
    assert_eq!(runs_on(&mut cx), "This machine");
    cx.simulate_keystrokes("escape");
    redraw_until(&mut cx, |cx| !drawn(cx, "new-project-machine-1"));
    assert!(drawn(&mut cx, "new-project-sheet"));
}

/// The machine of the shown project comes first; changing the machine
/// changes the folder to that machine's default, or to the one picked for
/// it, and its recent folders are its own.
#[gpui_kit::test]
fn changing_the_machine_changes_the_folder(cx: &mut TestAppContext) {
    let scratch = Scratch::new("form-folder");
    let (_workspace, mut cx, _here, there) = two(cx, &scratch);
    let root = scratch.0.to_string_lossy().into_owned();
    click(&mut cx, "project-row-p2");
    redraw_until(&mut cx, |cx| drawn(cx, "project-panel"));
    open_sheet(&mut cx);
    cx.simulate_input("Api");
    assert_eq!(runs_on(&mut cx), "zeno-01.lan");
    assert_eq!(folder(&mut cx), "Your home folder");
    assert_eq!(heard(&mut cx, "new-project-recent-0").0, "/srv/app");
    click(&mut cx, "new-project-recent-0");
    assert_eq!(folder(&mut cx), "/srv/app");
    // By keys: Tab from the name to the field, its menu, up to this
    // computer, Enter.
    click(&mut cx, "new-project-name");
    cx.simulate_keystrokes("tab enter up enter");
    redraw_until(&mut cx, |cx| !drawn(cx, "new-project-machine-1"));
    assert_eq!(runs_on(&mut cx), "This machine");
    assert_eq!(folder(&mut cx), root);
    let mine = !drawn(&mut cx, "new-project-recent-0")
        || heard(&mut cx, "new-project-recent-0").0 != "/srv/app";
    assert!(mine, "this computer's recent folders");
    // Back: the folder picked for it.
    cx.simulate_keystrokes("down down enter");
    redraw_until(&mut cx, |cx| !drawn(cx, "new-project-machine-1"));
    assert_eq!(runs_on(&mut cx), "zeno-01.lan");
    assert_eq!(folder(&mut cx), "/srv/app");
    click(&mut cx, "new-project-create");
    let made = next_of(&mut cx, &there, "project_create");
    assert_eq!(made["folder"], "/srv/app");
}

/// With this computer alone, the sheet is as before: no "Runs on", no
/// sentence, the workspace's folder, made here.
#[gpui_kit::test]
fn with_one_machine_the_sheet_is_as_before(cx: &mut TestAppContext) {
    let scratch = Scratch::new("form-one");
    let (_workspace, mut cx) = window(cx, &scratch, 1280., 1.);
    let here = attach(&mut cx, &projects_hello());
    answer(&mut cx, &here, &[summary("p1", "Shop", "o1", 10, 0)], &[]);
    open_sheet(&mut cx);
    assert!(!drawn(&mut cx, "new-project-runs"));
    assert!(!drawn(&mut cx, "new-project-stays"));
    assert_eq!(heard(&mut cx, "new-project-browse").0, "Browse…");
    let root = scratch.0.to_string_lossy().into_owned();
    assert_eq!(folder(&mut cx), root);
    cx.simulate_input("Shop 2");
    click(&mut cx, "new-project-create");
    let made = next_of(&mut cx, &here, "project_create");
    assert_eq!(
        (made["name"].clone(), made["folder"].clone()),
        (json!("Shop 2"), json!(root))
    );
}

/// The chosen machine lost while the sheet is open: Create is off and the
/// line says why; back, what was typed is made there.
#[gpui_kit::test]
fn the_machine_lost_while_the_sheet_is_open(cx: &mut TestAppContext) {
    let scratch = Scratch::new("form-lost");
    let (_workspace, mut cx, here, _there) = two(cx, &scratch);
    let _ = drain(&mut cx, &here);
    open_sheet(&mut cx);
    cx.simulate_input("Far work");
    click(&mut cx, "new-project-runs");
    click(&mut cx, "new-project-machine-1");
    let key = far().fingerprint;
    cx.update(|_, cx| remote::reconnect(&key, None, &projects_hello(), cx));
    redraw_until(&mut cx, |cx| drawn(cx, "new-project-why"));
    click(&mut cx, "new-project-create");
    assert!(creates(&mut cx, &here).is_empty());
    assert_eq!(runs_on(&mut cx), "zeno-01.lan");
    // Back: it is made there, as typed.
    let (desktop, back) = ipc();
    cx.update(|_, cx| remote::reconnect(&key, Some(desktop), &projects_hello(), cx));
    answer(&mut cx, &back, &[summary("p2", "Far", "o2", 20, 0)], &[]);
    redraw_until(&mut cx, |cx| !drawn(cx, "new-project-why"));
    click(&mut cx, "new-project-create");
    let made = next_of(&mut cx, &back, "project_create");
    assert_eq!(made["name"], "Far work");
}

/// In a narrow window at 200 % text, the field, its menu, the folder's
/// Browse and Create stay inside the sheet, and the sheet inside the window.
#[gpui_kit::test]
fn the_sheet_fits_a_narrow_window_at_200_percent(cx: &mut TestAppContext) {
    let scratch = Scratch::new("form-narrow");
    let (_workspace, mut cx, _here, _there) = two_at(cx, &scratch, 480., 2.);
    open_sheet(&mut cx);
    click(&mut cx, "new-project-runs");
    click(&mut cx, "new-project-machine-1");
    click(&mut cx, "new-project-runs");
    redraw_until(&mut cx, |cx| drawn(cx, "new-project-machine-1"));
    let sheet = cx.debug_bounds("new-project-sheet").unwrap();
    assert!(sheet.left() >= gpui_kit::px(0.) && sheet.right() <= gpui_kit::px(480.));
    let height = cx.update(|window, _| window.viewport_size().height);
    assert!(sheet.top() >= gpui_kit::px(0.) && sheet.bottom() <= height);
    for part in [
        "new-project-runs",
        "new-project-machine-1",
        "new-project-folder",
        "new-project-browse",
        "new-project-create",
    ] {
        let at = cx.debug_bounds(part).unwrap();
        assert!(
            at.left() >= sheet.left() && at.right() <= sheet.right(),
            "{part}: {at:?} in {sheet:?}"
        );
    }
}

/// Tab goes through the whole form, in the order it is read.
#[gpui_kit::test]
fn tab_reaches_every_part_of_the_form(cx: &mut TestAppContext) {
    let scratch = Scratch::new("form-tab");
    let (_workspace, mut cx, _here, there) = two_at(cx, &scratch, 1280., 1.);
    open_sheet(&mut cx);
    cx.simulate_input("sample");
    // Runs on: the other machine, by the keyboard alone.
    cx.simulate_keystrokes("tab down down enter");
    redraw_until(&mut cx, |cx| drawn(cx, "new-project-stays"));
    // The folder there: Enter browses that machine.
    cx.simulate_keystrokes("tab enter");
    assert_eq!(next_of(&mut cx, &there, "browse")["path"], "~");
}
