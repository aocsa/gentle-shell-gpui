use std::{cell::RefCell, rc::Rc, time::Duration};

use gpui_kit::component::{ActiveTheme as _, WindowExt as _};
use gpui_kit::{Entity, Modifiers, TestAppContext, VisualTestContext, point, px, size};
use serde_json::{Value, json};

use super::render::tests::drawn_workspace;
use super::view::tests::workspace_window;
use super::{PaneId, PaneKind, SavedPane, Workspace};
use crate::features::alerts::fired;
use crate::features::session::SessionView;
use crate::features::workflows::WorkflowsView;
use crate::platform::workflows::{Error, Failure, fake};
use gentle_core::notifications::Alert;
use gentle_core::remote_machines::Tone;
use gentle_core::tab_attention::TabStatus;

/// A service with one running run "a" of `root`, recording what it is asked.
fn serve(root: &std::path::Path) -> Rc<RefCell<Vec<String>>> {
    let asked = Rc::new(RefCell::new(Vec::new()));
    let seen = asked.clone();
    let template = json!({"entry":"gate","limits":{"maxAttemptsPerNode":3},"nodes":[
        {"id":"gate","type":"agent","next":{"success":"end"}},{"id":"end"}]});
    let run: Value = json!({"id":"a","seq":3,"attempts":{},"artifacts":{},"attempt":"x",
        "run":{"goal":"Goal a","status":"running","node":"gate","template":template,
            "repository":{"root":root,"head":"a","branch":"topic"}}});
    fake::set(move |method, params| {
        seen.borrow_mut().push(method.to_owned());
        Ok(match method {
            "templates.catalog" => json!([{"slug":"draft","version":1,"builtin":false}]),
            "templates.get" => template.clone(),
            "runs.list" => json!([{"id":"a","goal":"Goal a","status":"running"}]),
            "runs.get" if params["id"] == "a" => run.clone(),
            "runs.events" => json!([]),
            _ => return Err(Error::Invalid),
        })
    });
    asked
}

fn settle(cx: &mut VisualTestContext) {
    for _ in 0..3 {
        cx.executor().advance_clock(Duration::from_secs(1));
        cx.run_until_parked();
        cx.update(|window, cx| {
            _ = window.draw(cx);
        });
    }
}

fn open(cx: &mut TestAppContext) -> (Entity<Workspace>, VisualTestContext, std::path::PathBuf) {
    let (workspace, cx) = workspace_window(cx);
    cx.simulate_resize(size(px(1400.), px(900.)));
    let root = workspace.read_with(&cx, |ws, _| ws.root());
    (workspace, cx, root)
}

fn pick_from_plus(workspace: &Entity<Workspace>, keys: &str, cx: &mut VisualTestContext) {
    settle(cx);
    cx.update(|window, cx| {
        workspace.update(cx, |ws, cx| {
            ws.open_workspace_add_menu(0, point(px(10.), px(10.)), window, cx)
        })
    });
    settle(cx);
    cx.simulate_keystrokes(keys);
    settle(cx);
}

fn last_pane(workspace: &Entity<Workspace>, cx: &VisualTestContext) -> (PaneId, PaneKind, String) {
    workspace.read_with(cx, |ws, _| {
        let id = ws.spaces[0].tabs.last().unwrap().leaves()[0];
        let pane = &ws.panes[&id];
        (id, pane.item.kind, pane.title.to_string())
    })
}

fn saved(workspace: &Entity<Workspace>, id: PaneId, cx: &VisualTestContext) -> SavedPane {
    workspace.read_with(cx, |ws, cx| ws.saved_pane(id, cx).unwrap())
}

fn bound(workspace: &Entity<Workspace>, id: PaneId, cx: &VisualTestContext) -> Option<String> {
    workspace.read_with(cx, |ws, cx| {
        let view = ws.panes[&id].item.view.clone();
        let view = view.downcast::<WorkflowsView>().ok().unwrap();
        view.read(cx).bound_run().map(str::to_owned)
    })
}

#[gpui_kit::test]
fn the_workspace_plus_offers_new_and_resume_workflow_beside_chat(cx: &mut TestAppContext) {
    let (workspace, mut cx, root) = open(cx);
    serve(&root);

    pick_from_plus(&workspace, "down down down down enter", &mut cx);
    let (first, kind, title) = last_pane(&workspace, &cx);
    assert_eq!((kind, title.as_str()), (PaneKind::Workflow, "New workflow"));
    let pane = saved(&workspace, first, &cx);
    assert_eq!(
        (pane.cwd, pane.run, bound(&workspace, first, &cx)),
        (root.clone(), None, None)
    );

    pick_from_plus(&workspace, "up enter", &mut cx);
    let (second, kind, title) = last_pane(&workspace, &cx);
    assert_eq!(
        (kind, title.as_str()),
        (PaneKind::Workflow, "Resume workflow")
    );
    assert_eq!(workspace.read_with(&cx, |ws, _| ws.spaces[0].tabs.len()), 2);

    // Choosing a run binds the pane, and that is what is saved.
    let row = cx.debug_bounds("run-a").expect("no run to resume").center();
    cx.simulate_click(row, Modifiers::none());
    settle(&mut cx);
    let pane = saved(&workspace, second, &cx);
    assert_eq!(pane.run.as_deref(), Some("a"));
    assert_eq!(pane.title.as_deref(), Some("Goal a"));
    // The tab takes it at the window's next title poll.
    cx.update(|_, cx| workspace.update(cx, |ws, cx| ws.refresh_titles(cx)));
    assert_eq!(last_pane(&workspace, &cx).2, "Goal a");
}

#[gpui_kit::test]
fn a_restored_workflow_session_keeps_its_run_and_closing_it_stops_nothing(cx: &mut TestAppContext) {
    let (workspace, mut cx, root) = open(cx);
    let asked = serve(&root);
    let restore = |run: &str, cx: &mut VisualTestContext| {
        let pane = SavedPane {
            kind: PaneKind::Workflow,
            cwd: root.clone(),
            path: None,
            session: None,
            title: Some("Saved goal".into()),
            served: None,
            run: Some(run.into()),
            machine: None,
            repository: None,
            draft: None,
        };
        let id = cx.update(|window, cx| {
            workspace.update(cx, |ws, cx| {
                let id = ws
                    .restore_pane_in_space(0, &pane, window, cx)
                    .expect("not restored");
                // Written back as restored before anything is read.
                assert_eq!(ws.saved_pane(id, cx).as_ref(), Some(&pane));
                ws.push_pane_tab(id, window, cx);
                id
            })
        });
        settle(cx);
        id
    };
    // A run never read is not saved under a placeholder name.
    let untitled = cx.update(|window, cx| {
        workspace.update(cx, |ws, cx| {
            let pane = SavedPane {
                kind: PaneKind::Workflow,
                cwd: root.clone(),
                path: None,
                session: None,
                title: None,
                served: None,
                run: Some("never".into()),
                machine: None,
                repository: None,
                draft: None,
            };
            let id = ws.restore_pane_in_space(0, &pane, window, cx).unwrap();
            assert_eq!(ws.saved_pane(id, cx), Some(pane));
            ws.push_pane_tab(id, window, cx);
            id
        })
    });
    settle(&mut cx);
    assert_eq!(saved(&workspace, untitled, &cx).title, None);
    let gone = restore("gone", &mut cx);
    assert_eq!(bound(&workspace, gone, &cx).as_deref(), Some("gone"));
    assert_eq!(
        saved(&workspace, gone, &cx).title.as_deref(),
        Some("Saved goal")
    );

    let live = restore("a", &mut cx);
    assert_eq!(bound(&workspace, live, &cx).as_deref(), Some("a"));
    cx.update(|_, cx| workspace.update(cx, |ws, cx| ws.refresh_titles(cx)));
    workspace.read_with(&cx, |ws, _| {
        assert_eq!(ws.panes[&live].title.as_ref(), "Goal a");
        assert!(ws.panes[&live].running);
    });

    cx.update(|window, cx| {
        workspace.update(cx, |ws, cx| ws.close_pane(live, window, cx));
        assert!(!window.has_active_dialog(cx), "closing asked first");
    });
    settle(&mut cx);
    assert!(workspace.read_with(&cx, |ws, _| !ws.panes.contains_key(&live)));
    assert!(
        asked
            .borrow()
            .iter()
            .all(|method| !method.contains("cancel") && !method.contains("pause"))
    );
}

/// The title bar's + (and the vertical navigator's) offers both for the
/// workspace shown, on this computer.
#[gpui_kit::test]
fn the_top_bar_plus_offers_new_and_resume_workflow(cx: &mut TestAppContext) {
    let root = std::env::temp_dir();
    let space = super::Space::new("app".into(), root.clone());
    let (workspace, mut cx) = drawn_workspace(cx, space, 1400., 1.);
    serve(&root);
    cx.update(|_, cx| {
        workspace.update(cx, |ws, cx| {
            ws.set_tab_layout(super::TabLayout::Horizontal, cx)
        })
    });
    for (label, title) in [
        ("New workflow", "New workflow"),
        ("Resume workflow", "Resume workflow"),
    ] {
        settle(&mut cx);
        let plus = cx.debug_bounds("title-new-tab").expect("no +").center();
        cx.simulate_click(plus, Modifiers::none());
        settle(&mut cx);
        let item = cx.debug_bounds(label).expect(label).center();
        cx.simulate_click(item, Modifiers::none());
        settle(&mut cx);
        let (id, kind, shown) = last_pane(&workspace, &cx);
        assert_eq!((kind, shown.as_str()), (PaneKind::Workflow, title));
        let pane = saved(&workspace, id, &cx);
        assert_eq!((pane.cwd, pane.machine), (root.clone(), None));
    }
}

/// A saved remote session comes back on its machine, offline or with the
/// machine removed: it says so, asks nothing of this computer, and is saved
/// as it was.
#[gpui_kit::test]
fn a_remote_session_is_restored_on_its_machine_and_never_here(cx: &mut TestAppContext) {
    let (workspace, mut cx, root) = open(cx);
    let here = serve(&root);
    let asked = Rc::new(RefCell::new(0));
    let count = asked.clone();
    fake::set_at("me@zeno", move |_, _| {
        *count.borrow_mut() += 1;
        Err(Error::Remote(Failure::Unreachable("timed out".into())))
    });
    let pane = SavedPane {
        kind: PaneKind::Workflow,
        cwd: root.clone(),
        path: None,
        session: None,
        title: Some("Saved goal".into()),
        served: None,
        run: Some("a".into()),
        machine: Some("ssh://me@zeno".into()),
        repository: Some("/srv/sirius".into()),
        draft: None,
    };
    let restore = |cx: &mut VisualTestContext| {
        let id = cx.update(|window, cx| {
            workspace.update(cx, |ws, cx| {
                let id = ws.restore_pane_in_space(0, &pane, window, cx).unwrap();
                ws.push_pane_tab(id, window, cx);
                id
            })
        });
        settle(cx);
        id
    };
    let offline = restore(&mut cx);
    assert!(*asked.borrow() > 0, "the machine was not asked");
    assert!(cx.debug_bounds("workflow-trouble").is_some());
    assert!(cx.debug_bounds("retry").is_some());
    assert_eq!(saved(&workspace, offline, &cx), pane);

    // Removed: the list is loaded and no longer has it.
    let dir = crate::TestDir::new();
    cx.update(|_, cx| {
        crate::features::remote::load(
            Some(dir.0.join("settings.json")),
            Some(dir.0.join("remote")),
            false,
            cx,
        )
    });
    let before = *asked.borrow();
    let removed = restore(&mut cx);
    cx.update(|window, cx| workspace.update(cx, |ws, cx| ws.close_pane(offline, window, cx)));
    settle(&mut cx);
    assert_eq!(*asked.borrow(), before, "a removed machine was called");
    assert!(cx.debug_bounds("workflow-trouble").is_some());
    assert_eq!(saved(&workspace, removed, &cx), pane);
    assert!(here.borrow().is_empty(), "{:?}", here.borrow());
}

#[gpui_kit::test]
fn splitting_a_workflow_pane_stays_on_its_machine(cx: &mut TestAppContext) {
    let (workspace, mut cx, root) = open(cx);
    serve(&root);
    fake::set_at("me@zeno", |_, _| {
        Err(Error::Remote(Failure::Unreachable("timed out".into())))
    });
    let split = |pane: SavedPane, cx: &mut VisualTestContext| {
        cx.update(|window, cx| {
            workspace.update(cx, |ws, cx| {
                let id = ws.restore_pane_in_space(0, &pane, window, cx).unwrap();
                ws.push_pane_tab(id, window, cx);
                ws.focus_pane(id, window, cx);
                ws.split(super::SplitAxis::Horizontal, None, false, window, cx);
                let new = ws.focused_pane().unwrap();
                assert_ne!(new, id);
                ws.saved_pane(new, cx).unwrap()
            })
        })
    };
    let mut pane = SavedPane {
        kind: PaneKind::Workflow,
        cwd: root.clone(),
        path: None,
        session: None,
        title: None,
        served: None,
        run: Some("a".into()),
        machine: Some("ssh://me@zeno".into()),
        repository: Some("/srv/sirius".into()),
        draft: None,
    };
    let beside = split(pane.clone(), &mut cx);
    assert_eq!(
        (beside.kind, beside.machine, beside.repository, beside.run),
        (
            PaneKind::Workflow,
            pane.machine.clone(),
            pane.repository.clone(),
            None
        )
    );
    // A split of this computer's is as before.
    (pane.machine, pane.repository) = (None, None);
    settle(&mut cx);
    let beside = split(pane, &mut cx);
    assert_eq!(
        (beside.kind, beside.cwd, beside.machine, beside.run),
        (PaneKind::Workflow, root, None, None)
    );
}

/// A service whose one run "a" the test moves on.
fn serve_moving(root: &std::path::Path) -> Rc<RefCell<(Value, bool)>> {
    let template = json!({"entry":"gate","limits":{"maxAttemptsPerNode":3},"nodes":[
        {"id":"gate","type":"approval","next":{"approved":"end"}},{"id":"end"}]});
    let run = json!({"id":"a","seq":3,"attempts":{},"artifacts":{},"attempt":"x",
        "run":{"goal":"Goal a","status":"running","node":"gate","template":template,
            "repository":{"root":root,"head":"a","branch":"topic"}}});
    // The run, and whether the service answers.
    let shared = Rc::new(RefCell::new((run, true)));
    let served = shared.clone();
    fake::set(move |method, _| {
        let (run, up) = &*served.borrow();
        if !up {
            return Err(Error::Offline);
        }
        Ok(match method {
            "templates.catalog" => json!([{"slug":"draft","version":1,"builtin":false}]),
            "templates.get" => template.clone(),
            "runs.list" => json!([{"id":"a","goal":"Goal a","status":"running"}]),
            "runs.get" => run.clone(),
            "runs.events" => json!([]),
            _ => return Err(Error::Invalid),
        })
    });
    shared
}

fn moves(
    service: &Rc<RefCell<(Value, bool)>>,
    status: &str,
    reason: Value,
    cx: &mut VisualTestContext,
) -> Vec<Alert> {
    {
        let run = &mut service.borrow_mut().0;
        run["seq"] = json!(run["seq"].as_u64().unwrap() + 1);
        run["run"]["status"] = json!(status);
        run["reason"] = reason;
        run["attempt"] = match status {
            "running" => json!("x"),
            _ => Value::Null,
        };
    }
    settle(cx);
    settle(cx);
    fired::take()
}

#[gpui_kit::test]
fn a_run_that_waits_stops_or_finishes_alerts_once_and_marks_its_tab(cx: &mut TestAppContext) {
    let (workspace, mut cx, root) = open(cx);
    let service = serve_moving(&root);
    cx.update(|window, _| window.activate_window());
    fired::take();
    pick_from_plus(&workspace, "up enter", &mut cx);
    let (pane, _, _) = last_pane(&workspace, &cx);
    let row = cx.debug_bounds("run-a").expect("no run to resume").center();
    cx.simulate_click(row, Modifiers::none());
    settle(&mut cx);
    // The person looks at it: nothing is told.
    assert_eq!(
        moves(&service, "waiting_approval", Value::Null, &mut cx),
        []
    );
    assert_eq!(moves(&service, "running", Value::Null, &mut cx), []);
    // Another tab is shown from here on.
    pick_from_plus(&workspace, "down down down down enter", &mut cx);
    let status = |cx: &VisualTestContext| workspace.read_with(cx, |ws, _| ws.pane_status(pane));
    let stopped =
        |cx: &VisualTestContext| workspace.read_with(cx, |ws, cx| ws.pane_failed(pane, cx));
    assert_eq!(
        moves(&service, "waiting_approval", Value::Null, &mut cx),
        [Alert::NeedsYou]
    );
    assert_eq!(status(&cx), Some(TabStatus::NeedsYou));
    assert_eq!(
        moves(&service, "paused", json!("Time ran out"), &mut cx),
        [Alert::NeedsYou]
    );
    assert!(stopped(&cx));
    assert_eq!(moves(&service, "running", Value::Null, &mut cx), []);
    // Found on the way back from a lost service: not told.
    service.borrow_mut().1 = false;
    settle(&mut cx);
    service.borrow_mut().1 = true;
    assert_eq!(
        moves(&service, "waiting_approval", Value::Null, &mut cx),
        []
    );
    assert_eq!(moves(&service, "running", Value::Null, &mut cx), []);
    assert_eq!(
        moves(&service, "completed", Value::Null, &mut cx),
        [Alert::TurnEnded]
    );
    assert_eq!(status(&cx), Some(TabStatus::DoneUnseen));
}

#[gpui_kit::test]
fn another_machines_waiting_run_marks_its_row_not_this_workspace(cx: &mut TestAppContext) {
    let (workspace, mut cx, root) = open(cx);
    let template = json!({"entry":"gate","limits":{"maxAttemptsPerNode":3},"nodes":[
        {"id":"gate","type":"approval","next":{"approved":"end"}},{"id":"end"}]});
    let run = json!({"id":"a","seq":3,"attempts":{},"artifacts":{},
        "run":{"goal":"Goal a","status":"waiting_approval","node":"gate","template":template,
            "repository":{"root":"/srv/app","head":"a","branch":"topic"}}});
    fake::set_at("me@zeno", move |method, _| {
        Ok(match method {
            "templates.catalog" => json!([{"slug":"draft","version":1,"builtin":false}]),
            "templates.get" => template.clone(),
            "runs.list" => json!([{"id":"a","goal":"Goal a","status":"waiting_approval"}]),
            "runs.get" => run.clone(),
            "runs.events" => json!([]),
            _ => return Err(Error::Invalid),
        })
    });
    let pane = SavedPane {
        kind: PaneKind::Workflow,
        cwd: root.clone(),
        path: None,
        session: None,
        title: None,
        served: None,
        run: Some("a".into()),
        machine: Some("ssh://me@zeno".into()),
        repository: Some("/srv/app".into()),
        draft: None,
    };
    let id = cx.update(|window, cx| {
        workspace.update(cx, |ws, cx| {
            let id = ws.restore_pane_in_space(0, &pane, window, cx).unwrap();
            ws.push_pane_tab(id, window, cx);
            id
        })
    });
    settle(&mut cx);
    settle(&mut cx);
    // The window's next title poll.
    cx.update(|_, cx| workspace.update(cx, |ws, cx| ws.refresh_titles(cx)));
    workspace.read_with(&cx, |ws, _| {
        assert_eq!(ws.workflow_tone(id), Some(Tone::Waiting));
        assert_eq!(ws.space_activity(&ws.spaces[0]).needs_you, 0);
    });
}

/// A finished Implementation run "a" of `root` that delivered its branch.
fn serve_delivered(root: String) -> Rc<RefCell<Vec<String>>> {
    let asked = Rc::new(RefCell::new(Vec::new()));
    let seen = asked.clone();
    let template = json!({"implementation":true,"entry":"implement",
        "limits":{"maxAttemptsPerNode":1},"nodes":[
        {"id":"implement","type":"implementation","next":{"success":"done"}},
        {"id":"done","type":"terminal"}]});
    let run: Value = json!({"id":"a","seq":3,"attempts":{},"artifacts":{},
        "run":{"goal":"Goal a","status":"completed","node":"done","template":template,
            "repository":{"root":root,"head":"base1","branch":"main"}},
        "implementation":{"branch":"gw/a","approved":"done2","phases":[]}});
    let answer = move |method: &str, params: &Value| {
        seen.borrow_mut().push(method.to_owned());
        Ok(match method {
            "templates.catalog" => json!([]),
            "templates.get" => template.clone(),
            "runs.list" => json!([{"id":"a","goal":"Goal a","status":"completed"}]),
            "runs.get" if params["id"] == "a" => run.clone(),
            "runs.events" => json!([]),
            _ => return Err(Error::Invalid),
        })
    };
    let remote = answer.clone();
    fake::set(answer);
    fake::set_at("me@zeno", remote.clone());
    fake::set_at("SHA256:studio", remote);
    asked
}

fn workflow_tab(
    workspace: &Entity<Workspace>,
    root: &std::path::Path,
    there: Option<(&str, &str)>,
    cx: &mut VisualTestContext,
) -> PaneId {
    let pane = SavedPane {
        kind: PaneKind::Workflow,
        cwd: root.to_owned(),
        path: None,
        session: None,
        title: None,
        served: None,
        run: Some("a".into()),
        machine: there.map(|(machine, _)| machine.into()),
        repository: there.map(|(_, folder)| folder.into()),
        draft: None,
    };
    let id = cx.update(|window, cx| {
        cx.set_global(crate::features::session::InertTestBackend(
            Default::default(),
        ));
        workspace.update(cx, |ws, cx| {
            let id = ws.restore_pane_in_space(0, &pane, window, cx).unwrap();
            ws.push_pane_tab(id, window, cx);
            id
        })
    });
    settle(cx);
    id
}

/// The chats beside `workflow` in its tab, with their request not sent yet.
fn chats(
    workspace: &Entity<Workspace>,
    workflow: PaneId,
    cx: &VisualTestContext,
) -> Vec<(PaneId, Entity<SessionView>)> {
    workspace.read_with(cx, |ws, _| {
        let tabs = &ws.spaces[0].tabs;
        let tab = tabs.iter().find(|tab| tab.state.contains(&workflow));
        let leaves = tab.unwrap().leaves().into_iter();
        leaves
            .filter_map(|id| Some((id, ws.panes[&id].session.clone()?)))
            .collect()
    })
}

fn taken(chat: &Entity<SessionView>, cx: &mut VisualTestContext) -> String {
    let taken = chat.update(cx, |chat, cx| chat.took_request(cx));
    settle(cx);
    taken.expect("no request")
}

fn press(cx: &mut VisualTestContext, id: &'static str) {
    let at = cx
        .debug_bounds(id)
        .unwrap_or_else(|| panic!("missing {id}"));
    cx.simulate_click(at.center(), Modifiers::none());
    settle(cx);
}

#[gpui_kit::test]
fn a_finished_runs_chat_is_one_real_chat_beside_it_until_closed(cx: &mut TestAppContext) {
    let (workspace, mut cx, root) = open(cx);
    let asked = serve_delivered(root.to_string_lossy().into_owned());
    let workflow = workflow_tab(&workspace, &root, None, &mut cx);
    assert!(chats(&workspace, workflow, &cx).is_empty());

    press(&mut cx, "next-input");
    cx.simulate_input("create the PR");
    settle(&mut cx);
    press(&mut cx, "next-send");
    let [(pane, chat)] = chats(&workspace, workflow, &cx).try_into().ok().unwrap();
    assert_eq!(chat.read_with(&cx, |c, _| c.cwd().clone()), root);
    // The words stay here until the chat has them.
    assert!(cx.debug_bounds("next-waiting").is_some());
    // Pressed again before that: still one chat and one first message.
    press(&mut cx, "next-send");
    assert_eq!(chats(&workspace, workflow, &cx).len(), 1);
    // Another request does not replace the one it has not sent.
    press(&mut cx, "next-merge");
    assert!(cx.debug_bounds("next-failed").is_some());
    let first = taken(&chat, &mut cx);
    assert!(cx.debug_bounds("next-failed").is_none());
    assert!(first.starts_with("create the PR\n\n---\n"), "{first}");
    assert!(first.contains("Delivered: gw/a at done2"), "{first}");

    // Its composer takes over: the run keeps the next steps and the way there.
    assert!(cx.debug_bounds("next-input").is_none());
    assert!(cx.debug_bounds("next-go").is_some());
    press(&mut cx, "next-merge");
    assert_eq!(chats(&workspace, workflow, &cx).len(), 1);
    let next = taken(&chat, &mut cx);
    assert!(next.starts_with("Merge the branch gw/a"), "{next}");
    assert!(!next.contains("run-context"), "the facts go once: {next}");
    press(&mut cx, "next-go");
    assert_eq!(
        workspace.read_with(&cx, |ws, _| ws.focused_pane()),
        Some(pane)
    );

    // The app restarted: the restored chat is still the run's.
    let kept = saved(&workspace, pane, &cx);
    let pane = workspace.update_in(&mut cx, |ws, window, cx| {
        ws.close_pane(pane, window, cx);
        cx.set_global(crate::features::workflows::RunChats::default());
        let id = ws.restore_pane_in_space(0, &kept, window, cx).unwrap();
        ws.put_beside(workflow, id, window, cx);
        id
    });
    settle(&mut cx);
    press(&mut cx, "next-merge");
    let [(same, chat)] = chats(&workspace, workflow, &cx).try_into().ok().unwrap();
    assert_eq!(same, pane);
    // It is told of the run again, once: it may never have got it.
    assert!(taken(&chat, &mut cx).contains("run-context"));
    press(&mut cx, "next-pr");
    assert!(!taken(&chat, &mut cx).contains("run-context"));
    // Closed: the input is back and opens a new one, with the facts again.
    cx.update(|window, cx| workspace.update(cx, |ws, cx| ws.close_pane(pane, window, cx)));
    drop(chat);
    settle(&mut cx);
    press(&mut cx, "next-merge");
    let [(new, chat)] = chats(&workspace, workflow, &cx).try_into().ok().unwrap();
    assert_ne!(new, pane);
    assert!(taken(&chat, &mut cx).contains("run-context"));
    // The run was only read.
    for method in asked.borrow().iter() {
        assert!(
            !method.contains("create") && !method.contains("respond"),
            "{method}"
        );
    }
}

/// The actions a service was asked for, with what was sent.
type Asked = Rc<RefCell<Vec<(String, Value)>>>;

/// A Planning run "a" of `root` that waits for the answers to two questions,
/// and what is asked of it. Once answered, it works.
fn serve_asking(root: String) -> Asked {
    let asked = Rc::new(RefCell::new(Vec::new()));
    let seen = asked.clone();
    let template = json!({"planning":true,"repository":"read","entry":"clarify",
        "limits":{"maxAttemptsPerNode":3},"nodes":[
        {"id":"clarify","type":"agent","next":{"success":"end"}},
        {"id":"end","type":"terminal"}]});
    let run = json!({"id":"a","seq":3,"attempts":{},"artifacts":{},"nextTurns":0,
        "questions":["Which store? (a) SQLite; (b) files","How long are runs kept?"],
        "run":{"goal":"Goal a","status":"waiting_approval","node":"clarify","template":template,
            "repository":{"root":root,"head":"base1","branch":"main"}}});
    let run = Rc::new(RefCell::new(run));
    fake::set(move |method: &str, params: &Value| {
        if params["key"].is_string() {
            let mut said = params.clone();
            said.as_object_mut().unwrap().remove("key");
            seen.borrow_mut().push((method.to_owned(), said));
            let mut run = run.borrow_mut();
            run["seq"] = json!(run["seq"].as_u64().unwrap() + 1);
            run["questions"] = json!([]);
            run["run"]["status"] = json!("running");
            return Ok(run.clone());
        }
        Ok(match method {
            "templates.catalog" => json!([]),
            "templates.get" => template.clone(),
            "runs.list" => json!([{"id":"a","goal":"Goal a","status":"waiting_approval"}]),
            "runs.get" => run.borrow().clone(),
            "runs.events" => json!([]),
            _ => return Err(Error::Invalid),
        })
    });
    asked
}

/// The chat's agent answers with `text`.
fn replies(chat: &Entity<SessionView>, text: &str, cx: &mut VisualTestContext) {
    let said = json!([{"type":"text","text":text}]);
    let events = [
        json!({"type":"message_start","message":{"role":"assistant","content":said}}),
        json!({"type":"message_end","message":{"role":"assistant","stopReason":"stop",
            "content":said}}),
    ];
    chat.update_in(cx, |chat, window, cx| {
        let events = events.into_iter().map(pi_rpc::Incoming::Event);
        chat.handle_batch(events, window, cx)
    });
    settle(cx);
}

/// A chat beside a run that asks two questions, and the step it was told of.
fn asking(cx: &mut TestAppContext) -> (Entity<SessionView>, String, Asked, VisualTestContext) {
    let (workspace, mut cx, root) = open(cx);
    cx.simulate_resize(size(px(1800.), px(1400.)));
    let asked = serve_asking(root.to_string_lossy().into_owned());
    let workflow = workflow_tab(&workspace, &root, None, &mut cx);
    press(&mut cx, "suggest-0");
    let [(_, chat)] = chats(&workspace, workflow, &cx).try_into().ok().unwrap();
    let said = taken(&chat, &mut cx);
    assert!(
        said.starts_with("Suggest an answer to each question"),
        "{said}"
    );
    assert!(
        said.contains("Open question: How long are runs kept?"),
        "{said}"
    );
    let step = said.split("\"step\":\"").nth(1).unwrap();
    let step = step.split('"').next().unwrap().to_owned();
    (chat, step, asked, cx)
}

fn proposing(step: &str, answers: &str) -> String {
    format!("Keep it simple.\n\n```run-answer\n{{\"step\":\"{step}\",\"answers\":{answers}}}\n```")
}

#[gpui_kit::test]
fn answers_the_chat_proposes_are_sent_by_one_press(cx: &mut TestAppContext) {
    let (chat, step, asked, mut cx) = asking(cx);
    replies(&chat, "Shall I look at the code first?", &mut cx);
    assert!(cx.debug_bounds("proposal").is_none());
    replies(&chat, &proposing(&step, r#"["SQLite",""]"#), &mut cx);
    // One question is still open: it can only be edited.
    assert!(cx.debug_bounds("proposal-send-disabled").is_some());
    assert!(cx.debug_bounds("proposal-why").is_some());
    // The block itself is not shown as code.
    assert!(cx.debug_bounds("code-language").is_none());
    replies(&chat, &proposing(&step, r#"["SQLite","30 days"]"#), &mut cx);
    assert!(asked.borrow().is_empty(), "an agent's words send nothing");
    press(&mut cx, "proposal-send");
    let sent = asked.borrow().clone();
    assert_eq!(sent[0].0, "answers.submit");
    assert_eq!(sent[0].1["answers"], json!(["SQLite", "30 days"]));
    // The step is over: no card can be used any more.
    assert!(cx.debug_bounds("proposal-send").is_none());
    assert!(cx.debug_bounds("proposal-edit").is_none());
    assert!(cx.debug_bounds("proposal-state").is_some());
    let answered = asked
        .borrow()
        .iter()
        .filter(|(m, _)| m == "answers.submit")
        .count();
    assert_eq!(answered, 1);
}

#[gpui_kit::test]
fn proposed_answers_can_be_edited_in_the_step_first(cx: &mut TestAppContext) {
    let (chat, step, asked, mut cx) = asking(cx);
    // Of another step: nothing to press.
    replies(
        &chat,
        &proposing("clarify-0", r#"["SQLite","30 days"]"#),
        &mut cx,
    );
    assert!(cx.debug_bounds("proposal-state").is_some());
    assert!(cx.debug_bounds("proposal-send").is_none());
    assert!(cx.debug_bounds("proposal-edit").is_none());
    replies(&chat, &proposing(&step, r#"["SQLite","30 days"]"#), &mut cx);
    press(&mut cx, "proposal-edit");
    assert!(asked.borrow().is_empty(), "editing sends nothing");
    // The person goes on in the first answer, and sends it from the run.
    cx.simulate_keystrokes("end");
    cx.simulate_input(" 3");
    settle(&mut cx);
    press(&mut cx, "answers.submit");
    let sent = asked.borrow()[0].clone();
    assert_eq!(sent.0, "answers.submit");
    assert_eq!(sent.1["answers"], json!(["SQLite 3", "30 days"]));
}

/// A text run "a" of `root` whose reviewer asked for changes. Sent back, it
/// works again.
fn serve_reviewed(root: String) -> Asked {
    let asked = Rc::new(RefCell::new(Vec::new()));
    let seen = asked.clone();
    let template = json!({"repository":"read","entry":"implement",
        "limits":{"maxAttemptsPerNode":3},"nodes":[
        {"id":"implement","type":"agent","next":{"success":"review"}},
        {"id":"review","type":"agent",
            "next":{"success":"end","changes_requested":"needs_attention"}},
        {"id":"needs_attention","type":"approval","input":"review",
            "next":{"rework":"implement","cancel":"end"}},
        {"id":"end","type":"terminal"}]});
    let run = json!({"id":"a","seq":3,"attempts":{},"artifacts":{"review":"Name the file."},
        "run":{"goal":"Goal a","status":"waiting_approval","node":"needs_attention",
            "template":template,"repository":{"root":root,"head":"base1","branch":"main"}}});
    let run = Rc::new(RefCell::new(run));
    fake::set(move |method: &str, params: &Value| {
        if params["key"].is_string() {
            let mut said = params.clone();
            said.as_object_mut().unwrap().remove("key");
            seen.borrow_mut().push((method.to_owned(), said));
            let mut run = run.borrow_mut();
            run["seq"] = json!(run["seq"].as_u64().unwrap() + 1);
            run["run"]["status"] = json!("running");
            run["run"]["node"] = json!("implement");
            return Ok(run.clone());
        }
        Ok(match method {
            "templates.catalog" => json!([]),
            "templates.get" => template.clone(),
            "runs.list" => json!([{"id":"a","goal":"Goal a","status":"waiting_approval"}]),
            "runs.get" => run.borrow().clone(),
            "runs.events" => json!([]),
            _ => return Err(Error::Invalid),
        })
    });
    asked
}

/// The words drawn inside `id`.
fn worded(cx: &mut VisualTestContext, id: &'static str) -> Vec<String> {
    let at = cx
        .debug_bounds(id)
        .unwrap_or_else(|| panic!("missing {id}"));
    crate::shared::copy::drawn::take();
    cx.update(|window, _| window.refresh());
    settle(cx);
    let mut words: Vec<String> = crate::shared::copy::drawn::take()
        .into_iter()
        .filter(|text| at.contains(&text.bounds.center()))
        .map(|text| text.shown.to_string())
        .collect();
    words.dedup();
    words
}

#[gpui_kit::test]
fn a_note_the_chat_proposes_for_a_reviewed_text_is_sent_once(cx: &mut TestAppContext) {
    let (workspace, mut cx, root) = open(cx);
    cx.simulate_resize(size(px(1800.), px(1400.)));
    let asked = serve_reviewed(root.to_string_lossy().into_owned());
    let workflow = workflow_tab(&workspace, &root, None, &mut cx);
    press(&mut cx, "suggest-0");
    let [(_, chat)] = chats(&workspace, workflow, &cx).try_into().ok().unwrap();
    let said = taken(&chat, &mut cx);
    assert!(
        said.starts_with("Read the review and the text. What should the next version change?"),
        "{said}"
    );
    let step = said.split("\"step\":\"").nth(1).unwrap();
    let step = step.split('"').next().unwrap();
    let reply = format!("```run-answer\n{{\"step\":\"{step}\",\"note\":\"Name the file\"}}\n```");
    replies(&chat, &reply, &mut cx);
    assert_eq!(worded(&mut cx, "proposal-send"), ["Request these changes"]);
    assert!(asked.borrow().is_empty(), "an agent's words send nothing");
    // Editing opens the step's own note box with the text, and sends nothing.
    press(&mut cx, "proposal-edit");
    assert!(cx.debug_bounds("workflow-note").is_some());
    cx.simulate_keystrokes("end");
    cx.simulate_input(" first");
    settle(&mut cx);
    assert!(asked.borrow().is_empty(), "editing sends nothing");
    press(&mut cx, "session-back");
    // The card sends its own note, with the box closed.
    press(&mut cx, "proposal-send");
    let sent = asked.borrow().clone();
    assert_eq!(
        sent[0],
        (
            "approvals.respond".to_owned(),
            json!({"id":"a","seq":3,"decision":"rework","note":"Name the file"})
        )
    );
    let methods: Vec<_> = sent.iter().map(|(method, _)| method.as_str()).collect();
    assert_eq!(methods, ["approvals.respond", "runs.continue"]);
    assert!(cx.debug_bounds("proposal-send").is_none());
}

/// A text run "a" of `root` that waits at its gate, with these routes.
fn serve_gate(root: String, next: Value) {
    let template = json!({"repository":"read","entry":"draft",
        "limits":{"maxAttemptsPerNode":3},"nodes":[
        {"id":"draft","type":"agent","next":{"success":"gate"}},
        {"id":"gate","type":"approval","input":"plan","next":next},
        {"id":"end","type":"terminal"}]});
    let run = json!({"id":"a","seq":3,"attempts":{},"artifacts":{"plan":"Draft"},
        "run":{"goal":"Goal a","status":"waiting_approval","node":"gate",
            "template":template,"repository":{"root":root,"head":"base1","branch":"main"}}});
    fake::set(move |method: &str, _: &Value| {
        Ok(match method {
            "templates.catalog" => json!([]),
            "templates.get" => template.clone(),
            "runs.list" => json!([{"id":"a","goal":"Goal a","status":"waiting_approval"}]),
            "runs.get" => run.clone(),
            "runs.events" => json!([]),
            _ => return Err(Error::Invalid),
        })
    });
}

fn asks_if_good_enough(cx: &mut TestAppContext, next: Value, message: &str) {
    let (workspace, mut cx, root) = open(cx);
    cx.simulate_resize(size(px(1800.), px(1400.)));
    serve_gate(root.to_string_lossy().into_owned(), next);
    let workflow = workflow_tab(&workspace, &root, None, &mut cx);
    press(&mut cx, "suggest-0");
    let [(_, chat)] = chats(&workspace, workflow, &cx).try_into().ok().unwrap();
    let said = taken(&chat, &mut cx);
    assert_eq!(said.split("\n\n---\n").next(), Some(message), "{said}");
}

#[gpui_kit::test]
fn a_gate_that_takes_a_note_is_asked_for_one(cx: &mut TestAppContext) {
    asks_if_good_enough(
        cx,
        json!({"approved":"end","rework":"draft","rejected":"end"}),
        "Is this good enough for the goal? Say what you would change, and propose the \
         note to send.",
    );
}

#[gpui_kit::test]
fn a_gate_that_takes_no_note_is_not_asked_for_one(cx: &mut TestAppContext) {
    asks_if_good_enough(
        cx,
        json!({"approved":"end","rejected":"end"}),
        "Is this good enough for the goal? Say what is wrong or missing, if anything.",
    );
}

/// The size of the tooltip that hovering `id` shows, in points.
fn tooltip(cx: &mut VisualTestContext, id: &'static str) -> (f32, f32) {
    cx.simulate_mouse_move(point(px(1300.), px(800.)), None, Modifiers::none());
    settle(cx);
    let at = cx
        .debug_bounds(id)
        .unwrap_or_else(|| panic!("missing {id}"));
    cx.simulate_mouse_move(at.center(), None, Modifiers::none());
    settle(cx);
    cx.update(|window, cx| {
        window.refresh();
        _ = window.draw(cx);
        let popover: gpui_kit::Background = cx.theme().tokens.popover.into();
        let quads = window.painted_quads().into_iter();
        let shown = quads.filter(|quad| quad.background == popover);
        let sizes = shown.map(|quad| {
            let scale = window.scale_factor();
            let size = quad.bounds.size;
            (size.width.0 / scale, size.height.0 / scale)
        });
        sizes
            .max_by(|a, b| a.0.total_cmp(&b.0))
            .unwrap_or_else(|| panic!("no tooltip over {id}"))
    })
}

#[gpui_kit::test]
fn a_long_title_wraps_in_its_tooltip(cx: &mut TestAppContext) {
    let (workspace, mut cx, root) = open(cx);
    cx.simulate_resize(size(px(1800.), px(1400.)));
    let long = "Make the search of the in-memory tree faster without changing results. ";
    let goal = long.repeat(6);
    let template = json!({"entry":"gate","limits":{"maxAttemptsPerNode":3},"nodes":[
        {"id":"gate","type":"agent","next":{"success":"end"}},{"id":"end"}]});
    let run = json!({"id":"a","seq":3,"attempts":{},"artifacts":{},"attempt":"x",
        "run":{"goal":goal,"status":"running","node":"gate","template":template,
            "repository":{"root":root,"head":"a","branch":"topic"}}});
    fake::set(move |method, _| {
        Ok(match method {
            "templates.catalog" => json!([]),
            "templates.get" => template.clone(),
            "runs.list" => json!([{"id":"a","goal":run["run"]["goal"],"status":"running"}]),
            "runs.get" => run.clone(),
            "runs.events" => json!([]),
            _ => return Err(Error::Invalid),
        })
    });
    let pane = workflow_tab(&workspace, &root, None, &mut cx);
    let rem = cx.update(|window, _| f32::from(window.rem_size()));
    let readable = 420. / 16. * rem;
    let wraps = |(width, height): (f32, f32), id: &str| {
        assert!(width <= readable + 1., "{id}: {width} over {readable}");
        assert!(width > readable * 0.8, "{id}: {width}");
        assert!(height > 3. * rem, "{id}: one line, {height}");
    };
    cx.update(|_, cx| workspace.update(cx, |ws, cx| ws.refresh_titles(cx)));
    settle(&mut cx);
    let title = workspace.read_with(&cx, |ws, _| ws.panes[&pane].title.to_string());
    assert!(title.len() > 300, "{title}");
    // The workflow's row in the list of tabs, and in the narrow rail.
    wraps(tooltip(&mut cx, "sidebar-tab-0-0"), "row");
    cx.update(|window, cx| {
        workspace.update(cx, |ws, cx| ws.toggle_sidebar_compact(cx));
        _ = window.draw(cx);
    });
    settle(&mut cx);
    wraps(tooltip(&mut cx, "sidebar-tab-0-0"), "rail");
}

/// The next `open` the played machine hears.
#[cfg(unix)]
fn next_open(cx: &mut VisualTestContext, incoming: &async_channel::Receiver<Value>) -> Value {
    next_heard(cx, incoming, |record| record["type"] == "open")
}

/// The next record the played machine hears that is `wanted`.
#[cfg(unix)]
fn next_heard(
    cx: &mut VisualTestContext,
    incoming: &async_channel::Receiver<Value>,
    wanted: impl Fn(&Value) -> bool,
) -> Value {
    let deadline = std::time::Instant::now() + Duration::from_secs(5);
    loop {
        cx.run_until_parked();
        match incoming.try_recv() {
            Ok(record) if wanted(&record) => return record,
            Ok(_) => {}
            Err(_) => {
                assert!(std::time::Instant::now() < deadline, "it was not sent");
                std::thread::sleep(Duration::from_millis(5));
            }
        }
    }
}

#[cfg(unix)]
#[gpui_kit::test]
fn another_machines_chat_opens_there_or_says_why_not(cx: &mut TestAppContext) {
    use crate::features::remote::SavedMachine;
    use pi_rpc::remote::{Connection, Stream};

    let (workspace, mut cx, root) = open(cx);
    serve_delivered("/srv/sirius".into());
    cx.executor().allow_parking();
    let dir = crate::TestDir::new();
    let paired = SavedMachine {
        name: "studio".into(),
        host: "127.0.0.1".into(),
        port: 1,
        fingerprint: "SHA256:studio".into(),
    };
    let saved = SavedMachine::over_ssh(
        &gentle_core::remote_machines::SshAddress::parse("ssh://me@zeno").unwrap(),
    );
    let server = saved.fingerprint.clone();
    let (ours, theirs) = std::os::unix::net::UnixStream::pair().unwrap();
    let ours = Connection::plain(Stream::Unix(ours), "studio".into()).unwrap();
    let theirs = Connection::plain(Stream::Unix(theirs), "app".into()).unwrap();
    let (unused, _unused_peer) = std::os::unix::net::UnixStream::pair().unwrap();
    cx.update(|_, cx| {
        crate::features::remote::load(
            Some(dir.0.join("settings.json")),
            Some(dir.0.join("remote")),
            false,
            cx,
        );
        let hello = pi_rpc::remote::plain::hello();
        let unused = Connection::plain(Stream::Unix(unused), "old".into()).unwrap();
        crate::features::remote::serve_machine(paired, unused, &hello, Vec::new(), cx);
        crate::features::remote::serve_machine(saved, ours, &hello, Vec::new(), cx);
    });

    // A machine that runs no server cannot open one: it says so.
    let off = workflow_tab(
        &workspace,
        &root,
        Some(("SHA256:studio", "/srv/sirius")),
        &mut cx,
    );
    assert!(cx.debug_bounds("next-off").is_some());
    assert!(cx.debug_bounds("next-input").is_none() && cx.debug_bounds("next-pr").is_none());
    assert!(chats(&workspace, off, &cx).is_empty());

    let workflow = workflow_tab(&workspace, &root, Some((&server, "/srv/sirius")), &mut cx);
    press(&mut cx, "next-input");
    cx.simulate_input("create the PR");
    settle(&mut cx);
    press(&mut cx, "next-send");
    let incoming = theirs.incoming();
    let request = next_open(&mut cx, &incoming);
    assert_eq!(request["cwd"], "/srv/sirius");
    assert!(
        chats(&workspace, workflow, &cx).is_empty(),
        "never one here"
    );
    press(&mut cx, "next-send");
    assert!(cx.debug_bounds("next-failed").is_none());
    cx.update(|_, cx| {
        let refused = json!({"type":"error","id":request["id"],"message":"no such folder"});
        crate::features::remote::hear(&server, &refused, cx)
    });
    settle(&mut cx);
    assert!(cx.debug_bounds("next-failed").is_some());
    assert!(chats(&workspace, workflow, &cx).is_empty());

    // From here the chat really follows its session.
    cx.update(|_, cx| cx.remove_global::<crate::features::session::InertTestBackend>());
    press(&mut cx, "next-send");
    let request = next_open(&mut cx, &incoming);
    cx.update(|_, cx| {
        let opened = json!({"type":"opened","id":request["id"],"session":"s1"});
        crate::features::remote::hear(&server, &opened, cx)
    });
    settle(&mut cx);
    let [(pane, chat)] = chats(&workspace, workflow, &cx).try_into().ok().unwrap();
    let at = chat
        .read_with(&cx, |c, _| c.remote_session().cloned())
        .unwrap();
    assert_eq!((at.machine, at.session), (server.clone(), "s1".into()));
    let pending = chat.read_with(&cx, |c, _| c.pending_request().map(str::to_owned));
    assert_eq!(pending.as_deref(), Some("create the PR"));

    // The machine shows the session: its agent gets the first message, once.
    let shown = json!({"type":"snapshot","session":"s1","messages":[],"questions":[],
        "state":{"sessionId":"s1","isStreaming":false}});
    cx.update(|_, cx| crate::features::remote::hear(&server, &shown, cx));
    settle(&mut cx);
    let said = next_heard(&mut cx, &incoming, |r| {
        r.to_string().contains("create the PR")
    });
    assert!(said.to_string().contains("run-context"), "{said}");
    assert!(chat.read_with(&cx, |c, _| c.pending_request().is_none()));
    // The app restarted: the chat is still that machine's, which lists it.
    workspace.update_in(&mut cx, |ws, window, cx| {
        ws.close_pane(pane, window, cx);
        cx.set_global(crate::features::workflows::RunChats::default());
        let listed = json!({"type":"sessions","sessions":[{"id":"s1","title":"PR"}]});
        crate::features::remote::hear(&server, &listed, cx)
    });
    settle(&mut cx);
    press(&mut cx, "next-merge");
    let [(_, chat)] = chats(&workspace, workflow, &cx).try_into().ok().unwrap();
    let id = |c: &SessionView| c.remote_session().unwrap().session.clone();
    assert_eq!(chat.read_with(&cx, |c, _| id(c)), "s1");
    assert!(taken(&chat, &mut cx).contains("run-context"));
}
