// What one update asks of a service, and what is asked together. A scripted
// service stands for each machine, or for this computer.
use super::{Error, Page, WorkflowsView, json};
use crate::features::workflows::{Held, Host, Show};
use crate::platform::workflows::{Failure, Target, fake};
use gpui_kit::{Entity, Modifiers, TestAppContext, VisualTestContext, px, size};
use serde_json::Value;
use std::{
    cell::RefCell,
    rc::Rc,
    time::{Duration, Instant},
};

#[derive(Default)]
struct Service {
    runs: Vec<Value>,
    calls: Vec<(String, Value)>,
    /// Takes setup and checks on an ssh host.
    hosts: bool,
    /// Every call answers this instead.
    down: Option<Failure>,
    /// The events listed reach this far past the run's own `seq`.
    ahead: u64,
    /// The next events answer is from before the run's last change.
    behind: bool,
}

impl Service {
    fn count(&self, method: &str) -> usize {
        self.calls.iter().filter(|(m, _)| m == method).count()
    }

    /// What was asked since the last look.
    fn take(&mut self) -> Vec<(String, Value)> {
        std::mem::take(&mut self.calls)
    }
}

fn planning() -> Value {
    json!({"name":"planning","entry":"gate","planning":true,"limits":{"maxAttemptsPerNode":3},
        "nodes":[{"id":"gate","type":"approval","input":"plan",
            "next":{"approved":"end","rejected":"end"}},{"id":"end"}]})
}

fn run(id: &str, seq: u64) -> Value {
    json!({"id":id,"seq":seq,"attempts":{},"artifacts":{"plan":"Draft text"},
        "run":{"goal":format!("Goal {id}"),"status":"waiting_approval","node":"gate",
            "template":planning(),
            "repository":{"root":"/srv/sirius","head":"a","branch":"topic"}}})
}

/// An Implementation run at work.
fn building(id: &str) -> Value {
    let mut run = run(id, 3);
    run["run"]["status"] = json!("running");
    run["run"]["node"] = json!("implement");
    run["run"]["template"] = json!({"implementation":true,"repository":"read",
        "entry":"implement","limits":{"maxAttemptsPerNode":1},
        "nodes":[{"id":"implement","type":"implementation","next":{"success":"done"}},
            {"id":"done","type":"terminal"}]});
    run["implementation"] = json!({"status":"running","stage":"work","phase":0,
        "phases":[{"id":"core","title":"Core"}],"units":[],"pending":[],"agents":[]});
    run
}

/// A benchmark optimization run with one change run of its own.
fn measuring(id: &str) -> Value {
    let mut run = run(id, 3);
    run["run"]["status"] = json!("running");
    run["run"]["node"] = json!("optimize");
    run["run"]["template"] = json!({"optimization":true,"repository":"read",
        "entry":"optimize","limits":{"maxAttemptsPerNode":1},
        "nodes":[{"id":"optimize","type":"optimization","next":{"success":"done"}},
            {"id":"done","type":"terminal"}]});
    run["optimization"] = json!({"status":"running","stage":"build","proposals":[],
        "changes":[],"current":{"id":"p1","run":"built"}});
    run
}

fn refused(message: &str) -> Result<Value, Error> {
    Err(Error::Service(message.into()))
}

fn answer(service: &mut Service, method: &str, params: &Value) -> Result<Value, Error> {
    service.calls.push((method.into(), params.clone()));
    if let Some(failure) = &service.down {
        return Err(Error::Remote(failure.clone()));
    }
    let find = |runs: &[Value]| runs.iter().find(|r| r["id"] == params["id"]).cloned();
    Ok(match method {
        "templates.catalog" => json!([{"slug":"planning","version":1,"builtin":false}]),
        "templates.get" => planning(),
        "implementation.diff" | "optimization.diff" => return refused("Expected run ID"),
        "implementation.create" if params["checkHost"] == "" && !service.hosts => {
            return refused("Unexpected field \"checkHost\" in implementation.create");
        }
        "implementation.create" | "optimization.create" if params["key"].is_null() => {
            return refused("Expected a request key");
        }
        "runs.list" => json!(
            service
                .runs
                .iter()
                .map(|r| json!({"id":r["id"],"goal":r["run"]["goal"],"status":r["run"]["status"]}))
                .collect::<Vec<_>>()
        ),
        "runs.get" => find(&service.runs).ok_or(Error::Invalid)?,
        "runs.events" => {
            let run = find(&service.runs).ok_or(Error::Invalid)?;
            let mut to = run["seq"].as_u64().unwrap() + service.ahead;
            if std::mem::take(&mut service.behind) {
                to -= 1;
            }
            let after = params["after"].as_u64().unwrap();
            json!(
                (after + 1..=to)
                    .map(|seq| json!({"seq":seq,"kind":"success"}))
                    .collect::<Vec<_>>()
            )
        }
        "implementation.records" | "optimization.records" => json!({"records":[],"next":null}),
        "approvals.respond" => {
            let run = service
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
}

fn scripted(runs: Vec<Value>) -> Rc<RefCell<Service>> {
    Rc::new(RefCell::new(Service {
        runs,
        ..Default::default()
    }))
}

fn machine(destination: &str, runs: Vec<Value>) -> Rc<RefCell<Service>> {
    let service = scripted(runs);
    let shared = service.clone();
    fake::set_at(destination, move |method, params| {
        answer(&mut shared.borrow_mut(), method, params)
    });
    service
}

/// This computer's service.
fn here(runs: Vec<Value>) -> Rc<RefCell<Service>> {
    let service = scripted(runs);
    let shared = service.clone();
    fake::set(move |method, params| answer(&mut shared.borrow_mut(), method, params));
    service
}

fn draw(cx: &mut VisualTestContext) {
    cx.run_until_parked();
    cx.update(|window, cx| {
        _ = window.draw(cx);
    });
}

/// One poll, a second later.
fn update(cx: &mut VisualTestContext) {
    cx.executor().advance_clock(Duration::from_secs(1));
    draw(cx);
}

fn settle(cx: &mut VisualTestContext) {
    for _ in 0..3 {
        update(cx);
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
    host: Host,
    bound: Option<&str>,
    resume: bool,
) -> (Entity<WorkflowsView>, &'a mut VisualTestContext) {
    cx.update(gpui_kit::init);
    let bound = bound.map(str::to_owned);
    let (view, cx) = cx.add_window_view(|window, cx| {
        WorkflowsView::session(host, "/srv/sirius".into(), bound, resume, window, cx)
    });
    cx.simulate_resize(size(px(1200.), px(1400.)));
    settle(cx);
    (view, cx)
}

fn zeno() -> Host {
    Host::machine("ssh://me@zeno")
}

fn seqs(view: &Entity<WorkflowsView>, cx: &VisualTestContext) -> Vec<u64> {
    view.read_with(cx, |v, _| {
        let (_, events) = v.page.as_ref().unwrap().detail.as_ref().unwrap();
        events.iter().map(|e| e.seq).collect()
    })
}

/// What one more update asks, by method.
fn one_update(service: &Rc<RefCell<Service>>, cx: &mut VisualTestContext) -> Vec<String> {
    settle(cx);
    service.borrow_mut().take();
    fake::waves();
    update(cx);
    service.borrow_mut().take().into_iter().map(|c| c.0).collect()
}

fn together(methods: &[&str]) -> Vec<Vec<String>> {
    vec![methods.iter().map(|m| m.to_string()).collect()]
}

#[gpui_kit::test]
fn an_open_planning_run_is_asked_only_for_itself_and_what_is_new(cx: &mut TestAppContext) {
    let zeno_service = machine("me@zeno", vec![run("a", 3)]);
    let (view, cx) = open(cx, zeno(), Some("a"), false);
    settle(cx);
    zeno_service.borrow_mut().take();
    fake::waves();
    update(cx);
    assert_eq!(
        zeno_service.borrow_mut().take(),
        [
            ("runs.get".to_string(), json!({"id":"a"})),
            ("runs.events".to_string(), json!({"id":"a","after":3})),
        ]
    );
    assert_eq!(fake::waves(), together(&["runs.get", "runs.events"]));
    assert_eq!(seqs(&view, cx), [1, 2, 3]);
}

/// The next "New workflow" on a machine opens at once with what it offered
/// last, also while the machine does not answer, and asks again behind it.
/// Another machine's offer is never shown.
#[gpui_kit::test]
fn a_new_form_opens_with_what_its_machine_offered_last(cx: &mut TestAppContext) {
    cx.update(gpui_kit::init);
    let zeno_service = machine("me@zeno", vec![run("a", 3)]);
    let other = machine("me@other", vec![]);
    // Read when the machine connects, before anybody asks.
    cx.update(|cx| crate::features::workflows::prepare("ssh://me@zeno", cx));
    cx.run_until_parked();
    let asked = zeno_service.borrow_mut().take();
    assert!(asked.iter().any(|(m, _)| m == "templates.get"), "{asked:?}");
    assert!(asked.iter().all(|(m, _)| m != "runs.get"), "{asked:?}");
    for service in [&zeno_service, &other] {
        service.borrow_mut().down = Some(Failure::Unreachable(String::new()));
    }
    for (host, shows) in [(zeno(), true), (Host::machine("ssh://me@other"), false)] {
        let (view, window) = open(cx, host, None, false);
        let shown = view.read_with(window, |v, _| v.page.is_some() && v.choice.is_some());
        assert_eq!(shown, shows);
    }
    assert!(zeno_service.borrow().count("templates.catalog") > 0);
}

#[gpui_kit::test]
fn every_workflow_asks_only_what_its_kind_needs(cx: &mut TestAppContext) {
    cx.update(gpui_kit::init);
    let service = machine("me@zeno", vec![building("i"), measuring("o")]);
    let (_, window) = open(cx, zeno(), Some("i"), false);
    assert_eq!(
        one_update(&service, window),
        ["runs.get", "runs.events", "implementation.records"]
    );
    assert_eq!(
        fake::waves(),
        together(&["runs.get", "runs.events", "implementation.records"])
    );
    let other = machine("me@other", vec![measuring("o")]);
    let (_, window) = open(cx, Host::machine("ssh://me@other"), Some("o"), false);
    assert_eq!(
        one_update(&other, window),
        [
            "runs.get",
            "runs.events",
            "optimization.records",
            "implementation.records"
        ]
    );
}

#[gpui_kit::test]
fn capabilities_are_asked_once_for_each_connection(cx: &mut TestAppContext) {
    let service = machine("me@zeno", vec![run("a", 3)]);
    let (_, cx) = open(cx, zeno(), Some("a"), false);
    let probes = |service: &Rc<RefCell<Service>>| {
        let s = service.borrow();
        [
            s.count("implementation.diff"),
            s.count("optimization.diff"),
            s.count("implementation.create"),
            s.count("optimization.create"),
        ]
    };
    assert_eq!(probes(&service), [1, 1, 2, 1]);
    // Asked beside the run, and what depends on those answers together after.
    let waves = fake::waves();
    assert_eq!(
        waves[..2],
        [
            vec![
                "implementation.diff",
                "optimization.diff",
                "runs.list",
                "runs.get",
                "runs.events"
            ],
            vec![
                "implementation.create",
                "implementation.create",
                "optimization.create"
            ],
        ]
    );
    // Their answers hold for a minute.
    cx.executor().advance_clock(Duration::from_secs(61));
    draw(cx);
    settle(cx);
    assert_eq!(probes(&service), [2, 2, 4, 2]);
    // The service was replaced: what the new one takes is asked.
    fake::replaced();
    settle(cx);
    assert_eq!(probes(&service), [3, 3, 6, 3]);
    // Lost and found again.
    service.borrow_mut().down = Some(Failure::Unreachable(String::new()));
    update(cx);
    service.borrow_mut().down = None;
    service.borrow_mut().take();
    for _ in 0..3 {
        settle(cx);
    }
    assert_eq!(probes(&service), [1, 1, 2, 1]);
}

#[gpui_kit::test]
fn each_machine_is_believed_only_for_itself(cx: &mut TestAppContext) {
    cx.update(gpui_kit::init);
    let one = machine("me@one", vec![]);
    one.borrow_mut().hosts = true;
    let two = machine("me@two", vec![]);
    for (destination, hosts, service) in [("ssh://me@one", true, &one), ("ssh://me@two", false, &two)]
    {
        let (view, window) = open(cx, Host::machine(destination), None, false);
        view.read_with(window, |v, _| {
            assert_eq!(v.page.as_ref().unwrap().service.check_host, hosts)
        });
        assert!(service.borrow().count("implementation.create") > 0);
    }
}

#[gpui_kit::test]
fn templates_are_read_only_where_a_workflow_is_started(cx: &mut TestAppContext) {
    cx.update(gpui_kit::init);
    let service = machine("me@zeno", vec![run("a", 3)]);
    let read = |service: &Rc<RefCell<Service>>| {
        let s = service.borrow();
        s.count("templates.catalog") + s.count("templates.get")
    };
    // A run's tab, and the list of runs to resume.
    for (bound, resume) in [(Some("a"), false), (None, true)] {
        open(cx, zeno(), bound, resume);
        assert_eq!(read(&service), 0, "{bound:?}");
    }
    let (view, window) = open(cx, zeno(), None, true);
    window.update(|_, cx| {
        view.update(cx, |v, cx| {
            v.session.as_mut().unwrap().resume = false;
            cx.notify();
        })
    });
    settle(window);
    assert!(window.debug_bounds("start-disabled").is_some());
    assert!(service.borrow().count("templates.catalog") > 0);
}

#[gpui_kit::test]
fn events_are_asked_after_the_last_one_held(cx: &mut TestAppContext) {
    let service = machine("me@zeno", vec![run("a", 3), run("b", 2)]);
    let (view, cx) = open(cx, zeno(), Some("a"), false);
    let asked = |service: &Rc<RefCell<Service>>, id: &str| {
        let calls = service.borrow_mut().take();
        calls
            .into_iter()
            .filter(|(method, params)| method == "runs.events" && params["id"] == id)
            .map(|(_, params)| params["after"].as_u64().unwrap())
            .collect::<Vec<_>>()
    };
    service.borrow_mut().take();
    // The run moved on: its new events join those held.
    service.borrow_mut().runs[0]["seq"] = json!(5);
    update(cx);
    assert_eq!(asked(&service, "a"), [3]);
    assert_eq!(seqs(&view, cx), [1, 2, 3, 4, 5]);
    // Events answered before the run's last change are asked again.
    service.borrow_mut().runs[0]["seq"] = json!(6);
    service.borrow_mut().behind = true;
    update(cx);
    assert_eq!(asked(&service, "a"), [5, 5]);
    assert_eq!(seqs(&view, cx), [1, 2, 3, 4, 5, 6]);
    // Events past the run shown are left for the next update.
    service.borrow_mut().ahead = 2;
    service.borrow_mut().runs[0]["seq"] = json!(7);
    update(cx);
    assert_eq!(seqs(&view, cx), [1, 2, 3, 4, 5, 6, 7]);
    service.borrow_mut().ahead = 0;
    service.borrow_mut().take();
    // A run that went back is read from the start, and not shown.
    service.borrow_mut().runs[0]["seq"] = json!(2);
    update(cx);
    assert_eq!(asked(&service, "a"), [7, 0]);
    assert_eq!(seqs(&view, cx), [1, 2, 3, 4, 5, 6, 7]);
    service.borrow_mut().runs[0]["seq"] = json!(7);
    // Another run, and back: each from the start.
    for (id, last) in [("b", 2), ("a", 7)] {
        cx.update(|_, cx| view.update(cx, |v, cx| v.open_run(id.into(), cx)));
        draw(cx);
        assert_eq!(asked(&service, id), [0], "{id}");
        assert_eq!(seqs(&view, cx), (1..=last).collect::<Vec<_>>());
    }
}

#[gpui_kit::test]
fn an_action_keeps_the_events_held(cx: &mut TestAppContext) {
    let service = machine("me@zeno", vec![run("a", 3)]);
    let (view, cx) = open(cx, zeno(), Some("a"), false);
    service.borrow_mut().take();
    click(cx, "approved");
    let after = service
        .borrow()
        .calls
        .iter()
        .find(|(method, _)| method == "runs.events")
        .map(|(_, params)| params["after"].clone());
    assert_eq!(after, Some(json!(3)));
    assert_eq!(seqs(&view, cx), [1, 2, 3, 4]);
}

#[gpui_kit::test]
fn the_folders_of_unknown_runs_are_asked_together(cx: &mut TestAppContext) {
    let runs = vec![run("a", 3), run("b", 3), run("c", 3)];
    let _service = machine("me@zeno", runs);
    fake::waves();
    let (_, cx) = open(cx, zeno(), None, true);
    assert!(cx.debug_bounds("run-c").is_some());
    let waves = fake::waves();
    assert!(
        waves.contains(&together(&["runs.get", "runs.get", "runs.get"])[0]),
        "{waves:?}"
    );
}

#[gpui_kit::test]
fn the_workflows_screen_reads_templates_while_a_workflow_can_be_started(cx: &mut TestAppContext) {
    let service = here(vec![run("a", 3)]);
    cx.update(gpui_kit::init);
    let (_, cx) = cx.add_window_view(|window, cx| {
        WorkflowsView::new("/srv/sirius".into(), window, cx)
    });
    cx.simulate_resize(size(px(1200.), px(1400.)));
    // A run waits: the list and the run, no launcher.
    assert_eq!(
        one_update(&service, cx),
        ["runs.list", "runs.get", "runs.events"]
    );
    click(cx, "workflow-new");
    assert_eq!(
        one_update(&service, cx),
        ["templates.catalog", "runs.list", "runs.get", "runs.events"]
    );
    assert!(cx.debug_bounds("start-disabled").is_some());
}

/// A draft review, of a pull request or of a local branch, at `gate`.
fn reviewing(id: &str, local: bool, gate: &str) -> Value {
    let mut run = run(id, 3);
    run["run"]["node"] = json!(gate);
    run["run"]["template"] = json!({"repository": if local { "read" } else { "pull-request" },
        "review":true,"entry":gate,"limits":{"maxAttemptsPerNode":1},
        "nodes":[{"id":gate,"type":"review-gate","next":{"success":"done"}},
            {"id":"done","type":"terminal"}]});
    run
}

#[gpui_kit::test]
fn reviews_and_publications_ask_only_for_the_run_once_settled(cx: &mut TestAppContext) {
    let mut publishing = run("p", 3);
    publishing["run"]["node"] = json!("open-pr");
    publishing["run"]["template"] = json!({"repository":true,"entry":"open-pr",
        "limits":{"maxAttemptsPerNode":1},"nodes":[
        {"id":"open-pr","type":"approval","next":{"publish":"publish"}},
        {"id":"publish","type":"publish","next":{"success":"done"}},{"id":"done","type":"terminal"}]});
    cx.update(gpui_kit::init);
    for (machine_name, id, shown, local) in [
        ("me@local", "l", reviewing("l", true, "done"), true),
        ("me@pull", "q", reviewing("q", false, "done"), false),
        ("me@publish", "p", publishing, false),
    ] {
        let service = machine(machine_name, vec![shown]);
        let host = Host::machine(&format!("ssh://{machine_name}"));
        let (_, window) = open(cx, host, Some(id), false);
        // Only a local review offers what the catalog holds, read once.
        assert_eq!(
            service.borrow().count("templates.catalog"),
            usize::from(local),
            "{id}"
        );
        assert_eq!(
            one_update(&service, window),
            ["runs.get", "runs.events"],
            "{id}"
        );
    }
}

#[gpui_kit::test]
fn the_list_is_read_again_only_when_the_run_waits_for_another(cx: &mut TestAppContext) {
    let service = machine("me@zeno", vec![run("a", 3)]);
    let (_, cx) = open(cx, zeno(), Some("a"), false);
    // Once, for the run's name and kind.
    assert_eq!(service.borrow().count("runs.list"), 1);
    service.borrow_mut().runs[0]["waiting"] = json!(["for run b"]);
    service.borrow_mut().take();
    settle(cx);
    assert_eq!(service.borrow().count("runs.list"), 1);
}

#[gpui_kit::test]
fn a_review_page_asks_together_for_what_it_shows(cx: &mut TestAppContext) {
    cx.update(gpui_kit::init);
    let asked = [
        (
            "me@choose",
            "choose",
            &["review.catalog", "runs.context", "review.preview"][..],
        ),
        ("me@drafts", "review", &["comments.list", "review.coverage"]),
    ];
    for (name, gate, together_with) in asked {
        let shown = reviewing("q", false, gate);
        fake::set_at(name, move |method, _| {
            Ok(match method {
                "runs.get" => shown.clone(),
                "runs.events" | "runs.list" | "comments.list" => json!([]),
                "review.catalog" => json!({"reviewers":[],"exclude":[],"withheld":[]}),
                "runs.context" => json!({"text":"{\"files\":[]}","next":null}),
                "review.coverage" => json!({"items":[],"unaccounted":[],"withheld":[]}),
                _ => return refused("unknown method"),
            })
        });
        fake::waves();
        open(cx, Host::machine(&format!("ssh://{name}")), Some("q"), false);
        let waves = fake::waves();
        assert!(
            waves.iter().any(|wave| wave == together_with),
            "{gate}: {waves:?}"
        );
    }
}

/// Times one update of a run's tab on a real machine, through the app's own
/// client. It only reads: what an open tab asks by itself. Run by hand:
///
/// ```text
/// GENTLE_WORKFLOWS_MEASURE_MACHINE=ssh://[user@]host[:port] \
/// GENTLE_WORKFLOWS_MEASURE_RUN=<run id> \
/// cargo test --locked -p gentle-shell-gpui --bin gentle-shell-gpui -- \
///     measure_an_update --ignored --nocapture
/// ```
#[test]
#[ignore = "a measurement of a real machine, run by hand"]
fn measure_an_update() {
    let var = |name: &str| std::env::var(name).ok();
    let (Some(machine), Some(run)) = (
        var("GENTLE_WORKFLOWS_MEASURE_MACHINE"),
        var("GENTLE_WORKFLOWS_MEASURE_RUN"),
    ) else {
        println!("Set GENTLE_WORKFLOWS_MEASURE_MACHINE and GENTLE_WORKFLOWS_MEASURE_RUN.");
        return;
    };
    let target = Target::machine(&machine).expect("an ssh:// machine address");
    let update = |held: Held| {
        let show = Show {
            choice: None,
            selected: Some(run.clone()),
            attach_default: false,
            lists: false,
            starts: false,
        };
        let began = Instant::now();
        let page = Page::load(&target, show, held, began)
            .unwrap_or_else(|error| panic!("the update failed: {error:?}"));
        (began.elapsed(), page)
    };
    let median = |mut times: Vec<Duration>| {
        times.sort();
        (times[times.len() / 2 - 1] + times[times.len() / 2]) / 2
    };
    let (mut first, mut settled) = (Vec::new(), Vec::new());
    let mut page = None;
    for _ in 0..10 {
        // A new connection, as for a tab opened as the app starts.
        fake::reach_for_real();
        let (time, read) = update(Held::default());
        first.push(time);
        page = Some(read);
    }
    for _ in 0..10 {
        let held = page.as_ref().expect("read above").held();
        let (time, read) = update(held);
        settled.push(time);
        page = Some(read);
    }
    println!("first update, opening ssh: {:?}", median(first));
    println!("settled update: {:?}", median(settled));
}
