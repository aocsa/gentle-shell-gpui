// Sessions on another machine. A scripted service stands for each one; this
// computer's records whatever reaches it, which must be nothing.
use super::{Error, WorkflowsView, json};
use crate::features::workflows::Host;
use crate::platform::workflows::{Failure, fake};
use gpui_kit::{Entity, Modifiers, TestAppContext, VisualTestContext, px, size};
use serde_json::Value;
use std::{cell::RefCell, rc::Rc, time::Duration};

#[derive(Default)]
struct Service {
    runs: Vec<Value>,
    calls: Vec<(String, Value)>,
    /// Every call answers this instead.
    down: Option<Failure>,
    /// The next approval is taken, and its answer never comes.
    lose: bool,
}

impl Service {
    fn count(&self, method: &str) -> usize {
        self.calls.iter().filter(|(m, _)| m == method).count()
    }
}

fn template() -> Value {
    json!({"entry":"gate","repository":true,"limits":{"maxAttemptsPerNode":3},"nodes":[
        {"id":"gate","type":"approval","input":"plan","next":{"approved":"end","rejected":"end"}},
        {"id":"end"}]})
}

fn run(id: &str, goal: &str, root: &str) -> Value {
    json!({"id":id,"seq":3,"attempts":{},"artifacts":{"plan":"Draft text"},
        "run":{"goal":goal,"status":"waiting_approval","node":"gate","template":template(),
            "repository":{"root":root,"head":"a","branch":"topic"}}})
}

fn answer(service: &mut Service, method: &str, params: &Value) -> Result<Value, Error> {
    service.calls.push((method.into(), params.clone()));
    if let Some(failure) = &service.down {
        return Err(Error::Remote(failure.clone()));
    }
    Ok(match method {
        "templates.catalog" => json!([{"slug":"draft","version":1,"builtin":false}]),
        "templates.get" => template(),
        "runs.list" => json!(
            service
                .runs
                .iter()
                .map(|r| json!({"id":r["id"],"goal":r["run"]["goal"],"status":r["run"]["status"]}))
                .collect::<Vec<_>>()
        ),
        "runs.get" => service
            .runs
            .iter()
            .find(|r| r["id"] == params["id"])
            .cloned()
            .ok_or(Error::Invalid)?,
        "runs.events" => json!([]),
        "answers.submit" | "runs.continue" => {
            let run = service
                .runs
                .iter_mut()
                .find(|r| r["id"] == params["id"])
                .ok_or(Error::Invalid)?;
            if method == "answers.submit" {
                run["seq"] = json!(4);
                run["run"]["status"] = json!("running");
                run.as_object_mut().unwrap().remove("questions");
            }
            run.clone()
        }
        "runs.create" => {
            let root = params["repository"].as_str().unwrap_or_default();
            let new = run("new", "New goal", root);
            service.runs.push(new.clone());
            new
        }
        "approvals.respond" => {
            let run = service
                .runs
                .iter_mut()
                .find(|r| r["id"] == params["id"])
                .ok_or(Error::Invalid)?;
            run["seq"] = json!(4);
            run["run"]["status"] = json!("completed");
            if std::mem::take(&mut service.lose) {
                return Err(Error::Remote(Failure::Lost));
            }
            run.clone()
        }
        _ => return Err(Error::Invalid),
    })
}

fn machine(destination: &str, runs: Vec<Value>) -> Rc<RefCell<Service>> {
    let service = Rc::new(RefCell::new(Service {
        runs,
        ..Default::default()
    }));
    let shared = service.clone();
    fake::set_at(destination, move |method, params| {
        answer(&mut shared.borrow_mut(), method, params)
    });
    service
}

/// This computer's service, which a remote session must never ask.
fn here() -> Rc<RefCell<Service>> {
    let service = Rc::new(RefCell::new(Service::default()));
    let shared = service.clone();
    fake::set(move |method, params| answer(&mut shared.borrow_mut(), method, params));
    service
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
    id: &str,
    bound: Option<&str>,
    resume: bool,
) -> (Entity<WorkflowsView>, &'a mut VisualTestContext) {
    cx.update(gpui_kit::init);
    let (id, bound) = (id.to_owned(), bound.map(str::to_owned));
    let (view, cx) = cx.add_window_view(|window, cx| {
        let host = Host::machine(&id);
        WorkflowsView::session(host, "/srv/sirius".into(), bound, resume, window, cx)
    });
    cx.simulate_resize(size(px(1200.), px(1400.)));
    settle(cx);
    (view, cx)
}

#[gpui_kit::test]
fn two_machines_with_the_same_run_stay_apart(cx: &mut TestAppContext) {
    let local = here();
    let one = machine("me@one", vec![run("a", "Goal one", "/srv/sirius")]);
    let two = machine("me@two", vec![run("a", "Goal two", "/srv/sirius")]);
    cx.update(gpui_kit::init);
    let other = cx.add_window(|window, cx| {
        let host = Host::machine("ssh://me@two");
        let root = "/srv/sirius".to_owned();
        WorkflowsView::session(host, root, Some("a".into()), false, window, cx)
    });
    let (view, cx) = open(cx, "ssh://me@one", Some("a"), false);
    view.read_with(cx, |v, _| assert_eq!(v.run_title().as_deref(), Some("Goal one")));
    other
        .read_with(cx, |v, _| {
            assert_eq!(v.run_title().as_deref(), Some("Goal two"))
        })
        .unwrap();
    view.read_with(cx, |v, cx| {
        let s = v.shown_run().unwrap();
        let context = v.context_line(Some(s), cx).unwrap();
        assert!(context.ends_with(" in sirius on one"), "{context}");
        let machine = v.about(s, &[], cx);
        let machine = machine.iter().find(|fact| fact.id == "about-machine");
        assert_eq!(machine.unwrap().lines, ["one", "ssh://me@one"]);
    });
    click(cx, "approved");
    assert_eq!(one.borrow().count("approvals.respond"), 1);
    assert_eq!(two.borrow().count("approvals.respond"), 0);
    assert!(local.borrow().calls.is_empty());
}

#[gpui_kit::test]
fn a_lost_approval_is_sent_once_and_the_run_read_again(cx: &mut TestAppContext) {
    let local = here();
    let zeno = machine("me@zeno", vec![run("a", "Goal", "/srv/sirius")]);
    zeno.borrow_mut().lose = true;
    let (view, cx) = open(cx, "ssh://me@zeno", Some("a"), false);
    let reads = zeno.borrow().count("runs.get");
    click(cx, "approved");
    // Said, with no way to send it again: only to read and decide anew.
    assert!(cx.debug_bounds("workflow-trouble").is_some());
    assert!(cx.debug_bounds("retry").is_none());
    assert!(zeno.borrow().count("runs.get") > reads);
    cx.update(|window, cx| view.update(cx, |v, cx| v.send(None, window, cx)));
    for _ in 0..10 {
        settle(cx);
    }
    assert_eq!(zeno.borrow().count("approvals.respond"), 1);
    assert!(local.borrow().calls.is_empty());
}

#[gpui_kit::test]
fn a_silent_machine_keeps_the_last_state_and_is_asked_less_often(cx: &mut TestAppContext) {
    let local = here();
    let zeno = machine("me@zeno", vec![run("a", "Goal", "/srv/sirius")]);
    let (view, cx) = open(cx, "ssh://me@zeno", Some("a"), false);
    assert!(cx.debug_bounds("approved").is_some());
    zeno.borrow_mut().down = Some(Failure::Unreachable(String::new()));
    settle(cx);
    assert!(cx.debug_bounds("session-offline").is_some());
    assert!(cx.debug_bounds("workflow-connection").is_some());
    assert!(cx.debug_bounds("approved").is_none(), "deciding while away");
    view.read_with(cx, |v, _| assert_eq!(v.run_title().as_deref(), Some("Goal")));
    let asked = zeno.borrow().count("runs.get");
    for _ in 0..20 {
        settle(cx);
    }
    // A minute of polls, asked with a growing delay.
    let more = zeno.borrow().count("runs.get") - asked;
    assert!((1..=8).contains(&more), "{more}");
    zeno.borrow_mut().down = None;
    click(cx, "session-retry");
    assert!(cx.debug_bounds("approved").is_some());
    assert_eq!(zeno.borrow().count("approvals.respond"), 0);
    assert!(local.borrow().calls.is_empty());
}

#[gpui_kit::test]
fn every_reason_a_machine_has_no_workflows_is_said_with_its_name(cx: &mut TestAppContext) {
    let local = here();
    let zeno = machine("me@zeno", vec![]);
    zeno.borrow_mut().down = Some(Failure::NotInstalled);
    let (view, cx) = open(cx, "ssh://me@zeno", None, false);
    assert!(cx.debug_bounds("workflow-trouble").is_some());
    assert!(cx.debug_bounds("retry").is_some());
    assert!(cx.debug_bounds("start-disabled").is_none(), "a launcher");
    let mut said = std::collections::BTreeSet::new();
    for (failure, words) in [
        (Failure::Unreachable("timed out".into()), "Can't connect"),
        (Failure::NotInstalled, "isn't installed"),
        (Failure::NotRunning("no socket".into()), "isn't running"),
        (Failure::Incompatible(Some(2)), "another version"),
    ] {
        let line = view.read_with(cx, |v, cx| v.say(&Error::Remote(failure), cx));
        assert!(line.contains(words) && line.contains("zeno"), "{line}");
        assert!(line.contains("Retry"), "{line}");
        said.insert(line);
    }
    assert_eq!(said.len(), 4);
    zeno.borrow_mut().down = None;
    click(cx, "retry");
    assert!(cx.debug_bounds("start-disabled").is_some());

    // Paired and tailnet machines have no SSH route. Script the missing
    // server too, so the test never depends on the host's bridge.
    for id in ["SHA256:abc", "tailscale://box:47471"] {
        fake::set_at(id, |_, _| Err(Error::Remote(Failure::NoServer)));
    }
    for (id, words) in [
        ("SHA256:abc", "isn't registered over SSH"),
        ("tailscale://box:47471", "isn't registered over SSH"),
        ("ssh://me@box(1)", "won't pass the SSH address"),
    ] {
        let calls = zeno.borrow().calls.len();
        let (view, window) = cx.add_window_view(|window, cx| {
            let host = Host::machine(id);
            WorkflowsView::session(host, String::new(), None, false, window, cx)
        });
        settle(window);
        view.read_with(window, |v, cx| {
            let error = v.poll_error.as_ref().expect(id);
            assert!(v.say(error, cx).contains(words), "{}", v.say(error, cx));
        });
        assert!(zeno.borrow().calls.len() >= calls);
    }
    assert!(local.borrow().calls.is_empty());
}

#[gpui_kit::test]
fn a_remote_launcher_starts_in_the_machines_folder(cx: &mut TestAppContext) {
    let local = here();
    let zeno = machine("me@zeno", vec![]);
    let (view, cx) = open(cx, "ssh://me@zeno", None, false);
    assert!(cx.debug_bounds("workflow-folder").is_some());
    assert!(cx.debug_bounds("session-context").is_some());
    cx.update(|window, cx| {
        view.update(cx, |v, cx| {
            v.goal.update(cx, |s, cx| s.set_value("Plan", window, cx))
        })
    });
    settle(cx);
    click(cx, "start-ready");
    let created = zeno
        .borrow()
        .calls
        .iter()
        .find(|(method, _)| method == "runs.create")
        .map(|(_, params)| params.clone())
        .expect("nothing was started");
    assert_eq!(created["repository"], "/srv/sirius");
    view.read_with(cx, |v, _| {
        assert_eq!(v.bound_run(), Some("new"));
        assert_eq!(v.machine(), Some("ssh://me@zeno"));
        assert_eq!(v.repository().as_deref(), Some("/srv/sirius"));
    });
    assert!(local.borrow().calls.is_empty());
}

#[gpui_kit::test]
fn a_machine_lists_the_folders_runs_and_others_on_request(cx: &mut TestAppContext) {
    let local = here();
    let _zeno = machine(
        "me@zeno",
        vec![
            run("a", "Here", "/srv/sirius/"),
            // Only as spelled: nothing here resolves a remote path.
            run("b", "There", "/srv/other"),
        ],
    );
    let (view, cx) = open(cx, "ssh://me@zeno", None, true);
    assert!(cx.debug_bounds("run-a").is_some());
    assert!(cx.debug_bounds("run-b").is_none());
    click(cx, "session-other-folders");
    click(cx, "run-b");
    view.read_with(cx, |v, _| {
        assert_eq!(v.bound_run(), Some("b"));
        assert_eq!(v.repository().as_deref(), Some("/srv/other"));
    });
    assert!(local.borrow().calls.is_empty());
}

#[gpui_kit::test]
fn answers_and_the_continue_both_go_to_their_machine(cx: &mut TestAppContext) {
    let local = here();
    let mut asking = run("a", "Goal", "/srv/sirius");
    asking["nextTurns"] = json!(1);
    asking["estimate"] = json!({"turns":2,"parallel":1});
    asking["questions"] = json!(["Why?"]);
    asking["run"]["template"] = json!({"entry":"gate","planning":true,
        "limits":{"maxAttemptsPerNode":3},"nodes":[
        {"id":"gate","type":"agent","next":{"success":"end"}},{"id":"end"}]});
    let zeno = machine("me@zeno", vec![asking]);
    let (view, cx) = open(cx, "ssh://me@zeno", Some("a"), false);
    cx.update(|window, cx| {
        view.update(cx, |v, cx| {
            let field = v.planning.fields[0].0.clone();
            field.update(cx, |s, cx| s.set_value("Because".to_owned(), window, cx));
            cx.notify();
        })
    });
    settle(cx);
    click(cx, "answers.submit");
    let sent: Vec<_> = zeno
        .borrow()
        .calls
        .iter()
        .filter(|(_, params)| params["key"].is_string())
        .map(|(method, params)| (method.clone(), params["seq"].clone()))
        .collect();
    assert_eq!(
        sent,
        [
            ("answers.submit".to_owned(), json!(3)),
            ("runs.continue".to_owned(), json!(4)),
        ]
    );
    assert!(local.borrow().calls.is_empty());
}

#[gpui_kit::test]
fn a_machine_only_its_server_reaches_starts_in_the_folder_typed(cx: &mut TestAppContext) {
    let local = here();
    let paired = machine("SHA256:abc", vec![]);
    cx.update(gpui_kit::init);
    // Opened with no folder picked.
    let (view, cx) = cx.add_window_view(|window, cx| {
        let host = Host::machine("SHA256:abc");
        WorkflowsView::session(host, String::new(), None, false, window, cx)
    });
    cx.simulate_resize(size(px(1200.), px(1400.)));
    settle(cx);
    cx.update(|window, cx| {
        view.update(cx, |v, cx| {
            v.goal.update(cx, |s, cx| s.set_value("Plan", window, cx));
            let repository = v.forms.values().find_map(|f| f.repository.clone());
            let typed = repository.expect("a folder to type");
            typed.update(cx, |s, cx| s.set_value("/srv/sirius", window, cx));
        })
    });
    settle(cx);
    click(cx, "start-ready");
    let created = paired.borrow().count("runs.create");
    assert_eq!(created, 1);
    assert!(local.borrow().calls.is_empty());
}
