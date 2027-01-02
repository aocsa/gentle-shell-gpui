use super::{Error, Request, WorkflowsView, json};
use crate::platform::workflows::fake;
use gpui_kit::{Bounds, Entity, Modifiers, Pixels, Task, TestAppContext, VisualTestContext, px, size};
use serde_json::Value;
use std::{cell::RefCell, rc::Rc};

const COMMIT: &str = "0123456789abcdef0123456789abcdef01234567";

struct Service {
    offers: bool,
    /// The catalog also holds an imported benchmark optimization template.
    imported: bool,
    /// Refuses the start itself.
    full: bool,
    /// Takes a same-output command and checks kept on this machine.
    extras: bool,
    runs: Vec<Value>,
    diff: Result<String, ()>,
    sent: Vec<(String, Value)>,
}

fn draft_template() -> Value {
    json!({"entry":"a","limits":{"maxAttemptsPerNode":2},"nodes":[{"id":"a","next":{"success":"end"}}]})
}

fn bench_template() -> Value {
    json!({"optimization":true,"repository":"read","entry":"optimize","params":[],"limits":{"maxAttemptsPerNode":1},
        "nodes":[{"id":"optimize","type":"optimization","next":{"success":"done"}},{"id":"done","type":"terminal"}]})
}

fn change(id: &str, decision: &str, checks: &str, before: u64, after: u64, diff: f64) -> Value {
    let units = if checks == "passed" {
        json!([{"name":"latency","before":before,"after":after,"diffPct":diff,"noisePct":2,"decision":decision,
            "control":[before,before,before],"candidate":[after,after,after]}])
    } else {
        json!([])
    };
    json!({"id":id,"title":format!("change {id}"),"checks":checks,"decision":decision,"kept":decision == "won",
        "reason":"measured","changed":["src/speed"],"units":units,"run":format!("c-{id}")})
}

fn optimization(status: &str, stage: &str) -> Value {
    let shown = if matches!(status, "picking" | "awaiting_approval" | "asking") {
        "waiting_approval"
    } else {
        status
    };
    json!({"id":"o","seq":6,"attempts":{},"artifacts":{},
    "run":{"goal":"Make it faster","status":shown,"node":"optimize","template":bench_template(),
        "repository":{"root":"/work","head":"b".repeat(40),"branch":"main"}},
    "optimization":{"status":status,"stage":stage,"round":1,"maxRounds":3,"feedback":[],"target":"local",
        "metric":{"unit":"ms","better":"lower"},"runs":3,"maxNoisePct":20,"branch":"gw/o","base":"b".repeat(40),
        "kept":"b".repeat(40),"proposals":[],"rejected":[],"queue":[],"changes":[],
        "baseline":{"commit":"b".repeat(40),"units":[{"name":"latency","median":100,"noisePct":1.5,"noisy":false,
            "runs":[100,100,101]}]}}})
}

fn picking() -> Value {
    let mut s = optimization("picking", "pick");
    let o = &mut s["optimization"];
    o["list"] = json!("list-1");
    o["proposals"] = json!([
        {"id":"p1","title":"Cache the parse","mechanism":"keeps the tree","predictedGain":"20%",
            "killCriteria":{"text":"no gain","minSpeedupPct":5},"files":["src/parse"],
            "findings":[{"citation":"src/parse:12","claim":"parsed twice"}]},
        {"id":"p2","title":"Drop a copy","mechanism":"borrows","predictedGain":"5%",
            "killCriteria":{"text":"no gain","minSpeedupPct":null},"files":["src/copy"],"findings":[]}]);
    o["rejected"] = json!([{"title":"Rewrite it","reason":"no finding with a citation that exists confirms its premise"}]);
    s
}

fn offered() -> Value {
    let mut s = optimization("awaiting_approval", "approval");
    let o = &mut s["optimization"];
    o["kept"] = json!(COMMIT);
    o["offer"] = json!({"commit":COMMIT,"checks":"digest","changes":["p1"]});
    o["changes"] = json!([
        change("p1", "won", "passed", 100, 80, 20.),
        change("p2", "lost", "passed", 80, 90, -12.5),
        change("p3", "unresolved", "passed", 80, 79, 1.25),
        change("p4", "not_built", "failed", 0, 0, 0.)]);
    s
}

fn child() -> Value {
    json!({"id":"c-p1","seq":3,"attempts":{},"artifacts":{},
    "run":{"goal":"Optimization change p1: Cache the parse","status":"waiting_approval","node":"implement",
        "template":{"implementation":true,"entry":"implement","limits":{"maxAttemptsPerNode":1},
            "nodes":[{"id":"implement","type":"implementation","next":{"success":"done"}},{"id":"done","type":"terminal"}]}},
    "implementation":{"status":"awaiting_approval","stage":"approval","phase":0,
        "phases":[{"id":"change","title":"Cache the parse","deliverables":[],
            "goal":"Make the one change described in documents[\"proposal.json\"] to speed up what the benchmark measures."}],
        "commands":[{"name":"check-1","command":"true"}],
        "offer":{"commit":COMMIT,"checks":"c","omits":[],"results":[{"name":"check-1","code":0,"stopped":null}]}}})
}

fn serve(runs: Vec<Value>) -> Rc<RefCell<Service>> {
    let service = Rc::new(RefCell::new(Service {
        offers: true,
        imported: false,
        full: false,
        extras: false,
        runs,
        diff: Ok("diff --git a/src/speed b/src/speed\n-100\n+80\n".into()),
        sent: vec![],
    }));
    fake::set(answers(&service));
    service
}

fn answers(
    service: &Rc<RefCell<Service>>,
) -> impl Fn(&str, &Value) -> Result<Value, Error> + 'static {
    let shared = service.clone();
    move |method: &str, params: &Value| {
        let mut s = shared.borrow_mut();
        let refused = |message: &str| -> Result<Value, Error> {
            #[cfg(unix)]
            return Err(Error::Service(message.into()));
            #[cfg(not(unix))]
            {
                _ = message;
                Err(Error::Invalid)
            }
        };
        if method.starts_with("optimization.") && !s.offers {
            return refused("unknown method");
        }
        Ok(match method {
            "templates.catalog" => {
                let mut catalog = vec![json!({"slug":"optimization","version":1,"builtin":true})];
                if s.imported {
                    catalog.push(json!({"slug":"benchmark-optimization","version":1,"builtin":false}));
                }
                json!(catalog)
            }
            "templates.get" if params["slug"] == "benchmark-optimization" => bench_template(),
            "templates.get" => draft_template(),
            "runs.list" => json!(s.runs.iter().map(|r| {
                let mut row = json!({"id":r["id"],"goal":r["run"]["goal"],"status":r["run"]["status"],
                    "template":if r["implementation"].is_null() { "Benchmark optimization" } else { "Implementation" }});
                if let Some(parent) = r["implementation"]["parent"]["runId"].as_str() {
                    row["parentRunId"] = json!(parent);
                }
                row
            }).collect::<Vec<_>>()),
            "runs.get" => s.runs.iter().find(|r| r["id"] == params["id"]).cloned().ok_or(Error::Invalid)?,
            "runs.events" => json!([]),
            "implementation.diff" if params["id"].is_null() => return refused("Expected run ID"),
            "optimization.diff" if params["id"].is_null() => return refused("Expected run ID"),
            "optimization.diff" => {
                // The method takes no commit.
                assert!(params.get("commit").is_none());
                let text = s.diff.clone().map_err(|()| Error::Invalid)?;
                let commit = s.runs[0]["optimization"]["kept"].clone();
                json!({"commit":commit,"base":"b","text":text,"next":null,"truncated":false})
            }
            // The probe: a request without a key is refused for what it lacks.
            "optimization.create" if params["key"].is_null() => {
                return refused(if s.extras {
                    "Expected a request key"
                } else {
                    "Unexpected field \"sameOutput\" in optimization.create"
                });
            }
            "optimization.records" | "implementation.records" => {
                let count = if method == "optimization.records" { 2 } else { 3 };
                let after = params["after"].as_u64().unwrap_or(0);
                let records = (after + 1..=count).map(|n| json!({"n":n,"kind":"turn","data":{}})).collect::<Vec<_>>();
                json!({"records":records,"next":null})
            }
            // The check host probe of Implementation: not taken here.
            "implementation.create" if params["key"].is_null() => return Err(Error::Invalid),
            "optimization.create" if s.full => return refused("over the budget"),
            _ => {
                s.sent.push((method.into(), params.clone()));
                if method == "optimization.create" {
                    s.runs.insert(0, optimization("running", "baseline"));
                }
                s.runs[0].clone()
            }
        })
    }
}

fn settle(cx: &mut VisualTestContext) {
    for _ in 0..6 {
        cx.run_until_parked();
        cx.update(|w, cx| {
            _ = w.draw(cx);
        });
    }
}

fn poll(view: &Entity<WorkflowsView>, cx: &mut VisualTestContext) {
    view.update(cx, |v, cx| v.refresh(cx));
    settle(cx);
}

fn open(cx: &mut TestAppContext) -> (Entity<WorkflowsView>, &mut VisualTestContext) {
    cx.update(gpui_kit::init);
    let (view, cx) = cx.add_window_view(|w, cx| {
        let folder = if cfg!(windows) { r"C:\work" } else { "/work" };
        let mut v = WorkflowsView::new(folder.into(), w, cx);
        v._poll = Task::ready(());
        v
    });
    cx.simulate_resize(size(px(900.), px(4000.)));
    poll(&view, cx);
    (view, cx)
}

fn bounds(cx: &mut VisualTestContext, id: &'static str) -> Bounds<Pixels> {
    cx.debug_bounds(id).unwrap_or_else(|| panic!("missing {id}"))
}

fn click(view: &Entity<WorkflowsView>, cx: &mut VisualTestContext, id: &'static str) {
    view.update(cx, |v, cx| {
        v.body_scroll.set_offset(gpui_kit::point(px(0.), px(0.)));
        cx.notify();
    });
    settle(cx);
    let at = bounds(cx, id).center();
    cx.simulate_click(at, Modifiers::none());
    settle(cx);
}

fn shown(cx: &mut VisualTestContext, ids: &[&'static str]) {
    for id in ids {
        assert!(cx.debug_bounds(id).is_some(), "missing {id}");
    }
}

fn hidden(cx: &mut VisualTestContext, ids: &[&'static str]) {
    for id in ids {
        assert!(cx.debug_bounds(id).is_none(), "unexpected {id}");
    }
}

#[cfg(unix)]
fn sent(service: &Rc<RefCell<Service>>) -> Vec<(String, Value)> {
    let mut sent = std::mem::take(&mut service.borrow_mut().sent);
    for (_, params) in &mut sent {
        assert!(params.as_object_mut().unwrap().remove("key").is_some());
    }
    sent
}

#[cfg(unix)]
fn type_into(view: &Entity<WorkflowsView>, cx: &mut VisualTestContext, field: &str, value: &str) {
    cx.update(|w, cx| {
        view.update(cx, |v, cx| {
            let value = value.to_owned();
            if field == "goal" {
                v.goal.update(cx, |s, cx| s.set_value(value, w, cx));
            } else if field == "comment" {
                let input = v.optimization.comment.clone().unwrap();
                input.update(cx, |s, cx| s.set_value(value, w, cx));
            } else {
                let form = v.optimization.form.as_ref().unwrap();
                let areas = [
                    ("checks", &form.checks),
                    ("setup", &form.setup),
                    ("protect", &form.protect),
                ];
                if let Some((_, area)) = areas.into_iter().find(|(name, _)| *name == field) {
                    area.clone().update(cx, |s, cx| s.set_value(value, w, cx));
                } else {
                    let input = match field {
                        "bench" => &form.benchmark,
                        "unit" => &form.unit,
                        "runs" => &form.runs,
                        "noise" => &form.noise,
                        "same" => &form.same_output,
                        _ => &form.host,
                    };
                    input.clone().update(cx, |s, cx| s.set_value(value, w, cx));
                }
            }
            cx.notify();
        })
    });
    settle(cx);
}

#[gpui_kit::test]
fn benchmark_optimization_is_offered_only_by_services_that_have_it(cx: &mut TestAppContext) {
    let service = serve(vec![]);
    service.borrow_mut().offers = false;
    let (view, cx) = open(cx);
    hidden(cx, &["workflow-optimization", "opt-form", "opt-draft-note"]);
    shown(cx, &["start-disabled"]);
    service.borrow_mut().offers = true;
    poll(&view, cx);
    // Named apart from the built-in template, which only drafts text.
    shown(cx, &["workflow-optimization", "template-optimization", "opt-draft-note"]);
    hidden(cx, &["opt-form"]);
    click(&view, cx, "workflow-optimization");
    shown(cx, &["opt-form"]);
    hidden(cx, &["opt-draft-note", "workflow-edit"]);
}

#[cfg(unix)]
#[gpui_kit::test]
fn starting_says_what_runs_where_and_sends_what_was_filled_in(cx: &mut TestAppContext) {
    let service = serve(vec![]);
    let (view, cx) = open(cx);
    click(&view, cx, "workflow-optimization");
    shown(cx, &["opt-format", "opt-example", "opt-access", "opt-checks", "opt-setup", "opt-bench", "opt-unit",
        "opt-lower", "opt-higher", "opt-runs", "opt-noise", "opt-local", "opt-remote", "start-disabled"]);
    hidden(cx, &["opt-host", "opt-remote-note"]);
    for (field, value) in [("goal", "Make it faster"), ("checks", "make test"), ("setup", "make deps")] {
        type_into(&view, cx, field, value);
    }
    shown(cx, &["start-disabled"]);
    type_into(&view, cx, "bench", "make bench");
    shown(cx, &["start-ready"]);
    type_into(&view, cx, "runs", "2");
    shown(cx, &["start-disabled", "opt-invalid"]);
    type_into(&view, cx, "runs", "5");
    click(&view, cx, "start-ready");
    let base = json!({"goal":"Make it faster","repository":"/work","checks":[{"command":"make test"}],
        "setup":[{"command":"make deps"}],"benchmark":{"command":"make bench"},
        "metric":{"unit":"ms","better":"lower"},"runs":5,"maxNoisePct":20.0});
    assert_eq!(sent(&service), [("optimization.create".to_string(), base.clone())]);
    view.read_with(cx, |v, _| assert_eq!(v.selected.as_deref(), Some("o")));
    // The same again over ssh, for a metric where more is better.
    click(&view, cx, "workflow-new");
    click(&view, cx, "opt-remote");
    click(&view, cx, "opt-higher");
    shown(cx, &["opt-host", "opt-remote-note", "start-disabled"]);
    type_into(&view, cx, "goal", "Make it faster");
    type_into(&view, cx, "host", "me@box");
    shown(cx, &["start-disabled"]);
    type_into(&view, cx, "host", "box");
    click(&view, cx, "start-ready");
    let mut remote = base;
    remote["host"] = json!("box");
    remote["metric"]["better"] = json!("higher");
    assert_eq!(sent(&service), [("optimization.create".to_string(), remote)]);
}

#[cfg(unix)]
/// A new form of `folder` on `host`, at the benchmark.
fn benchmark_form<'a>(
    cx: &'a mut TestAppContext,
    host: &str,
    folder: &str,
) -> (Entity<WorkflowsView>, &'a mut VisualTestContext) {
    let host = match host {
        "" => crate::features::workflows::Host::local(),
        machine => crate::features::workflows::Host::machine(machine),
    };
    let folder = folder.to_owned();
    let (view, cx) = cx.add_window_view(|w, cx| {
        let mut v = WorkflowsView::session(host, folder, None, false, w, cx);
        v._poll = Task::ready(());
        v
    });
    cx.simulate_resize(size(px(900.), px(4000.)));
    poll(&view, cx);
    poll(&view, cx);
    click(&view, cx, "workflow-optimization");
    (view, cx)
}

#[cfg(unix)]
/// What the form holds: benchmark, same output, protected files, unit, runs,
/// noise, and whether more is better.
fn measured(view: &Entity<WorkflowsView>, cx: &mut VisualTestContext) -> ([String; 6], bool) {
    view.read_with(cx, |v, cx| {
        let form = v.optimization.form.as_ref().unwrap();
        let input = |input: &Entity<gpui_kit::component::input::InputState>| {
            input.read(cx).value().to_string()
        };
        let fields = [
            input(&form.benchmark),
            input(&form.same_output),
            form.protect.read(cx).value().to_string(),
            input(&form.unit),
            input(&form.runs),
            input(&form.noise),
        ];
        (fields, form.higher)
    })
}

#[cfg(unix)]
#[gpui_kit::test]
fn a_benchmarks_fields_are_remembered_for_its_folder_once_accepted(cx: &mut TestAppContext) {
    let service = serve(vec![]);
    service.borrow_mut().extras = true;
    fake::set_at("me@zeno", answers(&service));
    cx.update(gpui_kit::init);
    let fresh = (["", "", "", "ms", "3", "20"].map(String::from), false);
    let typed = (["make bench", "make dump", "data/\nrun.sh", "req/s", "7", "12.5"].map(String::from), true);
    let kept = (["make bench", "make dump", "data\nrun.sh", "req/s", "7", "12.5"].map(String::from), true);
    let fill = |view: &Entity<WorkflowsView>, cx: &mut VisualTestContext, values: &([String; 6], bool)| {
        for (field, value) in [("goal", "g"), ("checks", "make test")] {
            type_into(view, cx, field, value);
        }
        let names = ["bench", "same", "protect", "unit", "runs", "noise"];
        for (field, value) in names.into_iter().zip(&values.0) {
            type_into(view, cx, field, value);
        }
        click(view, cx, if values.1 { "opt-higher" } else { "opt-lower" });
    };
    {
        // A start the service refuses remembers nothing.
        let (view, cx) = benchmark_form(cx, "", "/work");
        assert_eq!(measured(&view, cx), fresh);
        fill(&view, cx, &typed);
        service.borrow_mut().full = true;
        click(&view, cx, "start-ready");
    }
    service.borrow_mut().full = false;
    {
        let (view, cx) = benchmark_form(cx, "", "/work");
        assert_eq!(measured(&view, cx), fresh);
        fill(&view, cx, &typed);
        click(&view, cx, "start-ready");
        assert_eq!(sent(&service).len(), 1);
    }
    for (host, folder, expected) in [
        ("", "/work", &kept),
        ("", "/other", &fresh),
        ("ssh://me@zeno", "/work", &fresh),
    ] {
        let (view, cx) = benchmark_form(cx, host, folder);
        assert_eq!(&measured(&view, cx), expected, "{host} {folder}");
    }
    // What was empty last time stays empty.
    {
        let (view, cx) = benchmark_form(cx, "", "/work");
        type_into(&view, cx, "goal", "g");
        type_into(&view, cx, "same", "");
        type_into(&view, cx, "protect", "");
        click(&view, cx, "start-ready");
        assert_eq!(sent(&service).len(), 1);
    }
    let (view, cx) = benchmark_form(cx, "", "/work");
    let (fields, _) = measured(&view, cx);
    assert_eq!(fields[..3], ["make bench", "", ""].map(String::from));
}

#[cfg(unix)]
/// The check and setup commands the form holds.
fn commands_held(view: &Entity<WorkflowsView>, cx: &mut VisualTestContext) -> [String; 2] {
    view.read_with(cx, |v, cx| {
        let form = v.optimization.form.as_ref().unwrap();
        [&form.checks, &form.setup].map(|field| field.read(cx).value().to_string())
    })
}

#[cfg(unix)]
/// Erases the folder field and types `path` in it, one letter at a time.
fn type_path(view: &Entity<WorkflowsView>, cx: &mut VisualTestContext, path: &str) {
    if cx.debug_bounds("workflow-repository").is_none() {
        click(view, cx, "workflow-folder-change");
    }
    click(view, cx, "workflow-repository");
    let typed = view.read_with(cx, |v, cx| v.folder.read(cx).value().chars().count());
    for key in std::iter::once("end").chain(std::iter::repeat_n("backspace", typed)) {
        cx.simulate_keystrokes(key);
        settle(cx);
    }
    for letter in path.chars() {
        cx.simulate_input(&letter.to_string());
        settle(cx);
    }
    view.read_with(cx, |v, cx| {
        assert_eq!(v.folder.read(cx).value().as_ref(), path);
    });
}

/// The Workflows screen of `host` starting at `folder`, at the benchmark:
/// unlike a tab, it starts in whichever folder is typed.
#[cfg(unix)]
fn benchmark_screen<'a>(
    cx: &'a mut TestAppContext,
    host: &str,
    folder: &str,
) -> (Entity<WorkflowsView>, &'a mut VisualTestContext) {
    let host = match host {
        "" => crate::features::workflows::Host::local(),
        machine => crate::features::workflows::Host::machine(machine),
    };
    let folder = folder.to_owned();
    let (view, cx) = cx.add_window_view(|w, cx| {
        let mut v = WorkflowsView::on(host, folder, w, cx);
        v._poll = Task::ready(());
        v
    });
    cx.simulate_resize(size(px(900.), px(4000.)));
    // A run already started is not what is looked at here.
    poll(&view, cx);
    poll(&view, cx);
    if cx.debug_bounds("workflow-optimization").is_none() {
        click(&view, cx, "workflow-new");
    }
    click(&view, cx, "workflow-optimization");
    (view, cx)
}

#[cfg(unix)]
#[gpui_kit::test]
fn what_a_benchmark_form_filled_in_by_itself_follows_the_folder(cx: &mut TestAppContext) {
    let service = serve(vec![]);
    service.borrow_mut().extras = true;
    fake::set_at("me@zeno", answers(&service));
    cx.update(gpui_kit::init);
    let fresh = (["", "", "", "ms", "3", "20"].map(String::from), false);
    let kept = (["make bench", "make dump", "data", "req/s", "7", "12.5"].map(String::from), true);
    let known = ["make test", "make deps"].map(String::from);
    let none = ["", ""].map(String::from);
    let mine = (["make quick", "", "", "ops", "3", "20"].map(String::from), false);
    {
        let (view, cx) = benchmark_screen(cx, "", "/work");
        for (field, value) in [("goal", "g"), ("checks", "make test"), ("setup", "make deps")] {
            type_into(&view, cx, field, value);
        }
        let names = ["bench", "same", "protect", "unit", "runs", "noise"];
        for (field, value) in names.into_iter().zip(&kept.0) {
            type_into(&view, cx, field, value);
        }
        click(&view, cx, "opt-higher");
        click(&view, cx, "start-ready");
        assert_eq!(sent(&service).len(), 1);
    }
    {
        let (view, cx) = benchmark_screen(cx, "", "/work");
        assert_eq!(measured(&view, cx), kept);
        assert_eq!(commands_held(&view, cx), known);
        // The button, to a folder nothing is remembered of.
        click(&view, cx, "workflow-folder-change");
        cx.update(|w, cx| {
            view.update(cx, |v, cx| {
                v.folder.update(cx, |s, cx| s.set_value("/other", w, cx));
            })
        });
        settle(cx);
        assert_eq!(measured(&view, cx), fresh);
        assert_eq!(commands_held(&view, cx), none);
        // A path typed letter by letter through the remembered one.
        type_path(&view, cx, "/work");
        assert_eq!(measured(&view, cx), kept);
        assert_eq!(commands_held(&view, cx), known);
        cx.simulate_input("s");
        settle(cx);
        assert_eq!(measured(&view, cx), fresh);
        assert_eq!(commands_held(&view, cx), none);
        // What the person changed stays; what they did not goes with its folder.
        type_path(&view, cx, "/work");
        type_into(&view, cx, "bench", "make quick");
        type_into(&view, cx, "unit", "ops");
        type_path(&view, cx, "/other");
        assert_eq!(measured(&view, cx), mine);
        assert_eq!(commands_held(&view, cx), none);
        type_into(&view, cx, "goal", "g");
        type_into(&view, cx, "checks", "make check");
        click(&view, cx, "start-ready");
        assert_eq!(
            sent(&service),
            [("optimization.create".to_string(), json!({"goal":"g","repository":"/other",
                "checks":[{"command":"make check"}],"benchmark":{"command":"make quick"},
                "metric":{"unit":"ops","better":"lower"},"runs":3,"maxNoisePct":20.0}))]
        );
    }
    // Remembered for the folder and machine it was started in.
    for (host, folder, expected, commands) in [
        ("", "/other", &mine, ["make check", ""].map(String::from)),
        ("", "/work", &kept, known.clone()),
        ("ssh://me@zeno", "/work", &fresh, none.clone()),
        ("ssh://me@zeno", "/other", &fresh, none.clone()),
    ] {
        let (view, cx) = benchmark_screen(cx, host, folder);
        assert_eq!(&measured(&view, cx), expected, "{host} {folder}");
        assert_eq!(commands_held(&view, cx), commands, "{host} {folder}");
    }
}

#[cfg(unix)]
#[gpui_kit::test]
fn an_imported_template_replaces_the_built_in_entry(cx: &mut TestAppContext) {
    let service = serve(vec![]);
    service.borrow_mut().imported = true;
    let (view, cx) = open(cx);
    hidden(cx, &["workflow-optimization"]);
    click(&view, cx, "template-benchmark-optimization");
    shown(cx, &["opt-form"]);
    for (field, value) in [("goal", "g"), ("checks", "true"), ("bench", "true")] {
        type_into(&view, cx, field, value);
    }
    click(&view, cx, "start-ready");
    let sent = sent(&service);
    assert_eq!((&sent[0].1["template"], &sent[0].1["version"]), (&json!("benchmark-optimization"), &json!(1)));
}

#[gpui_kit::test]
fn creating_a_benchmark_run_says_it_is_being_prepared(cx: &mut TestAppContext) {
    serve(vec![optimization("running", "baseline")]);
    let (view, cx) = open(cx);
    view.update(cx, |v, cx| {
        assert!(v.begin(Some(Request::new("optimization.create", json!({"goal":"g"})))).is_some());
        cx.notify();
    });
    settle(cx);
    shown(cx, &["workflow-preparing"]);
}

#[cfg(unix)]
#[gpui_kit::test]
fn progress_says_what_is_measured_and_counts_agent_turns(cx: &mut TestAppContext) {
    let mut building = optimization("running", "build");
    building["optimization"]["current"] = json!({"id":"p1","run":"c-p1"});
    building["optimization"]["proposals"] = json!([{"id":"p1","title":"Cache the parse"}]);
    building["optimization"]["checksOn"] = json!("this machine");
    building["optimization"]["reason"] = json!("waiting for box");
    building["optimization"]["benchmark"] = json!({"name":"benchmark","command":"make bench"});
    let service = serve(vec![building, child()]);
    let (view, cx) = open(cx);
    view.update(cx, |v, _| v.selected = Some("o".into()));
    poll(&view, cx);
    shown(cx, &["opt-stage", "opt-measuring", "opt-round", "opt-target", "opt-metric", "opt-access", "opt-turns",
        "opt-unit-0", "opt-open-build", "opt-benchmark", "opt-other-checksOn", "opt-other-reason",
        "runs.pause", "runs.cancel"]);
    hidden(cx, &["workflow-progress", "opt-offer", "opt-outcome", "opt-baseline-raw"]);
    // Two analyst turns and three of the run building the change.
    view.read_with(cx, |v, _| {
        assert_eq!(v.page.as_ref().unwrap().service.agent_turns, Some(5));
    });
    click(&view, cx, "opt-baseline-runs");
    shown(cx, &["opt-baseline-raw"]);
    let mut measuring = optimization("running", "measure");
    measuring["seq"] = json!(7);
    measuring["optimization"]["current"] = json!({"id":"p1","run":"c-p1","commit":COMMIT});
    measuring["optimization"]["proposals"] = json!([{"id":"p1","title":"Cache the parse"}]);
    service.borrow_mut().runs[0] = measuring;
    poll(&view, cx);
    shown(cx, &["opt-measuring"]);
    click(&view, cx, "runs.cancel");
    assert!(sent(&service).is_empty(), "cancel needs confirmation");
    click(&view, cx, "runs.cancel");
    assert_eq!(sent(&service)[0].0, "runs.cancel");
}

#[cfg(unix)]
#[gpui_kit::test]
fn picking_sends_the_chosen_proposals_of_the_shown_list(cx: &mut TestAppContext) {
    let service = serve(vec![picking()]);
    let (view, cx) = open(cx);
    shown(cx, &["opt-proposal-p1", "opt-proposal-p2", "opt-not-offered", "opt-pick-none", "opt-send-back-disabled",
        "opt-comment"]);
    hidden(cx, &["opt-rejected-0"]);
    click(&view, cx, "opt-not-offered");
    shown(cx, &["opt-rejected-0"]);
    hidden(cx, &["opt-pick", "opt-picked-p1", "opt-offer"]);
    click(&view, cx, "opt-proposal-p2");
    click(&view, cx, "opt-proposal-p1");
    shown(cx, &["opt-pick", "opt-picked-p1", "opt-picked-p2"]);
    click(&view, cx, "opt-pick");
    assert_eq!(
        sent(&service),
        [("optimization.pick".to_string(), json!({"id":"o","list":"list-1","proposals":["p1","p2"]}))]
    );
    // A new list starts with nothing chosen; trying none is asked twice.
    let mut next = picking();
    next["seq"] = json!(8);
    next["optimization"]["list"] = json!("list-2");
    service.borrow_mut().runs[0] = next;
    poll(&view, cx);
    hidden(cx, &["opt-pick", "opt-picked-p1"]);
    click(&view, cx, "opt-pick-none");
    assert!(sent(&service).is_empty());
    click(&view, cx, "opt-pick-none");
    assert_eq!(
        sent(&service),
        [("optimization.pick".to_string(), json!({"id":"o","list":"list-2","proposals":[]}))]
    );
    type_into(&view, cx, "comment", "Look at caching");
    click(&view, cx, "opt-send-back");
    assert_eq!(
        sent(&service),
        [("optimization.send_back".to_string(), json!({"id":"o","list":"list-2","feedback":"Look at caching"}))]
    );
    view.update(cx, |v, _| {
        let stale = Request::new("optimization.pick", json!({"id":"o","list":"list-1","proposals":[]}));
        assert!(v.begin(Some(stale)).is_none());
    });
}

#[cfg(unix)]
#[gpui_kit::test]
fn results_are_a_table_that_claims_only_measured_gains(cx: &mut TestAppContext) {
    let service = serve(vec![offered()]);
    let (view, cx) = open(cx);
    shown(cx, &["opt-result-0", "opt-result-1", "opt-result-2", "opt-result-3", "opt-verdict-0-faster",
        "opt-verdict-1-slower", "opt-verdict-2-close", "opt-verdict-3-unbuilt"]);
    hidden(cx, &["opt-verdict-2-faster", "opt-raw-0"]);
    // Columns line up from row to row.
    assert_eq!(bounds(cx, "opt-verdict-0-faster").left(), bounds(cx, "opt-verdict-2-close").left());
    click(&view, cx, "opt-raw-toggle-0");
    shown(cx, &["opt-raw-0"]);
    drop(service);
}

#[cfg(unix)]
#[gpui_kit::test]
fn approve_only_the_offer_shown_with_its_results_and_diff(cx: &mut TestAppContext) {
    let service = serve(vec![offered()]);
    let (view, cx) = open(cx);
    shown(cx, &["opt-offer", "opt-commit", "opt-diff", "opt-result-0", "opt-review-offer"]);
    hidden(cx, &["opt-approve", "opt-another", "opt-cannot-approve"]);
    click(&view, cx, "opt-review-offer");
    shown(cx, &["opt-approve", "opt-another"]);
    assert!(sent(&service).is_empty());
    // Other results take the consent back.
    service.borrow_mut().runs[0]["optimization"]["offer"]["checks"] = json!("other");
    poll(&view, cx);
    hidden(cx, &["opt-approve"]);
    click(&view, cx, "opt-review-offer");
    click(&view, cx, "opt-approve");
    assert_eq!(
        sent(&service),
        [("optimization.approve".to_string(), json!({"id":"o","commit":COMMIT,"checks":"other"}))]
    );
    type_into(&view, cx, "comment", "Try the allocator");
    click(&view, cx, "opt-review-offer");
    click(&view, cx, "opt-another");
    assert_eq!(
        sent(&service),
        [("optimization.round".to_string(), json!({"id":"o","commit":COMMIT,"checks":"other",
            "feedback":"Try the allocator"}))]
    );
    view.update(cx, |v, _| {
        let unshown = Request::new("optimization.approve", json!({"id":"o","commit":COMMIT,"checks":"other"}));
        assert!(v.pending.is_none() && v.begin(Some(unshown)).is_none());
    });
}

#[cfg(unix)]
#[gpui_kit::test]
fn an_unmeasured_offer_an_unread_diff_or_the_last_round_limit_the_choices(cx: &mut TestAppContext) {
    let mut doubtful = offered();
    doubtful["optimization"]["changes"][0]["decision"] = json!("unresolved");
    doubtful["optimization"]["round"] = json!(3);
    let service = serve(vec![doubtful]);
    let (view, cx) = open(cx);
    shown(cx, &["opt-cannot-approve", "opt-verdict-0-uncounted"]);
    click(&view, cx, "opt-review-offer");
    hidden(cx, &["opt-approve", "opt-another", "opt-verdict-0-faster"]);
    let mut next = offered();
    next["seq"] = json!(9);
    next["optimization"]["offer"]["commit"] = json!("f".repeat(40));
    next["optimization"]["kept"] = json!("f".repeat(40));
    {
        let mut s = service.borrow_mut();
        s.runs[0] = next;
        s.diff = Err(());
    }
    poll(&view, cx);
    shown(cx, &["opt-diff-error", "opt-diff-retry"]);
    click(&view, cx, "opt-review-offer");
    hidden(cx, &["opt-approve", "opt-diff"]);
    service.borrow_mut().diff = Ok("+80\n".into());
    click(&view, cx, "opt-diff-retry");
    click(&view, cx, "opt-review-offer");
    shown(cx, &["opt-diff", "opt-approve"]);
}

#[cfg(unix)]
#[gpui_kit::test]
fn a_question_is_answered_by_retrying_the_one_shown(cx: &mut TestAppContext) {
    let mut asking = optimization("asking", "baseline");
    asking["optimization"]["question"] = json!({"id":"q1","kind":"baseline","reason":"Baseline: too noisy"});
    let service = serve(vec![asking]);
    let (view, cx) = open(cx);
    shown(cx, &["opt-question", "opt-retry"]);
    hidden(cx, &["opt-offer", "opt-comment", "workflow-stopped"]);
    click(&view, cx, "opt-retry");
    assert_eq!(sent(&service), [("optimization.retry".to_string(), json!({"id":"o","question":"q1"}))]);
    view.update(cx, |v, _| {
        let stale = Request::new("optimization.retry", json!({"id":"o","question":"q0"}));
        assert!(v.begin(Some(stale)).is_none());
    });
}

#[gpui_kit::test]
fn the_end_shows_the_branch_or_that_nothing_won_and_what_was_left_behind(cx: &mut TestAppContext) {
    let mut delivered = optimization("completed", "deliver");
    delivered["optimization"]["outcome"] = json!("delivered");
    delivered["optimization"]["kept"] = json!(COMMIT);
    delivered["optimization"]["leftovers"] = json!(["box:/tmp/gw-bench-1"]);
    let service = serve(vec![delivered]);
    let (view, cx) = open(cx);
    shown(cx, &["opt-outcome", "opt-branch", "opt-copy", "opt-leftovers", "opt-leftover-0"]);
    hidden(cx, &["opt-nothing", "opt-access", "runs.cancel"]);
    assert!(bounds(cx, "opt-outcome").bottom() <= bounds(cx, "opt-unit-0").top());
    click(&view, cx, "opt-copy");
    assert_eq!(cx.read_from_clipboard().and_then(|c| c.text()), Some("git log -p gw/o".into()));
    let mut nothing = optimization("completed", "measure");
    nothing["seq"] = json!(8);
    nothing["optimization"]["outcome"] = json!("nothing_won");
    service.borrow_mut().runs[0] = nothing;
    poll(&view, cx);
    shown(cx, &["opt-nothing"]);
    hidden(cx, &["opt-branch", "opt-copy", "opt-leftover-0"]);
    // An outcome this app does not know promises no branch.
    let mut unknown = optimization("completed", "deliver");
    unknown["seq"] = json!(9);
    unknown["optimization"]["outcome"] = json!("parked");
    service.borrow_mut().runs[0] = unknown;
    poll(&view, cx);
    shown(cx, &["opt-outcome"]);
    hidden(cx, &["opt-branch", "opt-nothing"]);
}

#[cfg(unix)]
#[gpui_kit::test]
fn a_run_that_builds_a_change_offers_no_decision_and_links_to_its_owner(cx: &mut TestAppContext) {
    let mut building = optimization("running", "build");
    building["optimization"]["current"] = json!({"id":"p1","run":"c-p1"});
    serve(vec![building, child()]);
    let (view, cx) = open(cx);
    // The child waits for a moment; it is not what the user is asked to look at.
    view.read_with(cx, |v, _| assert_eq!(v.selected.as_deref(), Some("o")));
    click(&view, cx, "opt-open-build");
    view.read_with(cx, |v, _| assert_eq!(v.selected.as_deref(), Some("c-p1")));
    shown(cx, &["opt-child-note", "opt-parent", "impl-phase"]);
    hidden(cx, &["impl-offer", "impl-review-offer", "impl-approve", "runs.pause", "runs.cancel"]);
    click(&view, cx, "opt-parent");
    view.read_with(cx, |v, _| assert_eq!(v.selected.as_deref(), Some("o")));
}

#[cfg(unix)]
#[gpui_kit::test]
fn the_benchmark_screens_wrap_in_a_narrow_window(cx: &mut TestAppContext) {
    let mut s = offered();
    s["optimization"]["changes"][0]["title"] = json!("a long title ".repeat(12));
    s["optimization"]["leftovers"] = json!([format!("box:/tmp/gw-bench-{}", "x".repeat(60))]);
    serve(vec![s]);
    let (view, cx) = open(cx);
    cx.simulate_resize(size(px(420.), px(9000.)));
    settle(cx);
    click(&view, cx, "opt-review-offer");
    for id in ["opt-stage", "opt-metric", "opt-turns", "opt-unit-0", "opt-leftover-0", "opt-commit",
        "opt-result-0", "opt-verdict-0-faster", "opt-diff", "opt-comment", "opt-approve"]
    {
        let at = bounds(cx, id);
        assert!(at.left() >= px(0.) && at.right() <= px(420.), "{id}: {at:?}");
    }
}

#[gpui_kit::test]
fn a_named_change_run_links_to_its_optimization_without_having_seen_it(cx: &mut TestAppContext) {
    let mut named = child();
    named["run"]["goal"] = json!("Whatever the service calls it");
    named["implementation"]["phases"] = json!([{"id":"change","title":"Cache the parse"}]);
    named["implementation"]["parent"] = json!({"runId":"o","changeId":"p1"});
    serve(vec![optimization("running", "build"), named]);
    let (view, cx) = open(cx);
    view.update(cx, |v, _| v.selected = Some("c-p1".into()));
    poll(&view, cx);
    shown(cx, &["opt-child-note", "opt-parent", "run-child-c-p1"]);
    hidden(cx, &["impl-offer", "impl-review-offer", "impl-approve", "runs.pause", "runs.cancel"]);
    // Nested under its optimization, one row high like the others.
    let (parent, row) = (bounds(cx, "run-o"), bounds(cx, "run-c-p1"));
    assert!(row.top() >= parent.bottom() && row.size.height == parent.size.height);
    click(&view, cx, "opt-parent");
    view.read_with(cx, |v, _| assert_eq!(v.selected.as_deref(), Some("o")));
}

#[cfg(unix)]
#[gpui_kit::test]
fn a_users_run_with_a_similar_goal_keeps_its_decisions(cx: &mut TestAppContext) {
    let mut own = child();
    own["implementation"]["phases"] = json!([{"id":"goal","title":"Cache the parse","goal":"Cache it"}]);
    serve(vec![own]);
    let (_, cx) = open(cx);
    shown(cx, &["impl-offer", "impl-review-offer", "runs.cancel"]);
    hidden(cx, &["opt-child-note", "run-child-c-p1"]);
}

#[gpui_kit::test]
fn differences_are_worded_as_measured(cx: &mut TestAppContext) {
    let service = serve(vec![offered()]);
    let (view, cx) = open(cx);
    shown(cx, &["opt-difference-0-faster", "opt-difference-1-slower", "opt-difference-2-noise",
        "opt-verdict-0-faster", "opt-verdict-1-slower"]);
    hidden(cx, &["opt-difference-2-faster"]);
    // A size is not faster or slower.
    let mut memory = offered();
    memory["seq"] = json!(7);
    memory["optimization"]["metric"]["unit"] = json!("MB");
    service.borrow_mut().runs[0] = memory;
    poll(&view, cx);
    shown(cx, &["opt-difference-0-better", "opt-difference-1-worse", "opt-difference-2-noise",
        "opt-verdict-0-better", "opt-verdict-1-worse"]);
    hidden(cx, &["opt-difference-0-faster", "opt-verdict-0-faster"]);
}

#[cfg(unix)]
#[gpui_kit::test]
fn files_that_must_not_change_are_sent_and_newer_fields_wait_for_the_service(cx: &mut TestAppContext) {
    let service = serve(vec![]);
    let (view, cx) = open(cx);
    click(&view, cx, "workflow-optimization");
    click(&view, cx, "opt-remote");
    shown(cx, &["opt-protect", "opt-remote-note"]);
    hidden(cx, &["opt-same", "opt-checks-here", "opt-checks-there", "opt-remote-note-host"]);
    for (field, value) in [("goal", "g"), ("checks", "make test"), ("setup", "make deps"), ("bench", "b"),
        ("host", "box"), ("protect", "../x")]
    {
        type_into(&view, cx, field, value);
    }
    shown(cx, &["start-disabled", "opt-invalid"]);
    type_into(&view, cx, "protect", "bench/\ndata/golden.txt");
    click(&view, cx, "start-ready");
    let first = sent(&service);
    assert_eq!(first[0].1["protect"], json!(["bench", "data/golden.txt"]));
    assert_eq!(first[0].1.get("sameOutput"), None);
    assert_eq!(first[0].1["checks"], json!([{"command":"make test"}]));
    // A service that takes them shows where checks run and the command.
    service.borrow_mut().extras = true;
    service.borrow_mut().runs.clear();
    view.update(cx, |v, _| {
        v.selected = None;
        v.page = None;
    });
    poll(&view, cx);
    shown(cx, &["opt-same", "opt-checks-here", "opt-checks-there", "opt-remote-note-host"]);
    hidden(cx, &["opt-remote-note"]);
    click(&view, cx, "opt-checks-here");
    type_into(&view, cx, "goal", "g");
    type_into(&view, cx, "same", "make checksum");
    click(&view, cx, "start-ready");
    let second = sent(&service);
    assert_eq!(second[0].1["sameOutput"], json!({"command":"make checksum"}));
    assert_eq!(second[0].1["checks"], json!([{"command":"make test","local":true}]));
    assert_eq!(second[0].1["setup"], json!([{"command":"make deps","local":true}]));
}

#[cfg(unix)]
#[gpui_kit::test]
fn a_run_says_what_it_protects_compares_and_where_its_checks_run(cx: &mut TestAppContext) {
    let mut s = offered();
    let o = &mut s["optimization"];
    o["target"] = json!("ssh");
    o["host"] = json!("box");
    o["protect"] = json!(["bench"]);
    o["sameOutput"] = json!({"name":"same output","command":"make checksum"});
    o["commands"] = json!([{"name":"check-1","command":"make test","local":true},{"name":"check-2","command":"x"}]);
    o["changes"][1]["decision"] = json!("no_number");
    o["changes"][1]["output"] = json!("different");
    o["changes"][1]["units"] = json!([]);
    o["changes"][1]["reason"] = json!("the same-output command printed other bytes than the kept commit \
        (12 bytes, kept 12)");
    o["changes"][0]["output"] = json!("identical");
    serve(vec![s]);
    let (view, cx) = open(cx);
    shown(cx, &["opt-protected", "opt-same-command", "opt-checks-local", "opt-output-0", "opt-output-1",
        "opt-verdict-1-output", "opt-reason-1", "opt-difference-0-faster", "opt-target-ssh"]);
    // Nothing was measured, so no empty number columns; its reason stands there.
    hidden(cx, &["opt-output-2", "opt-other-sameOutput", "opt-other-host", "opt-difference-1-none",
        "opt-target-here"]);
    cx.simulate_resize(size(px(420.), px(9000.)));
    settle(cx);
    let at = bounds(cx, "opt-reason-1");
    assert!(at.left() >= px(0.) && at.right() <= px(420.), "{at:?}");
    drop(view);
}

#[gpui_kit::test]
fn an_ssh_alias_named_local_is_not_this_machine(cx: &mut TestAppContext) {
    let mut s = offered();
    s["optimization"]["target"] = json!("ssh");
    s["optimization"]["host"] = json!("local");
    let service = serve(vec![s]);
    let (view, cx) = open(cx);
    shown(cx, &["opt-target-ssh"]);
    hidden(cx, &["opt-target-here", "opt-other-host"]);
    let mut here = offered();
    here["seq"] = json!(7);
    service.borrow_mut().runs[0] = here;
    poll(&view, cx);
    shown(cx, &["opt-target-here"]);
    hidden(cx, &["opt-target-ssh"]);
}

#[gpui_kit::test]
fn any_run_says_what_it_waits_for_and_what_it_left_behind(cx: &mut TestAppContext) {
    let mut waiting = child();
    waiting["run"]["status"] = json!("running");
    waiting["waiting"] = json!(["agent turn waits for this machine: measurement of run ID runs there"]);
    waiting["leftovers"] = json!(["box:/tmp/gw-bench-9"]);
    waiting["leftovers"] = json!([
        "box:/tmp/gw-bench-9",
        format!("box:/tmp/gw-bench-9 may remain: {}", "denied ".repeat(30)),
        format!("Folder /work/{} could not be removed", "long/".repeat(30))]);
    let service = serve(vec![waiting]);
    let (view, cx) = open(cx);
    shown(cx, &["workflow-waiting-0", "workflow-leftovers", "workflow-leftover-0",
        "workflow-leftover-2"]);
    cx.simulate_resize(size(px(420.), px(9000.)));
    settle(cx);
    for id in ["workflow-leftovers", "workflow-leftover-1", "workflow-leftover-2"] {
        let at = bounds(cx, id);
        assert!(at.left() >= px(0.) && at.right() <= px(420.), "{id}: {at:?}");
    }
    // It changes without a new sequence number.
    service.borrow_mut().runs[0]["waiting"] = json!("odd");
    service.borrow_mut().runs[0]["leftovers"] = Value::Null;
    poll(&view, cx);
    hidden(cx, &["workflow-waiting-0", "workflow-leftovers", "workflow-leftover-0"]);
}

/// A change the run dropped before it could be measured.
fn unmeasured(id: &str, decision: &str, checks: &str, reason: &str, changed: Value) -> Value {
    json!({"id":id,"title":format!("change {id}"),"checks":checks,"decision":decision,"kept":false,
        "reason":reason,"changed":changed,"units":[]})
}

const FORBIDDEN: &str = "it changes test/test.cpp, which your commands run or you protected";
const UNBUILT: &str = "could not be built: not clean after 5 review rounds";

fn dropped() -> [Value; 2] {
    [
        unmeasured("p2", "no_number", "not run", FORBIDDEN, json!(["test/test.cpp"])),
        unmeasured("p3", "not_built", "failed", UNBUILT, json!([])),
    ]
}

fn narrow(cx: &mut VisualTestContext, ids: &[&'static str]) {
    cx.simulate_resize(size(px(420.), px(9000.)));
    settle(cx);
    for id in ids {
        let at = bounds(cx, id);
        assert!(at.left() >= px(0.) && at.right() <= px(420.), "{id}: {at:?}");
    }
}

#[gpui_kit::test]
fn each_change_says_why_and_shows_no_empty_columns(cx: &mut TestAppContext) {
    let [forbidden, unbuilt] = dropped();
    // Too noisy: runs and their spread, but no difference.
    let mut noisy = change("p4", "unresolved", "passed", 80, 79, 1.25);
    let unit = noisy["units"][0].as_object_mut().unwrap();
    for key in ["before", "after", "diffPct"] {
        unit.remove(key);
    }
    let mut s = optimization("completed", "measure");
    s["optimization"]["changes"] =
        json!([change("p1", "won", "passed", 100, 80, 20.), forbidden, unbuilt, noisy]);
    serve(vec![s]);
    let (view, cx) = open(cx);
    shown(cx, &["opt-reason-0", "opt-reason-1", "opt-reason-2", "opt-reason-3", "opt-changed-0",
        "opt-changed-1", "opt-before-0", "opt-noise-0", "opt-difference-0-faster", "opt-raw-toggle-0",
        "opt-noise-3", "opt-raw-toggle-3", "opt-verdict-1-nonumber", "opt-verdict-2-unbuilt"]);
    hidden(cx, &["opt-changed-2", "opt-before-1", "opt-noise-1", "opt-difference-1-none",
        "opt-raw-toggle-1", "opt-before-2", "opt-noise-2", "opt-difference-2-none", "opt-raw-toggle-2",
        "opt-before-3", "opt-difference-3-none"]);
    click(&view, cx, "opt-raw-toggle-0");
    shown(cx, &["opt-raw-0"]);
    narrow(cx, &["opt-reason-1", "opt-reason-2", "opt-changed-1"]);
}

#[gpui_kit::test]
fn when_nothing_won_the_ending_says_why_before_the_details(cx: &mut TestAppContext) {
    let mut s = optimization("completed", "measure");
    s["optimization"]["outcome"] = json!("nothing_won");
    s["optimization"]["changes"] = json!(dropped());
    let service = serve(vec![s]);
    let (view, cx) = open(cx);
    shown(cx, &["opt-nothing", "opt-why-0-nonumber", "opt-why-1-unbuilt"]);
    assert!(bounds(cx, "opt-why-1-unbuilt").bottom() <= bounds(cx, "opt-unit-0").top());
    narrow(cx, &["opt-why-0-nonumber", "opt-why-1-unbuilt"]);
    let mut delivered = optimization("completed", "deliver");
    delivered["seq"] = json!(8);
    delivered["optimization"]["outcome"] = json!("delivered");
    delivered["optimization"]["changes"] = json!(dropped());
    service.borrow_mut().runs[0] = delivered;
    poll(&view, cx);
    hidden(cx, &["opt-why-0-nonumber"]);
}

#[cfg(unix)]
#[gpui_kit::test]
fn files_the_commands_name_are_warned_about_without_blocking_approval(cx: &mut TestAppContext) {
    let note = format!("this change edits files that the check \"lint\" names: src/{}.py", "a".repeat(90));
    let mut s = offered();
    let o = &mut s["optimization"];
    o["changes"][0]["touchesChecks"] = json!(["src/a.py"]);
    o["changes"][0]["touchesChecksCount"] = json!(1);
    o["changes"][0]["touchesChecksNotes"] = json!([note]);
    o["offer"]["touchesChecksNotes"] = json!([format!("p1: {note}")]);
    let service = serve(vec![s]);
    let (view, cx) = open(cx);
    shown(cx, &["opt-touches-0"]);
    hidden(cx, &["opt-touches-1", "opt-change-other-0-touchesChecks",
        "opt-change-other-0-touchesChecksCount", "opt-change-other-0-touchesChecksNotes", "opt-look"]);
    click(&view, cx, "opt-review-offer");
    shown(cx, &["opt-look", "opt-look-0", "opt-approve"]);
    narrow(cx, &["opt-touches-0", "opt-look", "opt-look-0", "opt-approve"]);
    click(&view, cx, "opt-approve");
    assert_eq!(sent(&service)[0].0, "optimization.approve");
}

#[cfg(unix)]
#[gpui_kit::test]
fn an_offer_without_notes_has_no_warning(cx: &mut TestAppContext) {
    serve(vec![offered()]);
    let (view, cx) = open(cx);
    click(&view, cx, "opt-review-offer");
    shown(cx, &["opt-approve"]);
    hidden(cx, &["opt-look", "opt-touches-0"]);
}

#[gpui_kit::test]
fn a_decision_this_app_does_not_know_is_neutral_and_never_a_gain(cx: &mut TestAppContext) {
    let mut s = offered();
    let o = &mut s["optimization"];
    o["changes"][0]["decision"] = json!("held_for_review");
    o["changes"][0]["notedBy"] = json!(["reviewer: the cache is never cleared"]);
    let service = serve(vec![s]);
    let (view, cx) = open(cx);
    // Its numbers, reason and whatever else it carries stay readable.
    shown(cx, &["opt-verdict-0-other", "opt-difference-0-unjudged", "opt-before-0", "opt-reason-0",
        "opt-change-other-0-notedBy"]);
    hidden(cx, &["opt-verdict-0-faster"]);
    click(&view, cx, "opt-review-offer");
    hidden(cx, &["opt-approve"]);
    let mut over = optimization("completed", "measure");
    over["seq"] = json!(8);
    over["optimization"]["outcome"] = json!("nothing_won");
    over["optimization"]["changes"] = json!([service.borrow().runs[0]["optimization"]["changes"][0]]);
    service.borrow_mut().runs[0] = over;
    poll(&view, cx);
    shown(cx, &["opt-why-0-other"]);
}

/// A win the run is still reviewing, or asking about.
fn current(status: &str, stage: &str) -> Value {
    let mut s = optimization(status, stage);
    let mut measured = change("p1", "won", "passed", 100, 80, 20.);
    measured["commit"] = json!(COMMIT);
    s["optimization"]["proposals"] = picking()["optimization"]["proposals"].clone();
    s["optimization"]["current"] = json!({"id":"p1","run":"c-p1","commit":COMMIT,"measured":measured});
    s
}

fn finding() -> Value {
    json!({"reviewer":"race","where":"src/parse:12","problem":"the cache is never cleared ".repeat(8),
        "fix":"clear it when the input changes"})
}

fn unclean() -> Value {
    let mut s = current("asking", "build");
    let o = &mut s["optimization"];
    o["current"]["unclean"] = json!({"reason":"won but is not clean","findings":[finding()]});
    o["question"] = json!({"id":"q7","kind":"unclean","reason":"change p1 won but is not clean"});
    s
}

#[gpui_kit::test]
fn a_win_under_review_shows_its_numbers_but_not_as_kept(cx: &mut TestAppContext) {
    let service = serve(vec![current("running", "build")]);
    let (view, cx) = open(cx);
    shown(cx, &["opt-now", "opt-now-title-reviewing", "opt-now-result-0", "opt-now-before-0",
        "opt-now-difference-0-faster", "opt-now-verdict-0-review", "opt-now-reason-0"]);
    hidden(cx, &["opt-now-verdict-0-faster", "opt-approve", "opt-review-offer", "opt-skip"]);
    // The next measurement is of another commit, and an older service sends none.
    let mut again = current("running", "measure");
    again["seq"] = json!(7);
    let mut older = current("running", "build");
    older["seq"] = json!(8);
    older["optimization"]["current"].as_object_mut().unwrap().remove("measured");
    for next in [again, older] {
        service.borrow_mut().runs[0] = next;
        poll(&view, cx);
        hidden(cx, &["opt-now"]);
    }
}

#[cfg(unix)]
#[gpui_kit::test]
fn a_win_the_reviewers_object_to_can_be_retried_with_a_comment(cx: &mut TestAppContext) {
    let service = serve(vec![unclean()]);
    let (view, cx) = open(cx);
    shown(cx, &["opt-now-title-objected", "opt-now-verdict-0-objects", "opt-now-before-0",
        "opt-now-finding-0-0", "opt-comment", "opt-retry", "opt-skip"]);
    hidden(cx, &["opt-approve", "opt-review-offer", "opt-skip-confirm"]);
    narrow(cx, &["opt-now-finding-0-0", "opt-comment", "opt-retry", "opt-skip"]);
    click(&view, cx, "opt-retry");
    assert_eq!(sent(&service), [("optimization.retry".to_string(), json!({"id":"o","question":"q7"}))]);
    type_into(&view, cx, "comment", "clear the cache on change");
    click(&view, cx, "opt-retry");
    assert_eq!(sent(&service), [("optimization.retry".to_string(),
        json!({"id":"o","question":"q7","feedback":"clear the cache on change"}))]);
    view.read_with(cx, |v, cx| {
        assert_eq!(v.optimization.comment.as_ref().unwrap().read(cx).value().as_ref(), "");
    });
}

#[cfg(unix)]
#[gpui_kit::test]
fn going_on_without_it_is_asked_twice_and_keeps_nothing(cx: &mut TestAppContext) {
    let service = serve(vec![unclean()]);
    let (view, cx) = open(cx);
    click(&view, cx, "opt-skip");
    assert!(sent(&service).is_empty());
    shown(cx, &["opt-skip-confirm"]);
    // Another question asks again.
    let mut next = unclean();
    next["seq"] = json!(7);
    next["optimization"]["question"]["id"] = json!("q8");
    service.borrow_mut().runs[0] = next;
    poll(&view, cx);
    hidden(cx, &["opt-skip-confirm"]);
    click(&view, cx, "opt-skip");
    click(&view, cx, "opt-skip-confirm");
    assert_eq!(sent(&service), [("optimization.skip".to_string(), json!({"id":"o","question":"q8"}))]);
    view.update(cx, |v, _| {
        let stale = Request::new("optimization.skip", json!({"id":"o","question":"q7"}));
        assert!(v.begin(Some(stale)).is_none());
    });
}

/// The words drawn inside `id`.
fn worded(cx: &mut VisualTestContext, id: &'static str) -> String {
    let at = bounds(cx, id);
    crate::shared::copy::drawn::take();
    cx.update(|window, _| window.refresh());
    settle(cx);
    let texts = crate::shared::copy::drawn::take().into_iter();
    let inside = texts.filter(|text| at.contains(&text.bounds.center()));
    let mut words: Vec<String> = inside.map(|text| text.shown.to_string()).collect();
    words.dedup();
    words.join("\n")
}

/// A win held because a reviewer gave no usable answer, and nothing else.
fn unreviewed() -> Value {
    let mut s = unclean();
    let why = "won but is not clean: review:frugality did not finish 3 times: \
               Return valid JSON without duplicate keys";
    let o = &mut s["optimization"];
    o["current"]["unclean"] = json!({"reason":why,"findings":[]});
    o["question"]["reason"] = json!(format!("change p1 {why}"));
    s
}

#[cfg(unix)]
const PLAIN: &str = "The frugality reviewer gave no usable answer in 3 tries: \
                     Return valid JSON without duplicate keys";

#[cfg(unix)]
#[gpui_kit::test]
fn a_win_whose_review_did_not_finish_says_so_in_plain_words(cx: &mut TestAppContext) {
    let service = serve(vec![unreviewed()]);
    let (view, cx) = open(cx);
    assert_eq!(
        worded(cx, "opt-now-title-unfinished"),
        "Faster, but its review is not finished"
    );
    assert_eq!(worded(cx, "opt-now-verdict-0-unfinished"), "Review not finished");
    assert!(worded(cx, "opt-question").contains(PLAIN), "{}", worded(cx, "opt-question"));
    assert_eq!(worded(cx, "opt-asked"), PLAIN);
    assert_eq!(worded(cx, "opt-skip"), "Drop this change");
    click(&view, cx, "opt-skip");
    assert_eq!(worded(cx, "opt-skip-confirm"), "Confirm: drop this change");
    assert!(sent(&service).is_empty());
    click(&view, cx, "opt-skip-confirm");
    assert_eq!(sent(&service), [("optimization.skip".to_string(), json!({"id":"o","question":"q7"}))]);
}

#[gpui_kit::test]
fn a_change_dropped_unreviewed_or_objected_to_says_which(cx: &mut TestAppContext) {
    let mut run = offered();
    let mut unreviewed = change("p1", "won_not_clean", "passed", 100, 80, 20.);
    unreviewed["reason"] = json!("won but is not clean: review:race did not finish 3 times: x");
    unreviewed["findings"] = json!([]);
    let mut objected = change("p2", "won_not_clean", "passed", 100, 80, 20.);
    objected["reason"] = json!("won but is not clean: race: src/a: b; it did not finish");
    objected["findings"] = json!([finding()]);
    run["optimization"]["changes"] = json!([unreviewed, objected]);
    let mut skipped = current("running", "build");
    skipped["optimization"]["current"]["skipped"] = json!(true);
    let service = serve(vec![run]);
    let (view, cx) = open(cx);
    assert_eq!(
        worded(cx, "opt-verdict-0-notclean"),
        "Faster, but not kept: its review did not finish"
    );
    assert_eq!(
        worded(cx, "opt-verdict-1-notclean"),
        "Faster, but not kept: reviewers still objected"
    );
    skipped["seq"] = json!(20);
    service.borrow_mut().runs[0] = skipped;
    poll(&view, cx);
    assert_eq!(
        worded(cx, "opt-now-title-skipped"),
        "Measured, not kept: you dropped it"
    );
}

/// The same words where the metric is not a time.
#[gpui_kit::test]
fn an_unfinished_review_of_a_better_number_is_not_called_faster(cx: &mut TestAppContext) {
    let mut s = unreviewed();
    s["optimization"]["metric"] = json!({"unit":"ops","better":"higher"});
    serve(vec![s]);
    let (_, cx) = open(cx);
    assert_eq!(
        worded(cx, "opt-now-title-unfinished"),
        "Better, but its review is not finished"
    );
}

#[gpui_kit::test]
fn other_questions_take_no_comment_and_offer_no_skip(cx: &mut TestAppContext) {
    let mut s = current("asking", "build");
    s["optimization"]["question"] = json!({"id":"q1","kind":"service","reason":"the host did not answer"});
    serve(vec![s]);
    let (view, cx) = open(cx);
    shown(cx, &["opt-retry"]);
    hidden(cx, &["opt-skip", "opt-comment"]);
    view.update(cx, |v, _| {
        for request in [
            Request::new("optimization.skip", json!({"id":"o","question":"q1"})),
            Request::new("optimization.retry", json!({"id":"o","question":"q1","feedback":"x"})),
        ] {
            assert!(v.begin(Some(request)).is_none());
        }
    });
}

#[gpui_kit::test]
fn the_users_answer_to_the_objections_is_shown(cx: &mut TestAppContext) {
    let mut retried = current("running", "build");
    retried["optimization"]["current"]["comment"] = json!("clear the cache on change");
    let service = serve(vec![retried]);
    let (view, cx) = open(cx);
    shown(cx, &["opt-now-title-reviewing", "opt-now-comment"]);
    let mut skipped = current("running", "build");
    skipped["seq"] = json!(7);
    skipped["optimization"]["current"]["skipped"] = json!(true);
    service.borrow_mut().runs[0] = skipped;
    poll(&view, cx);
    shown(cx, &["opt-now-title-skipped", "opt-now-verdict-0-notkept"]);
    hidden(cx, &["opt-now-comment", "opt-now-title-reviewing"]);
}

#[gpui_kit::test]
fn a_change_recorded_as_not_clean_lists_what_reviewers_objected(cx: &mut TestAppContext) {
    let mut s = optimization("completed", "measure");
    let mut recorded = change("p1", "won_not_clean", "passed", 100, 80, 20.);
    recorded["units"][0]["decision"] = json!("won");
    recorded["findings"] = json!([finding()]);
    s["optimization"]["outcome"] = json!("nothing_won");
    s["optimization"]["changes"] = json!([recorded]);
    serve(vec![s]);
    let (_, cx) = open(cx);
    shown(cx, &["opt-verdict-0-notclean", "opt-difference-0-faster", "opt-finding-0-0",
        "opt-why-0-notclean"]);
    hidden(cx, &["opt-change-other-0-findings", "opt-verdict-0-faster"]);
    narrow(cx, &["opt-finding-0-0", "opt-why-0-notclean"]);
}

#[gpui_kit::test]
fn a_dropped_changes_run_says_dropped_only_when_the_optimization_says_so(cx: &mut TestAppContext) {
    let mut building = child();
    building["run"]["status"] = json!("cancelled");
    building["implementation"]["status"] = json!("cancelled");
    building["implementation"]["parent"] = json!({"runId":"o","changeId":"p1"});
    // A cancelled optimization records no change for the run it cancels.
    let service = serve(vec![optimization("cancelled", "build"), building]);
    let (view, cx) = open(cx);
    hidden(cx, &["run-dropped-c-p1"]);
    let mut recorded = optimization("completed", "measure");
    recorded["seq"] = json!(7);
    let mut lost = change("p1", "lost", "passed", 80, 90, -12.5);
    lost["run"] = json!("c-p1");
    recorded["optimization"]["changes"] = json!([lost]);
    service.borrow_mut().runs[0] = recorded;
    poll(&view, cx);
    shown(cx, &["run-dropped-c-p1"]);
    hidden(cx, &["run-dropped-o", "workflow-dropped"]);
    view.update(cx, |v, _| v.selected = Some("c-p1".into()));
    poll(&view, cx);
    shown(cx, &["run-dropped-c-p1", "workflow-dropped"]);
}

#[gpui_kit::test]
fn the_decision_sits_between_its_title_and_the_numbers(cx: &mut TestAppContext) {
    let mut s = offered();
    s["optimization"]["changes"][0]["title"] = json!("Cache the parsed syntax tree between calls");
    serve(vec![s]);
    let (_, cx) = open(cx);
    for width in [900., 780., 420.] {
        cx.simulate_resize(size(px(width), px(9000.)));
        settle(cx);
        assert!(bounds(cx, "opt-title-0").bottom() <= bounds(cx, "opt-verdict-0-faster").top(), "{width}");
        assert!(bounds(cx, "opt-verdict-0-faster").bottom() <= bounds(cx, "opt-before-0").top(), "{width}");
    }
    narrow(cx, &["opt-verdict-0-faster", "opt-before-0"]);
}

#[gpui_kit::test]
fn a_unit_that_won_in_an_unresolved_change_is_faster_but_not_counted(cx: &mut TestAppContext) {
    let mut s = optimization("completed", "measure");
    s["optimization"]["outcome"] = json!("nothing_won");
    s["optimization"]["changes"] = json!([{"id":"p1","title":"Vectorise","checks":"passed",
        "decision":"unresolved","kept":false,"changed":[],
        "reason":"too noisy to judge: groups256 varied by 49%",
        "units":[{"name":"groups16","before":4.806,"after":0.99,"diffPct":79.4,"noisePct":2,
            "decision":"won","control":[4.806],"candidate":[0.99]},
            {"name":"groups256","noisePct":48.5,"decision":"high_variance","control":[1,2],
            "candidate":[1,2]}]}]);
    serve(vec![s]);
    let (_, cx) = open(cx);
    shown(cx, &["opt-verdict-0-uncounted", "opt-difference-0-faster", "opt-verdict-1-noisy"]);
    hidden(cx, &["opt-difference-0-noise", "opt-verdict-0-close", "opt-verdict-0-faster",
        "opt-verdict-1-close"]);
}

#[gpui_kit::test]
fn the_columns_of_a_unit_without_numbers_stay_under_the_others(cx: &mut TestAppContext) {
    let mut s = offered();
    s["optimization"]["changes"] = json!([{"id":"p1","title":"Vectorise","checks":"passed",
        "decision":"won","kept":true,"changed":[],"reason":"better beyond noise",
        "units":[{"name":"groups16","before":100,"after":80,"diffPct":20,"noisePct":0,
            "decision":"won","control":[100],"candidate":[80]},
            {"name":"flaky","noisePct":66.7,"decision":"high_variance","control":[1,2],
            "candidate":[1,2]}]}]);
    serve(vec![s]);
    let (_, cx) = open(cx);
    for width in [900., 780.] {
        cx.simulate_resize(size(px(width), px(4000.)));
        settle(cx);
        assert_eq!(
            bounds(cx, "opt-noise-0").left(),
            bounds(cx, "opt-noise-1").left(),
            "at {width}"
        );
        assert_eq!(
            bounds(cx, "opt-verdict-0-faster").left(),
            bounds(cx, "opt-verdict-1-noisy").left(),
            "at {width}"
        );
    }
    // Still nothing made up where there is no number.
    hidden(cx, &["opt-before-1", "opt-after-1"]);
}

#[gpui_kit::test]
fn the_footer_of_an_objected_win_points_at_the_findings_instead_of_repeating_them(
    cx: &mut TestAppContext,
) {
    let mut s = unclean();
    let long = "frugality: src/speed:1: The shared buffer is not cleared between calls.; ".repeat(12);
    s["optimization"]["question"]["reason"] = json!(long);
    serve(vec![s]);
    let (_, cx) = open(cx);
    shown(cx, &["opt-asked-objections", "opt-question", "opt-retry", "opt-skip"]);
    // Two lines at most, however long the service's reason is.
    assert!(bounds(cx, "opt-asked").size.height <= px(48.));
}

#[gpui_kit::test]
fn each_benchmark_has_its_row_under_the_same_heads(cx: &mut TestAppContext) {
    let mut run = offered();
    let mut two = change("p1", "won", "passed", 100, 80, 20.);
    let second = two["units"][0].clone();
    two["units"].as_array_mut().unwrap().push(second);
    run["optimization"]["changes"] = json!([two]);
    serve(vec![run]);
    let (_, cx) = open(cx);
    cx.simulate_resize(size(px(600.), px(4000.)));
    settle(cx);
    let (first, next) = (bounds(cx, "opt-result-0"), bounds(cx, "opt-result-1"));
    assert_eq!(bounds(cx, "opt-before-0").left(), bounds(cx, "opt-before-1").left());
    assert!(next.top() >= first.bottom(), "{first:?} {next:?}");
    // Both say the same: one decision, for the change.
    shown(cx, &["opt-verdict-0-faster"]);
    hidden(cx, &["opt-verdict-1-faster"]);
}
