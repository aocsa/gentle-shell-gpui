use std::{cell::RefCell, rc::Rc, time::Duration};

use gpui_kit::component::WindowExt as _;
use gpui_kit::{Entity, Modifiers, TestAppContext, VisualTestContext, point, px, size};
use serde_json::{Value, json};

use super::view::tests::workspace_window;
use super::{PaneId, PaneKind, SavedPane, Workspace};
use crate::features::workflows::WorkflowsView;
use crate::platform::workflows::{Error, fake};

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
