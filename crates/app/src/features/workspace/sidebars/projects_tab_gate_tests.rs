//! The Machines tab only for a project that uses another machine, its lines,
//! and the machine a chat of another machine's project names, driven
//! through the window.

use super::machines::launcher_tests::redraw_until;
use super::projects::tests::{
    Scratch, attach, click, drawn, id, ipc, next_of, projects_hello, serve_list, summary, thread,
    view, window,
};
use crate::features::projects;
use crate::features::remote::{self, SavedMachine};
use gentle_core::projects::model::Place;
use gentle_core::remote_machines::SshAddress;
use gpui_kit::{Entity, TestAppContext, VisualTestContext};
use pi_rpc::remote::relay::projects::{ProjectView, RunView, project_answer};
use pi_rpc::remote::{Connection, plain};
use serde_json::{Value, json};

use super::super::Workspace;

/// Another machine, as a project's place names it.
const BOX: &str = "ssh://me@box";

fn place(machine: &str, name: &str) -> Place {
    Place {
        machine: machine.into(),
        name: name.into(),
        folder: "/w".into(),
        vms: false,
    }
}

/// Project `p1` as `shown` says it, its panel open; the server's end.
fn opened(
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
    click(&mut cx, "project-row-p1");
    redraw_until(&mut cx, |cx| drawn(cx, "project-panel"));
    (workspace, cx, relay)
}

/// The server says `p1` changed to `revision` and shows it as `shown` now.
fn changed(cx: &mut VisualTestContext, relay: &Connection, mut shown: ProjectView, revision: u64) {
    relay
        .send(&json!({"type": "projects_changed", "project": "p1", "revision": revision}))
        .unwrap();
    let asked = next_of(cx, relay, "project_list");
    let mut now = summary("p1", "Shop", "o1", 10, 0);
    now.revision = revision;
    relay
        .send(&json!({"type": "projects", "id": id(&asked), "projects": [now], "unreadable": []}))
        .unwrap();
    let get = next_of(cx, relay, "project_get");
    shown.revision = revision;
    relay.send(&project_answer(id(&get), &shown)).unwrap();
    redraw_until(cx, |cx| {
        cx.update(|_, cx| {
            let p = projects::get(cx).unwrap();
            p.view("p1").is_some_and(|v| v.revision == revision)
        })
    });
}

/// The next `project_edit`'s edit.
fn edit(cx: &mut VisualTestContext, relay: &Connection) -> Value {
    next_of(cx, relay, "project_edit")["edit"].clone()
}

/// A project on its own machine only has no Machines tab; one saved on it
/// shows the threads.
#[gpui_kit::test]
fn a_project_on_its_own_machine_has_no_machines_tab(cx: &mut TestAppContext) {
    let scratch = Scratch::new("gate-own");
    std::fs::write(scratch.own(), r#"{"tabs": {"p1": "machines"}}"#).unwrap();
    let mut shown = view("p1", "o1", vec![thread("t1", RunView::Idle, 5)]);
    // Its own machine ticked alone is still its own machine only.
    shown.places = vec![place("local", "This machine")];
    let (_workspace, mut cx, _relay) = opened(cx, &scratch, shown);
    redraw_until(&mut cx, |cx| drawn(cx, "project-search"));
    assert!(drawn(&mut cx, "project-tab-threads") && drawn(&mut cx, "project-tab-context"));
    assert!(drawn(&mut cx, "project-tab-settings"));
    assert!(!drawn(&mut cx, "project-tab-machines"));
    assert!(!drawn(&mut cx, "project-machines"));
}

/// A place on another machine keeps the tab; once it goes, so does the tab,
/// and the panel shows the threads. A thread there keeps it too.
#[gpui_kit::test]
fn the_tab_stays_while_another_machine_is_used(cx: &mut TestAppContext) {
    let scratch = Scratch::new("gate-other");
    let mut shown = view("p1", "o1", vec![]);
    shown.places = vec![place("local", "This machine"), place(BOX, "box")];
    let (_workspace, mut cx, relay) = opened(cx, &scratch, shown);
    click(&mut cx, "project-tab-machines");
    redraw_until(&mut cx, |cx| drawn(cx, "project-machines"));
    changed(&mut cx, &relay, view("p1", "o1", vec![]), 2);
    redraw_until(&mut cx, |cx| !drawn(cx, "project-tab-machines"));
    assert!(!drawn(&mut cx, "project-machines"));
    assert!(drawn(&mut cx, "project-search"));
    let mut far = thread("t1", RunView::Idle, 5);
    far.machine = BOX.into();
    changed(&mut cx, &relay, view("p1", "o1", vec![far]), 3);
    redraw_until(&mut cx, |cx| drawn(cx, "project-tab-machines"));
}

/// The tab lists only the project's machines: the app's other machines
/// can't be ticked there. Another machine can be unticked, the home
/// ticked again.
#[gpui_kit::test]
fn the_tab_adds_no_machine(cx: &mut TestAppContext) {
    let scratch = Scratch::new("gate-lines");
    let (_workspace, mut cx) = window(cx, &scratch, 1280., 1.);
    let relay = attach(&mut cx, &projects_hello());
    let lab = SavedMachine::over_ssh(&SshAddress::parse("ssh://me@lab").unwrap());
    let (placeholder, _peer) = ipc();
    cx.update(|_, cx| remote::serve_machine(lab.clone(), placeholder, &plain::hello(), vec![], cx));
    let mut shown = view("p1", "o1", vec![]);
    shown.places = vec![place(BOX, "box"), place("ssh://me@far", "far")];
    serve_list(
        &mut cx,
        &relay,
        &[summary("p1", "Shop", "o1", 10, 0)],
        &[shown],
    );
    click(&mut cx, "project-row-p1");
    click(&mut cx, "project-tab-machines");
    let home = "project-machine-local";
    let other = format!("project-machine-{BOX}");
    redraw_until(&mut cx, |cx| drawn(cx, home) && drawn(cx, &other));
    assert!(!drawn(
        &mut cx,
        &format!("project-machine-{}", lab.fingerprint)
    ));
    click(&mut cx, &format!("{other}-tick"));
    assert_eq!(
        edit(&mut cx, &relay),
        json!({"do": "place", "machine": BOX, "place": null})
    );
    click(&mut cx, &format!("{home}-tick"));
    let back = edit(&mut cx, &relay);
    assert_eq!(
        (back["machine"].clone(), back["place"]["folder"].clone()),
        (json!("local"), json!("/w"))
    );
}

/// The other machine, reached over SSH.
fn far() -> SavedMachine {
    SavedMachine::over_ssh(&SshAddress::parse("me@zeno-01.lan").unwrap())
}

/// `p1` of this computer, and `p2` of the other machine as `shown` says.
fn two(
    cx: &mut TestAppContext,
    scratch: &Scratch,
    shown: ProjectView,
) -> (Entity<Workspace>, VisualTestContext, Connection, Connection) {
    let (workspace, mut cx) = window(cx, scratch, 1280., 1.);
    let here = attach(&mut cx, &projects_hello());
    serve_list(
        &mut cx,
        &here,
        &[summary("p1", "Shop", "o1", 10, 0)],
        &[view("p1", "o1", vec![])],
    );
    let (placeholder, _peer) = ipc();
    let (desktop, there) = ipc();
    let key = far().fingerprint;
    cx.update(|_, cx| {
        remote::serve_machine(far(), placeholder, &projects_hello(), Vec::new(), cx);
        remote::reconnect(&key, Some(desktop), &projects_hello(), cx);
    });
    let asked = next_of(&mut cx, &there, "project_list");
    let list = [summary("p2", "Far", "o2", 20, 0)];
    there
        .send(&json!({"type": "projects", "id": id(&asked), "projects": list, "unreadable": []}))
        .unwrap();
    let get = next_of(&mut cx, &there, "project_get");
    there.send(&project_answer(id(&get), &shown)).unwrap();
    redraw_until(&mut cx, |cx| {
        cx.update(|_, cx| projects::get(cx).unwrap().view("p2").is_some())
    });
    (workspace, cx, here, there)
}

/// The home line of another machine's project names that machine.
#[gpui_kit::test]
fn the_home_line_names_the_project_s_own_machine(cx: &mut TestAppContext) {
    let scratch = Scratch::new("gate-home");
    let mut shown = view("p2", "o2", vec![]);
    shown.places = vec![place("local", "zeno-01"), place(BOX, "box")];
    let (_workspace, mut cx, _here, _there) = two(cx, &scratch, shown);
    click(&mut cx, "project-row-p2");
    click(&mut cx, "project-tab-machines");
    redraw_until(&mut cx, |cx| drawn(cx, "project-machine-local-tick"));
    let home = super::super::command_center::tests::nodes("project-machine-local-tick", &mut cx);
    assert_eq!(home[0]["aria"]["label"], "zeno-01.lan", "{home:?}");
    // Its other place is named as that machine saved it.
    let other = super::super::command_center::tests::nodes(&format!("{BOX}-tick"), &mut cx);
    assert_eq!(other[0]["aria"]["label"], "box", "{other:?}");
}

/// The chat of another machine's project names that machine under the
/// message box; this computer's names none.
#[gpui_kit::test]
fn a_chat_on_another_machine_names_it(cx: &mut TestAppContext) {
    let scratch = Scratch::new("gate-chat");
    let (_workspace, mut cx, _here, _there) = two(cx, &scratch, view("p2", "o2", vec![]));
    click(&mut cx, "project-row-p1");
    redraw_until(&mut cx, |cx| drawn(cx, "model-chip"));
    assert!(!drawn(&mut cx, "session-project-machine"));
    click(&mut cx, "project-row-p2");
    redraw_until(&mut cx, |cx| drawn(cx, "session-project-machine"));
    let said = super::super::command_center::tests::nodes("session-project-machine", &mut cx);
    assert_eq!(said[0]["aria"]["label"], "Runs on zeno-01.lan", "{said:?}");
}
