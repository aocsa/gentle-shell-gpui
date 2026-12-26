use std::{cell::RefCell, rc::Rc, time::Duration};

use gpui_kit::component::WindowExt as _;
use gpui_kit::{Entity, Modifiers, TestAppContext, VisualTestContext, point, px, size};
use serde_json::{Value, json};

use super::render::tests::drawn_workspace;
use super::view::tests::workspace_window;
use super::{PaneId, PaneKind, SavedPane, Workspace};
use crate::features::alerts::fired;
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
