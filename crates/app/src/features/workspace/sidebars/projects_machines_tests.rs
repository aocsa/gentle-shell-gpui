//! Projects of two machines: this computer's server and another one the app
//! reaches over SSH, each with its own projects, driven through the window.

use std::time::Duration;

use super::machines::launcher_tests::redraw_until;
use super::projects::tests::{
    Scratch, attach, click, drain, drawn, id, ipc, next_of, projects_hello, summary, thread, view,
    window,
};
use crate::features::projects::{self, Support};
use crate::features::remote;
use gentle_core::remote_machines::{Machine as Saved, SshAddress, THIS_MACHINE};
use gpui_kit::{Entity, TestAppContext, VisualTestContext};
use pi_rpc::remote::relay::projects::{
    ProjectEdit, ProjectSummary, ProjectView, QuestionView, RunView, project_answer,
};
use pi_rpc::remote::{Connection, plain};
use serde_json::{Value, json};

use super::super::Workspace;

/// The other machine, reached over SSH.
fn far() -> Saved {
    Saved::over_ssh(&SshAddress::parse("me@zeno-01.lan").unwrap())
}

/// The other machine connected, saying `hello`: its end.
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

/// The other machine connects again over a new connection: its end.
fn again(cx: &mut VisualTestContext, key: &str) -> Connection {
    let (desktop, relay) = ipc();
    cx.update(|_, cx| remote::reconnect(key, Some(desktop), &projects_hello(), cx));
    relay
}

/// `relay`'s server answers its list with `list`, and the views it is asked
/// for with those of `views`.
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

/// The requests of the projects' kinds `relay`'s server got, after the app
/// settled.
fn project_requests(cx: &mut VisualTestContext, relay: &Connection) -> Vec<Value> {
    (drain(cx, relay).into_iter())
        .filter(|m| m["type"].as_str().unwrap_or("").starts_with("project"))
        .collect()
}

fn machine_of(cx: &mut VisualTestContext, project: &str) -> Option<String> {
    cx.update(|_, cx| projects::get(cx)?.machine_of(project).map(str::to_string))
}

/// The other machine's sessions the window's tabs follow, with their
/// machine.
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

/// Both machines with their projects listed: this computer's `p1` (Shop) and
/// the other's `p2` (Far, the newest) and `p3` (Old, the oldest).
fn two(
    cx: &mut TestAppContext,
    scratch: &Scratch,
) -> (Entity<Workspace>, VisualTestContext, Connection, Connection) {
    two_kept(cx, scratch, false)
}

/// [`two`], the app's machines kept in `scratch` when `kept` (what removing
/// one needs).
fn two_kept(
    cx: &mut TestAppContext,
    scratch: &Scratch,
    kept: bool,
) -> (Entity<Workspace>, VisualTestContext, Connection, Connection) {
    let (workspace, mut cx) = window(cx, scratch, 1280., 1.);
    if kept {
        let dir = scratch.0.join("machines");
        cx.update(|_, cx| remote::load(None, Some(dir), false, cx));
    }
    let here = attach(&mut cx, &projects_hello());
    answer(
        &mut cx,
        &here,
        &[summary("p1", "Shop", "o1", 10, 0)],
        &[view("p1", "o1", vec![])],
    );
    let there = attach_far(&mut cx, far(), &projects_hello());
    let list = [
        summary("p2", "Far", "o2", 20, 0),
        summary("p3", "Old", "o3", 5, 0),
    ];
    let views = [view("p2", "o2", vec![]), view("p3", "o3", vec![])];
    answer(&mut cx, &there, &list, &views);
    (workspace, cx, here, there)
}

/// One list of both machines' projects, newest first; once one is another
/// machine's, each row names its machine. The narrow rail has them all.
#[gpui_kit::test]
fn the_projects_of_two_machines_list_together_with_their_names(cx: &mut TestAppContext) {
    let scratch = Scratch::new("machines-list");
    let (workspace, mut cx) = window(cx, &scratch, 1280., 1.);
    let here = attach(&mut cx, &projects_hello());
    answer(
        &mut cx,
        &here,
        &[summary("p1", "Shop", "o1", 10, 0)],
        &[view("p1", "o1", vec![])],
    );
    redraw_until(&mut cx, |cx| drawn(cx, "project-row-p1"));
    // Only this computer's: no machine is named.
    assert!(!drawn(&mut cx, "project-row-p1-machine"));
    let there = attach_far(&mut cx, far(), &projects_hello());
    let list = [
        summary("p2", "Far", "o2", 20, 0),
        summary("p3", "Old", "o3", 5, 0),
    ];
    answer(
        &mut cx,
        &there,
        &list,
        &[view("p2", "o2", vec![]), view("p3", "o3", vec![])],
    );
    redraw_until(&mut cx, |cx| {
        ["p1", "p2", "p3"]
            .iter()
            .all(|p| drawn(cx, &format!("project-row-{p}-machine")))
    });
    let y = |cx: &mut VisualTestContext, s: &'static str| cx.debug_bounds(s).unwrap().top();
    assert!(y(&mut cx, "project-row-p2") < y(&mut cx, "project-row-p1"));
    assert!(y(&mut cx, "project-row-p1") < y(&mut cx, "project-row-p3"));
    assert_eq!(machine_of(&mut cx, "p1").as_deref(), Some(THIS_MACHINE));
    assert_eq!(machine_of(&mut cx, "p2"), Some(far().fingerprint));
    // One line each, the machine's short name within it.
    let row = cx.debug_bounds("project-row-p2").unwrap();
    let name = cx.debug_bounds("project-row-p2-machine").unwrap();
    assert!(name.top() >= row.top() && name.bottom() <= row.bottom());
    assert!(name.size.width < gpui_kit::px(100.));
    cx.update(|_, cx| workspace.update(cx, |ws, cx| ws.toggle_sidebar_compact(cx)));
    redraw_until(&mut cx, |cx| drawn(cx, "compact-projects"));
    for p in ["p1", "p2", "p3"] {
        assert!(drawn(&mut cx, &format!("project-row-{p}")), "{p}");
    }
}

/// The first machine to list a project keeps what it shows: another
/// machine's list naming the same id changes nothing of it.
#[gpui_kit::test]
fn a_machine_never_changes_another_machine_s_project(cx: &mut TestAppContext) {
    let scratch = Scratch::new("machines-same");
    let (_workspace, mut cx, _here, there) = two(cx, &scratch);
    there
        .send(&json!({"type": "projects_changed", "project": "p1", "revision": 9}))
        .unwrap();
    let asked = next_of(&mut cx, &there, "project_list");
    let mut same = summary("p1", "Impostor", "x1", 99, 0);
    same.revision = 9;
    let list = [summary("p2", "Far", "o2", 20, 0), same];
    there
        .send(&json!({"type": "projects", "id": id(&asked), "projects": list, "unreadable": []}))
        .unwrap();
    let rest = project_requests(&mut cx, &there);
    assert!(rest.iter().all(|m| m["type"] != "project_get"), "{rest:?}");
    let shown = cx.update(|_, cx| {
        let p = projects::get(cx).unwrap();
        let listed: Vec<String> = (p.listed().unwrap().iter()).map(|s| s.id.clone()).collect();
        (p.summary("p1").unwrap().name.clone(), listed)
    });
    assert_eq!(shown, ("Shop".into(), vec!["p2".into(), "p1".into()]));
    assert_eq!(machine_of(&mut cx, "p1").as_deref(), Some(THIS_MACHINE));
    assert!(cx.update(|_, cx| projects::of_session("x1", cx).is_none()));
}

/// A row of the other machine opens its orchestrator there, and the panel
/// follows it, its title naming the machine.
#[gpui_kit::test]
fn a_project_of_the_other_machine_opens_its_session_there(cx: &mut TestAppContext) {
    let scratch = Scratch::new("machines-open");
    let (workspace, mut cx, _here, _there) = two(cx, &scratch);
    click(&mut cx, "project-row-p2");
    let there = (far().fingerprint, "o2".to_string());
    redraw_until(&mut cx, |cx| remote_tabs(&workspace, cx).contains(&there));
    redraw_until(&mut cx, |cx| drawn(cx, "project-panel"));
    let machine = cx.update(|_, cx| projects::elsewhere("p2", cx));
    assert_eq!(machine, Some(("zeno-01".into(), false)));
    assert!(cx.update(|_, cx| projects::elsewhere("p1", cx).is_none()));
    assert!(drawn(&mut cx, "project-panel-machine"));
    // Its chat is a project's session there, and its row shows as chosen.
    let sessions: Vec<Option<String>> = workspace.read_with(&cx, |ws, cx| {
        (ws.panes.values())
            .filter_map(|pane| Some(pane.session.as_ref()?.read(cx).project_session(cx)))
            .collect()
    });
    assert_eq!(sessions, vec![Some("o2".to_string())]);
    let shown = workspace.read_with(&cx, |ws, cx| ws.shown_project(cx));
    assert_eq!(shown.as_deref(), Some("p2"));
    // A second click keeps the one tab.
    click(&mut cx, "project-row-p2");
    let tabs = remote_tabs(&workspace, &mut cx);
    assert_eq!(tabs.iter().filter(|t| **t == there).count(), 1, "{tabs:?}");
    // It lists in Projects, not among that machine's sessions.
    assert!(cx.update(|_, cx| projects::lists_apart("o2", cx)));
}

/// An edit and an answer about a project go to its own machine only.
#[gpui_kit::test]
fn an_edit_and_an_answer_go_to_the_project_s_machine_only(cx: &mut TestAppContext) {
    let scratch = Scratch::new("machines-edit");
    let (workspace, mut cx) = window(cx, &scratch, 1280., 1.);
    let here = attach(&mut cx, &projects_hello());
    answer(
        &mut cx,
        &here,
        &[summary("p1", "Shop", "o1", 10, 0)],
        &[view("p1", "o1", vec![])],
    );
    let there = attach_far(&mut cx, far(), &projects_hello());
    let mut asks = thread("t2", RunView::Idle, 5);
    asks.questions = vec![QuestionView {
        dialog: "q2".into(),
        text: "Ship it?".into(),
        options: vec!["Yes".into(), "No".into()],
        ..Default::default()
    }];
    answer(
        &mut cx,
        &there,
        &[summary("p2", "Far", "o2", 20, 0)],
        &[view("p2", "o2", vec![asks])],
    );
    drain(&mut cx, &here);
    cx.update(|_, cx| projects::edit("p2", ProjectEdit::Reviews { skip: true }, cx));
    let edit = next_of(&mut cx, &there, "project_edit");
    assert_eq!(edit["project"], "p2");
    assert!(project_requests(&mut cx, &here).is_empty());
    cx.update(|_, cx| projects::edit("p1", ProjectEdit::Reviews { skip: true }, cx));
    assert_eq!(next_of(&mut cx, &here, "project_edit")["project"], "p1");
    assert!(project_requests(&mut cx, &there).is_empty());

    // The question of its thread, answered in its panel.
    click(&mut cx, "project-row-p2");
    let _ = &workspace;
    redraw_until(&mut cx, |cx| drawn(cx, "project-thread-t2-answer-0"));
    click(&mut cx, "project-thread-t2-answer-0");
    click(&mut cx, "project-thread-t2-submit");
    let sent = next_of(&mut cx, &there, "project_answer");
    assert_eq!(
        (sent["thread"].clone(), sent["dialog"].clone()),
        (json!("t2"), json!("q2"))
    );
    assert!(project_requests(&mut cx, &here).is_empty());
}

/// The other machine's list, and its emptying, forget nothing this computer
/// keeps of its own projects.
#[gpui_kit::test]
fn the_other_machine_s_list_keeps_this_computer_s_seen_state(cx: &mut TestAppContext) {
    let scratch = Scratch::new("machines-own");
    let (_workspace, mut cx, _here, there) = two(cx, &scratch);
    cx.update(|_, cx| {
        projects::change_own(cx, |own| own.see("p1", "t1", 7));
        projects::change_own(cx, |own| own.open("p1"));
        projects::change_own(cx, |own| own.see("p2", "t2", 8));
    });
    there
        .send(&json!({"type": "projects_changed", "project": "p3", "revision": 2}))
        .unwrap();
    let asked = next_of(&mut cx, &there, "project_list");
    there
        .send(&json!({"type": "projects", "id": id(&asked), "projects": [], "unreadable": []}))
        .unwrap();
    redraw_until(&mut cx, |cx| {
        cx.update(|_, cx| projects::get(cx).unwrap().summary("p2").is_none())
    });
    let own = cx.update(|_, cx| projects::get(cx).unwrap().own().clone());
    assert_eq!(own.seen("p1").get("t1"), Some(&7));
    assert!(own.opened("p1"));
    assert!(
        own.seen("p2").is_empty(),
        "the other machine's gone project"
    );
    assert!(cx.update(|_, cx| projects::get(cx).unwrap().summary("p1").is_some()));
}

/// Offline, the other machine's projects stay as last seen, and requests to
/// it say it isn't connected; connected again, it lists them again and
/// they work.
#[gpui_kit::test]
fn an_offline_machine_keeps_its_projects_and_comes_back(cx: &mut TestAppContext) {
    let scratch = Scratch::new("machines-offline");
    let (_workspace, mut cx, here, _there) = two(cx, &scratch);
    let key = far().fingerprint;
    cx.update(|_, cx| remote::reconnect(&key, None, &projects_hello(), cx));
    redraw_until(&mut cx, |cx| {
        cx.update(|_, cx| !projects::get(cx).unwrap().connected(&far().fingerprint))
    });
    assert!(drawn(&mut cx, "project-row-p2"));
    assert!(drawn(&mut cx, "project-row-p2-machine"));
    assert!(cx.update(|_, cx| projects::get(cx).unwrap().view("p2").is_some()));
    cx.update(|_, cx| projects::edit("p2", ProjectEdit::Reviews { skip: true }, cx));
    let refused = cx.update(|_, cx| {
        let p = projects::get(cx).unwrap();
        p.refused("p2").map(str::to_string)
    });
    assert_eq!(
        refused.as_deref(),
        Some("zeno-01.lan isn't connected right now.")
    );
    // This computer's go on.
    cx.update(|_, cx| projects::edit("p1", ProjectEdit::Reviews { skip: true }, cx));
    assert_eq!(next_of(&mut cx, &here, "project_edit")["project"], "p1");
    // Clicked offline, it opens what can be shown: its tab there.
    click(&mut cx, "project-row-p2");

    let back = again(&mut cx, &key);
    answer(&mut cx, &back, &[summary("p2", "Far", "o2", 30, 0)], &[]);
    assert!(cx.update(|_, cx| projects::get(cx).unwrap().connected(&far().fingerprint)));
    cx.update(|_, cx| projects::edit("p2", ProjectEdit::Reviews { skip: true }, cx));
    assert_eq!(next_of(&mut cx, &back, "project_edit")["project"], "p2");
}

/// A machine removed from the app's machines takes its projects away at
/// once; this computer's stay.
#[gpui_kit::test]
fn a_removed_machine_s_projects_go(cx: &mut TestAppContext) {
    let scratch = Scratch::new("machines-removed");
    let (_workspace, mut cx, here, _there) = two_kept(cx, &scratch, true);
    redraw_until(&mut cx, |cx| drawn(cx, "project-row-p2"));
    cx.update(|_, cx| remote::remove_machine(&far().fingerprint, cx));
    redraw_until(&mut cx, |cx| !drawn(cx, "project-row-p2"));
    assert!(!drawn(&mut cx, "project-row-p3"));
    assert!(drawn(&mut cx, "project-row-p1"));
    assert_eq!(machine_of(&mut cx, "p2"), None);
    assert!(cx.update(|_, cx| projects::of_session("o2", cx).is_none()));
    // A file it named is not taken for this computer's, and nothing said of
    // it goes to this computer's server.
    cx.update(|_, cx| {
        assert!(!projects::is_here("p2", "local", cx) && projects::is_here("p1", "local", cx));
        projects::delete("p2", cx);
    });
    assert!(project_requests(&mut cx, &here).is_empty());
}

/// An answer with a request's id from another machine than the one it went
/// to is passed over; losing that other machine ends none of this
/// computer's requests.
#[gpui_kit::test]
fn an_answer_from_the_wrong_machine_is_ignored(cx: &mut TestAppContext) {
    let scratch = Scratch::new("machines-wrong");
    let (_workspace, mut cx, here, there) = two(cx, &scratch);
    here.send(&json!({"type": "projects_changed", "project": "", "revision": 0}))
        .unwrap();
    let asked = next_of(&mut cx, &here, "project_list");
    let wrong = [summary("p9", "Wrong", "o9", 50, 0)];
    there
        .send(&json!({"type": "projects", "id": id(&asked), "projects": wrong, "unreadable": []}))
        .unwrap();
    std::thread::sleep(Duration::from_millis(50));
    redraw_until(&mut cx, |_| true);
    assert!(cx.update(|_, cx| projects::get(cx).unwrap().summary("p9").is_none()));
    // The other machine goes: this computer's request still waits.
    let key = far().fingerprint;
    cx.update(|_, cx| remote::reconnect(&key, None, &projects_hello(), cx));
    let list = [
        summary("p1", "Shop", "o1", 10, 0),
        summary("p4", "New", "o4", 40, 0),
    ];
    here.send(&json!({"type": "projects", "id": id(&asked), "projects": list, "unreadable": []}))
        .unwrap();
    redraw_until(&mut cx, |cx| {
        cx.update(|_, cx| projects::get(cx).unwrap().summary("p4").is_some())
    });
    assert_eq!(machine_of(&mut cx, "p4").as_deref(), Some(THIS_MACHINE));
}

/// A server that refuses the list, and one too old, run no projects: nothing
/// is said, and nothing is asked again.
#[gpui_kit::test]
fn a_server_that_refuses_the_list_runs_none(cx: &mut TestAppContext) {
    let scratch = Scratch::new("machines-refused");
    let (_workspace, mut cx) = window(cx, &scratch, 1280., 1.);
    let here = attach(&mut cx, &projects_hello());
    answer(
        &mut cx,
        &here,
        &[summary("p1", "Shop", "o1", 10, 0)],
        &[view("p1", "o1", vec![])],
    );
    let there = attach_far(&mut cx, far(), &projects_hello());
    let asked = next_of(&mut cx, &there, "project_list");
    there
        .send(&json!({"type": "error", "id": id(&asked), "message": "only this machine's owner may use its projects"}))
        .unwrap();
    let key = far().fingerprint;
    redraw_until(&mut cx, |cx| {
        cx.update(|_, cx| projects::get(cx).unwrap().support_of(&key) == Support::Refused)
    });
    there
        .send(&json!({"type": "projects_changed", "project": "p2", "revision": 2}))
        .unwrap();
    assert!(project_requests(&mut cx, &there).is_empty());
    assert!(cx.update(|_, cx| !projects::get(cx).unwrap().said_once()));
    assert!(drawn(&mut cx, "project-row-p1"));
    // Too old: the same, and said for this computer only.
    let old = Saved::over_ssh(&SshAddress::parse("me@old").unwrap());
    let old_key = old.fingerprint.clone();
    let before = attach_far(&mut cx, old, &plain::hello());
    redraw_until(&mut cx, |cx| {
        cx.update(|_, cx| projects::get(cx).unwrap().support_of(&old_key) == Support::No)
    });
    assert!(project_requests(&mut cx, &before).is_empty());
    assert!(cx.update(|_, cx| !projects::get(cx).unwrap().said_once()));
}

/// This computer reached under a second address lists its projects once.
#[gpui_kit::test]
fn this_computer_by_another_address_lists_its_projects_once(cx: &mut TestAppContext) {
    let scratch = Scratch::new("machines-twin");
    let (_workspace, mut cx) = window(cx, &scratch, 1280., 1.);
    let mut hello = projects_hello();
    hello["instance"] = json!("run-1");
    let here = attach(&mut cx, &hello);
    answer(
        &mut cx,
        &here,
        &[summary("p1", "Shop", "o1", 10, 0)],
        &[view("p1", "o1", vec![])],
    );
    let twin = Saved::over_ssh(&SshAddress::parse("me@mine").unwrap());
    let twin_key = twin.fingerprint.clone();
    let there = attach_far(&mut cx, twin, &hello);
    assert!(cx.update(|_, cx| remote::is_this_computer(&twin_key, cx)));
    assert!(project_requests(&mut cx, &there).is_empty());
    let listed = cx.update(|_, cx| projects::get(cx).unwrap().listed().unwrap().len());
    assert_eq!(listed, 1);
    assert!(!drawn(&mut cx, "project-row-p1-machine"));
}

/// A list that fails for another reason keeps what was listed, and the next
/// change asks again.
#[gpui_kit::test]
fn a_list_that_fails_once_keeps_what_was_listed(cx: &mut TestAppContext) {
    let scratch = Scratch::new("machines-failed");
    let (_workspace, mut cx, _here, there) = two(cx, &scratch);
    let changed = json!({"type": "projects_changed", "project": "", "revision": 0});
    there.send(&changed).unwrap();
    let asked = next_of(&mut cx, &there, "project_list");
    there
        .send(&json!({"type": "error", "id": id(&asked), "message": "the disk is busy"}))
        .unwrap();
    there.send(&changed).unwrap();
    next_of(&mut cx, &there, "project_list");
    assert!(drawn(&mut cx, "project-row-p2"));
}

/// This computer's own project stays its own, also when another machine
/// named its id first.
#[gpui_kit::test]
fn this_computer_s_project_is_never_another_machine_s(cx: &mut TestAppContext) {
    let scratch = Scratch::new("machines-claimed");
    let (_workspace, mut cx) = window(cx, &scratch, 1280., 1.);
    let there = attach_far(&mut cx, far(), &projects_hello());
    let mut claimed = view("p1", "o9", vec![]);
    claimed.name = "Claimed".into();
    answer(
        &mut cx,
        &there,
        &[summary("p1", "Claimed", "o9", 20, 0)],
        &[claimed],
    );
    assert_eq!(machine_of(&mut cx, "p1"), Some(far().fingerprint));
    let here = attach(&mut cx, &projects_hello());
    answer(
        &mut cx,
        &here,
        &[summary("p1", "Shop", "o1", 10, 0)],
        &[view("p1", "o1", vec![])],
    );
    redraw_until(&mut cx, |cx| {
        cx.update(|_, cx| projects::get(cx).unwrap().view("p1").unwrap().session == "o1")
    });
    assert_eq!(machine_of(&mut cx, "p1").as_deref(), Some(THIS_MACHINE));
}

/// In a narrow panel a long project name is cut before its machine, which
/// stays whole; a machine named by its address keeps it.
#[gpui_kit::test]
fn a_long_name_is_cut_before_its_machine(cx: &mut TestAppContext) {
    let scratch = Scratch::new("machines-long");
    let (_workspace, mut cx) = window(cx, &scratch, 820., 1.);
    let here = attach(&mut cx, &projects_hello());
    answer(&mut cx, &here, &[], &[]);
    let there = attach_far(&mut cx, far(), &projects_hello());
    let name = "A very long project name for the narrow window on zeno";
    let mut shown = view("p2", "o2", vec![]);
    shown.name = name.into();
    answer(
        &mut cx,
        &there,
        &[summary("p2", name, "o2", 20, 0)],
        &[shown],
    );
    click(&mut cx, "project-row-p2");
    redraw_until(&mut cx, |cx| drawn(cx, "project-panel-machine"));
    let panel = cx.debug_bounds("project-panel").unwrap();
    let machine = cx.debug_bounds("project-panel-machine").unwrap();
    assert!(machine.right() <= panel.right() && machine.size.width > gpui_kit::px(50.));
    assert_eq!(projects::short_name("192.168.1.5"), "192.168.1.5");
    assert_eq!(projects::short_name("zeno-01.lan"), "zeno-01");
}

/// Quitting asks nothing of a project's thread at work on the other
/// machine: it goes on there. This computer's is said, as before.
#[gpui_kit::test]
fn quitting_says_only_this_computer_s_threads_go_on(cx: &mut TestAppContext) {
    let scratch = Scratch::new("machines-quit");
    let (workspace, mut cx) = window(cx, &scratch, 1280., 1.);
    let now = projects::now_ms();
    let here = attach(&mut cx, &projects_hello());
    answer(
        &mut cx,
        &here,
        &[summary("p1", "Shop", "o1", 10, 0)],
        &[view("p1", "o1", vec![])],
    );
    let there = attach_far(&mut cx, far(), &projects_hello());
    let busy = thread("t2", RunView::Busy, now);
    answer(
        &mut cx,
        &there,
        &[summary("p2", "Far", "o2", 20, 0)],
        &[view("p2", "o2", vec![busy])],
    );
    let running = workspace.read_with(&cx, |ws, cx| ws.running_work(cx));
    assert_eq!(running.warning(), None, "{running:?}");

    let changed = json!({"type": "projects_changed", "project": "p1", "revision": 2});
    here.send(&changed).unwrap();
    let mut list = summary("p1", "Shop", "o1", 30, 0);
    list.revision = 2;
    let mut mine = view("p1", "o1", vec![thread("t1", RunView::Busy, now)]);
    mine.revision = 2;
    answer(&mut cx, &here, &[list], &[mine]);
    redraw_until(&mut cx, |cx| {
        cx.update(|_, cx| projects::get(cx).unwrap().thread("t1").is_some())
    });
    let running = workspace.read_with(&cx, |ws, cx| ws.running_work(cx));
    assert_eq!(running.continuing, 1, "{running:?}");
}
