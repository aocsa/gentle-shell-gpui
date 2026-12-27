use super::{Error, WorkflowsView, json};
use crate::platform::workflows::fake;
use gpui_kit::{
    AppContext as _, Entity, Focusable as _, Modifiers, TestAppContext, VisualTestContext, px, size,
};
use serde_json::Value;
use std::{cell::RefCell, rc::Rc, time::Duration};

struct Service {
    runs: Vec<Value>,
    /// The engine names each run's folder in its list.
    roots: bool,
    calls: Vec<String>,
    created: Vec<Value>,
    decided: Vec<Value>,
}

fn template() -> Value {
    json!({"entry":"gate","repository":true,"limits":{"maxAttemptsPerNode":3},"nodes":[
        {"id":"gate","type":"approval","input":"plan","next":{"approved":"end","rejected":"end"}},
        {"id":"end"}]})
}

fn run(id: &str, root: Option<&str>) -> Value {
    let mut run = json!({"goal":format!("Goal {id}"),"status":"waiting_approval","node":"gate",
        "template":template()});
    if let Some(root) = root {
        run["repository"] = json!({"root":root,"head":"a","branch":"topic"});
    }
    json!({"id":id,"seq":3,"attempts":{},"artifacts":{"plan":"Draft text"},
        "history":[{"question":"Why?","answer":"Because"}],"run":run})
}

fn serve(runs: Vec<Value>) -> Rc<RefCell<Service>> {
    let service = Rc::new(RefCell::new(Service {
        runs,
        roots: false,
        calls: vec![],
        created: vec![],
        decided: vec![],
    }));
    let shared = service.clone();
    fake::set(move |method, params| {
        let mut s = shared.borrow_mut();
        s.calls.push(method.into());
        Ok(match method {
            "templates.catalog" => json!([{"slug":"draft","version":1,"builtin":false}]),
            "templates.get" => template(),
            "runs.list" => json!(s.runs.iter().map(|r| {
                let mut row = json!({"id":r["id"],"goal":r["run"]["goal"],
                    "status":r["run"]["status"]});
                if s.roots && let Some(root) = r["run"]["repository"]["root"].as_str() {
                    row["root"] = json!(root);
                }
                row
            }).collect::<Vec<_>>()),
            "runs.get" => s
                .runs
                .iter()
                .find(|r| r["id"] == params["id"])
                .cloned()
                .ok_or(Error::Invalid)?,
            "runs.events" => json!([]),
            "runs.create" => {
                s.created.push(params.clone());
                let new = run("new", params["repository"].as_str());
                s.runs.push(new.clone());
                new
            }
            "approvals.respond" => {
                s.decided.push(params.clone());
                let run = s
                    .runs
                    .iter_mut()
                    .find(|r| r["id"] == params["id"])
                    .ok_or(Error::Invalid)?;
                run["seq"] = json!(4);
                run["run"]["status"] = json!("completed");
                run.clone()
            }
            _ => return Err(Error::Invalid),
        })
    });
    service
}

/// Everything a session may ask by itself.
fn only_reads(service: &Rc<RefCell<Service>>) {
    for method in &service.borrow().calls {
        assert!(
            matches!(
                method.as_str(),
                "templates.catalog"
                    | "templates.get"
                    | "runs.list"
                    | "runs.get"
                    | "runs.events"
                    | "implementation.diff"
                    | "optimization.diff"
            ),
            "{method}"
        );
    }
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

fn click(cx: &mut VisualTestContext, id: &'static str) {
    let at = cx
        .debug_bounds(id)
        .unwrap_or_else(|| panic!("missing {id}"))
        .center();
    cx.simulate_click(at, Modifiers::none());
    settle(cx);
}

fn open<'a>(
    cx: &'a mut TestAppContext,
    root: &str,
    bound: Option<&str>,
    resume: bool,
) -> (Entity<WorkflowsView>, &'a mut VisualTestContext) {
    cx.update(gpui_kit::init);
    let (root, bound) = (root.to_owned(), bound.map(str::to_owned));
    let (view, cx) = cx.add_window_view(|window, cx| {
        WorkflowsView::session(crate::features::workflows::Host::local(), root, bound, resume, window, cx)
    });
    cx.simulate_resize(size(px(1200.), px(1400.)));
    settle(cx);
    (view, cx)
}

fn bound(view: &Entity<WorkflowsView>, cx: &VisualTestContext) -> Option<String> {
    view.read_with(cx, |v, _| v.bound_run().map(str::to_owned))
}

#[gpui_kit::test]
fn a_new_workflow_session_never_attaches_a_run_by_itself(cx: &mut TestAppContext) {
    let dir = crate::TestDir::new();
    let root = dir.0.to_str().unwrap().to_owned();
    let service = serve(vec![run("a", Some(&root))]);
    let (view, cx) = open(cx, &root, None, false);
    assert_eq!(bound(&view, cx), None);
    assert!(cx.debug_bounds("workflow-detail").is_none());
    assert!(cx.debug_bounds("session-input").is_none());
    assert!(cx.debug_bounds("run-a").is_none());
    assert!(cx.debug_bounds("start-disabled").is_some());
    // Templates are edited on the Workflows screen: closing a tab would drop
    // a draft without asking.
    assert!(cx.debug_bounds("workflow-edit").is_none());
    only_reads(&service);

    // The overlay still opens on the run that waits.
    let (overlay, cx) = cx.add_window_view(|window, cx| WorkflowsView::new(root, window, cx));
    settle(cx);
    assert_eq!(bound(&overlay, cx).as_deref(), Some("a"));
}

#[gpui_kit::test]
fn resume_workflow_offers_this_workspaces_runs_and_binds_the_chosen_one(cx: &mut TestAppContext) {
    let dir = crate::TestDir::new();
    let other = crate::TestDir::new();
    let root = dir.0.to_str().unwrap().to_owned();
    let service = serve(vec![
        run("a", Some(&root)),
        run("b", Some(other.0.to_str().unwrap())),
        run("c", None),
    ]);
    let (view, cx) = open(cx, &root, None, true);
    let changes = Rc::new(RefCell::new(0));
    let seen = changes.clone();
    let _watch = cx.update(|_, cx| {
        cx.subscribe(&view, move |_, _: &super::super::super::Changed, _| {
            *seen.borrow_mut() += 1;
        })
    });
    assert_eq!(bound(&view, cx), None);
    assert!(cx.debug_bounds("run-a").is_some());
    assert!(cx.debug_bounds("run-b").is_none());
    // A run without a repository is offered only when asked for.
    assert!(cx.debug_bounds("run-c").is_none());
    click(cx, "session-unplaced");
    assert!(cx.debug_bounds("run-c").is_some());
    assert!(cx.debug_bounds("run-b").is_none());

    click(cx, "run-a");
    assert_eq!(bound(&view, cx).as_deref(), Some("a"));
    assert_eq!(*changes.borrow(), 1);
    assert!(cx.debug_bounds("fold-goal").is_some());
    assert!(cx.debug_bounds("run-a").is_none());
    only_reads(&service);
}

#[gpui_kit::test]
fn a_session_keeps_its_run_through_errors_and_retries(cx: &mut TestAppContext) {
    let dir = crate::TestDir::new();
    let root = dir.0.to_str().unwrap().to_owned();
    let service = serve(vec![run("a", Some(&root))]);
    let (view, cx) = open(cx, &root, Some("gone"), false);
    for _ in 0..2 {
        assert_eq!(bound(&view, cx).as_deref(), Some("gone"));
        assert!(cx.debug_bounds("workflow-detail").is_none());
        assert!(cx.debug_bounds("session-input").is_none());
        assert!(cx.debug_bounds("start-disabled").is_none());
        click(cx, "retry");
    }
    only_reads(&service);
    service.borrow_mut().runs.push(run("gone", Some(&root)));
    settle(cx);
    assert!(cx.debug_bounds("fold-goal").is_some());
    assert_eq!(bound(&view, cx).as_deref(), Some("gone"));
}

#[gpui_kit::test]
fn the_session_is_a_conversation_with_a_rail_that_yields(cx: &mut TestAppContext) {
    let dir = crate::TestDir::new();
    let root = dir.0.to_str().unwrap().to_owned();
    let service = serve(vec![run("a", Some(&root))]);
    let (_, cx) = open(cx, &root, Some("a"), false);
    click(cx, "fold-goal");
    let y = |cx: &mut VisualTestContext, id: &'static str| {
        cx.debug_bounds(id)
            .unwrap_or_else(|| panic!("missing {id}"))
            .top()
    };
    let input = y(cx, "session-input");
    let answer = y(cx, "session-answer");
    let output = y(cx, "output-doc-plan");
    let now = y(cx, "workflow-now");
    assert!(input < answer && answer < output && output < now);
    let actions = cx.debug_bounds("workflow-actions").unwrap();
    assert!(cx.debug_bounds("session-more").is_some());
    for id in ["approved", "rejected"] {
        let button = cx.debug_bounds(id).unwrap_or_else(|| panic!("{id}"));
        assert!(actions.contains(&button.center()), "{id}");
    }
    let rail = cx.debug_bounds("session-rail").unwrap();
    assert!(rail.left() >= cx.debug_bounds("workflows-body").unwrap().right());
    assert!(cx.debug_bounds("session-cost").is_none());
    // The sidebar collapses at every width.
    assert!(cx.debug_bounds("session-progress-toggle").is_some());

    cx.simulate_resize(size(px(500.), px(900.)));
    settle(cx);
    assert!(cx.debug_bounds("session-rail").is_none());
    assert!(cx.debug_bounds("approved").unwrap().right() <= px(500.));
    let toggle = cx.debug_bounds("session-progress-toggle").unwrap();
    assert!(toggle.right() <= px(500.));
    click(cx, "session-progress-toggle");
    let rail = cx.debug_bounds("session-rail").unwrap();
    assert!(rail.right() <= px(500.));
    assert!(rail.size.height > px(100.), "{rail:?}");
    assert!(rail.contains(&cx.debug_bounds("session-pending").unwrap().center()));
    assert!(cx.debug_bounds("approved").is_some());

    cx.simulate_resize(size(px(1200.), px(900.)));
    settle(cx);
    // Opened by hand, it stays open where it moves beside the conversation.
    assert!(cx.debug_bounds("session-rail").unwrap().left() > px(600.));
    only_reads(&service);
}

#[gpui_kit::test]
fn a_new_workflow_session_starts_only_in_its_own_workspace(cx: &mut TestAppContext) {
    let dir = crate::TestDir::new();
    let other = crate::TestDir::new();
    let root = dir.0.to_str().unwrap().to_owned();
    let service = serve(vec![]);
    let (view, cx) = open(cx, &root, None, false);
    let type_in = |cx: &mut VisualTestContext, repository: String| {
        cx.update(|window, cx| {
            view.update(cx, |v, cx| {
                let page = v.page.as_ref().unwrap();
                let field = v.forms[&page.form_key()].repository.clone().unwrap();
                field.update(cx, |s, cx| s.set_value(repository, window, cx));
                v.goal.update(cx, |s, cx| s.set_value("Ship", window, cx));
            })
        });
        settle(cx);
    };
    // Nothing offers what Start would refuse.
    assert!(cx.debug_bounds("workflow-folder-path").is_some());
    assert!(cx.debug_bounds("workflow-folder-change").is_none());
    type_in(cx, other.0.to_str().unwrap().into());
    // Another folder all the same can be put right.
    assert!(cx.debug_bounds("workflow-folder-change").is_some());
    click(cx, "start-ready");
    assert!(service.borrow().created.is_empty());
    let refused = cx.debug_bounds("session-elsewhere").expect("the refusal");
    let icon = cx.debug_bounds("notice-icon-warning").expect("its icon");
    assert!(refused.contains(&icon.center()), "{refused:?} {icon:?}");
    assert_eq!(bound(&view, cx), None);

    type_in(cx, root.clone());
    click(cx, "start-ready");
    assert_eq!(service.borrow().created.len(), 1);
    assert_eq!(service.borrow().created[0]["repository"], root.as_str());
    assert_eq!(bound(&view, cx).as_deref(), Some("new"));
    assert!(cx.debug_bounds("fold-goal").is_some());
    assert!(cx.debug_bounds("session-elsewhere").is_none());
}

#[gpui_kit::test]
fn the_conversation_sends_each_decision_and_publication_once(cx: &mut TestAppContext) {
    let dir = crate::TestDir::new();
    let root = dir.0.to_str().unwrap().to_owned();
    let mut pull = run("p", Some(&root));
    pull["run"]["node"] = json!("open-pr");
    pull["run"]["template"] = json!({"entry":"open-pr","limits":{"maxAttemptsPerNode":3},"nodes":[
        {"id":"open-pr","type":"approval","next":{"publish":"publish","rejected":"end"}},
        {"id":"publish","type":"publish","next":{"success":"end"}},{"id":"end"}]});
    pull["publication"] = json!({"host":"github.com","repo":"a/b","remote":"origin",
        "branch":"topic","head":"abc","base":"main","title":"Test","draft":true,"commits":1,
        "review":"skip","bodySha256":"digest"});
    pull["publicationHash"] = json!("shown");
    pull["publicationBody"] = json!("# Body");
    let service = serve(vec![run("a", Some(&root)), pull]);
    let (view, cx) = open(cx, &root, Some("a"), false);
    // A second press before the answer lands sends nothing more.
    let at = cx.debug_bounds("approved").unwrap().center();
    cx.simulate_click(at, Modifiers::none());
    cx.simulate_click(at, Modifiers::none());
    settle(cx);
    let sent = |i: usize| {
        let s = service.borrow();
        let p = &s.decided[i];
        (
            p["id"].clone(),
            p["seq"].clone(),
            p["decision"].clone(),
            p["hash"].clone(),
        )
    };
    assert_eq!(service.borrow().decided.len(), 1);
    assert_eq!(
        sent(0),
        (json!("a"), json!(3), json!("approved"), Value::Null)
    );
    assert!(cx.debug_bounds("approved").is_none());

    // Publishing keeps its two steps: the preview, then the confirmation.
    cx.update(|_, cx| view.update(cx, |v, cx| v.open_run("p".into(), cx)));
    settle(cx);
    click(cx, "publish");
    assert_eq!(service.borrow().decided.len(), 1);
    assert!(cx.debug_bounds("workflow-destination").is_some());
    click(cx, "publish");
    assert_eq!(service.borrow().decided.len(), 2);
    assert_eq!(
        sent(1),
        (json!("p"), json!(3), json!("publish"), json!("shown"))
    );
}

#[gpui_kit::test]
fn the_workflows_screen_still_edits_templates(cx: &mut TestAppContext) {
    cx.update(gpui_kit::init);
    serve(vec![]);
    let (_, cx) = cx.add_window_view(|window, cx| WorkflowsView::new("/w".into(), window, cx));
    cx.simulate_resize(size(px(1200.), px(1400.)));
    settle(cx);
    assert!(cx.debug_bounds("workflow-edit").is_some());
}

#[gpui_kit::test]
fn a_saved_title_never_names_another_run(cx: &mut TestAppContext) {
    let dir = crate::TestDir::new();
    let root = dir.0.to_str().unwrap().to_owned();
    serve(vec![]);
    let (view, cx) = open(cx, &root, Some("gone"), false);
    let title = |cx: &VisualTestContext| view.read_with(cx, |v, cx| v.session_title(cx));
    cx.update(|_, cx| view.update(cx, |v, _| v.set_saved_title(Some("Saved goal".into()))));
    assert_eq!(title(cx), "Saved goal");
    // A link to a follow-up run that can't be read.
    cx.update(|_, cx| view.update(cx, |v, cx| v.open_run("lost".into(), cx)));
    settle(cx);
    assert_eq!(bound(&view, cx).as_deref(), Some("lost"));
    assert_eq!(title(cx), "Workflow");
}

#[gpui_kit::test]
fn the_rail_names_only_the_agents_the_service_reports(cx: &mut TestAppContext) {
    let dir = crate::TestDir::new();
    let root = dir.0.to_str().unwrap().to_owned();
    let mut building = run("i", Some(&root));
    building["run"]["status"] = json!("running");
    building["implementation"] = json!({"agents":[
        {"action":"1","type":"implement","task":"a"},
        {"action":"2","type":"review","reviewer":"race"},
        {"action":"3","type":"check"}]});
    let service = serve(vec![building.clone()]);
    let (view, cx) = open(cx, &root, Some("i"), false);
    let says = |cx: &VisualTestContext, value: &Value| {
        let snapshot = serde_json::from_value(value.clone()).unwrap();
        view.read_with(cx, |v, cx| v.agents(&snapshot, cx))
    };
    // Its tab shows it working, though no single attempt is open.
    assert_eq!(view.read_with(cx, |v, _| v.session_state()), (true, false));
    assert_eq!(says(cx, &building), ["2 running"]);
    let mut idle = building.clone();
    idle["implementation"]["agents"] = json!([]);
    assert!(says(cx, &idle).is_empty());
    // An optimization's agents work in change runs its state does not name.
    let mut optimizing = run("o", Some(&root));
    optimizing["run"]["status"] = json!("running");
    optimizing["optimization"] = json!({"stage":"build"});
    assert!(says(cx, &optimizing).is_empty());
    optimizing["run"]["status"] = json!("completed");
    assert!(says(cx, &optimizing).is_empty());
    assert!(service.borrow().created.is_empty());
}

#[gpui_kit::test]
fn a_narrow_header_keeps_the_progress_toggle_at_a_large_interface(cx: &mut TestAppContext) {
    let dir = crate::TestDir::new();
    let root = dir.0.to_str().unwrap().to_owned();
    serve(vec![run("a", Some(&root))]);
    let (_, cx) = open(cx, &root, Some("a"), false);
    for (rem, width) in [(12.8, 260.), (16., 320.), (24., 420.), (24., 320.)] {
        cx.update(|window, _| window.set_rem_size(px(rem)));
        cx.simulate_resize(size(px(width), px(900.)));
        settle(cx);
        let toggle = cx.debug_bounds("session-progress-toggle").unwrap();
        assert!(toggle.right() <= px(width), "{rem} {width}: {toggle:?}");
        assert!(toggle.size.width > px(rem), "{rem} {width}: {toggle:?}");
        // The run keeps a readable name.
        let title = cx.debug_bounds("session-title").unwrap();
        assert!(title.size.width >= px(rem * 4.), "{rem} {width}: {title:?}");
        assert!(title.right() <= px(width), "{rem} {width}: {title:?}");
    }
}

#[gpui_kit::test]
fn new_and_resume_are_chosen_from_the_keyboard(cx: &mut TestAppContext) {
    let dir = crate::TestDir::new();
    let root = dir.0.to_str().unwrap().to_owned();
    let service = serve(vec![run("a", Some(&root))]);
    cx.update(gpui_kit::init);
    let built = Rc::new(RefCell::new(None));
    let slot = built.clone();
    let opening = cx.update(|cx| {
        gpui_kit::open_window(gpui_kit::WindowOptions::default(), cx, move |window, cx| {
            let view =
                cx.new(|cx| WorkflowsView::session(crate::features::workflows::Host::local(), root.clone(), None, false, window, cx));
            *slot.borrow_mut() = Some(view.clone());
            view
        })
    });
    let (handle, _) = cx.foreground_executor().block_test(opening).unwrap();
    let view: Entity<WorkflowsView> = built.borrow().clone().unwrap();
    let mut cx = VisualTestContext::from_window(handle, cx);
    let cx = &mut cx;
    cx.simulate_resize(size(px(1200.), px(1400.)));
    settle(cx);
    cx.update(|window, cx| view.focus_handle(cx).focus(window, cx));
    settle(cx);
    let title = |cx: &mut VisualTestContext| view.read_with(cx, |v, cx| v.session_title(cx));
    let (new, resume) = cx.update(|_, cx| {
        let text = crate::shared::language::text;
        (
            text(cx, "workflows.session.new"),
            text(cx, "workflows.session.resume"),
        )
    });
    assert_eq!(title(cx), new);

    // Tab reaches the control, and → chooses Resume.
    for _ in 0..4 {
        cx.simulate_keystrokes("tab");
        settle(cx);
        cx.simulate_keystrokes("right");
        settle(cx);
        if title(cx) == resume {
            break;
        }
    }
    assert_eq!(title(cx), resume);
    cx.simulate_keystrokes("right");
    settle(cx);
    assert_eq!(title(cx), resume);
    cx.simulate_keystrokes("left");
    settle(cx);
    assert_eq!(title(cx), new);
    assert_eq!(bound(&view, cx), None);
    only_reads(&service);
}

#[gpui_kit::test]
fn a_new_workflow_asks_for_no_run(cx: &mut TestAppContext) {
    let service = serve(vec![run("a", Some("/code/sirius"))]);
    let (_, cx) = open(cx, "/code/sirius", None, false);
    assert!(cx.debug_bounds("start-disabled").is_some());
    let calls = &service.borrow().calls;
    for method in ["runs.list", "runs.get"] {
        assert!(!calls.iter().any(|m| m == method), "{method}: {calls:?}");
    }
}

#[gpui_kit::test]
fn an_engine_that_names_folders_is_asked_for_no_run(cx: &mut TestAppContext) {
    let dir = crate::TestDir::new();
    let other = crate::TestDir::new();
    let root = dir.0.to_str().unwrap().to_owned();
    let service = serve(vec![
        run("a", Some(&root)),
        run("b", Some(other.0.to_str().unwrap())),
    ]);
    service.borrow_mut().roots = true;
    let (_, cx) = open(cx, &root, None, true);
    assert!(cx.debug_bounds("run-a").is_some());
    assert!(cx.debug_bounds("run-b").is_none());
    assert!(!service.borrow().calls.iter().any(|m| m == "runs.get"));
    only_reads(&service);
}
