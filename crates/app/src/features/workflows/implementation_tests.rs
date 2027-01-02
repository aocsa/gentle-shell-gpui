use super::{Error, Request, WorkflowsView, json};
use crate::platform::workflows::fake;
use gpui_kit::{Modifiers, Task, TestAppContext, VisualTestContext, px, size};
use serde_json::Value;
use std::{cell::RefCell, rc::Rc};

const COMMIT: &str = "0123456789abcdef0123456789abcdef01234567";

/// A scripted service: what it holds and what it was asked to change.
struct Service {
    old: bool,
    /// The catalog also holds an imported Implementation template.
    imported: bool,
    template: Value,
    runs: Vec<Value>,
    diff: Result<String, ()>,
    records: Vec<Value>,
    sent: Vec<(String, Value)>,
    #[cfg(unix)]
    /// Takes a check host.
    hosts: bool,
}

fn template() -> Value {
    json!({"entry":"draft","limits":{"maxAttemptsPerNode":2},"nodes":[{"id":"draft","next":{"success":"end"}}]})
}

fn implementation() -> Value {
    let results = json!([{"name":"setup-1","code":0,"stopped":null},
        {"name":"check-1","code":0,"stopped":null,"output":"all 12 tests passed"}]);
    json!({"id":"a","seq":7,"attempts":{},"artifacts":{},
    "run":{"goal":"Add values","status":"waiting_approval","node":"implement",
        "repository":{"root":"/work","head":COMMIT,"branch":"main","commonDir":"/work/.git"},
        "template":{"implementation":true,"repository":"read","entry":"implement",
            "limits":{"maxAttemptsPerNode":1},
            "nodes":[{"id":"implement","type":"implementation","next":{"success":"done"}},{"id":"done","type":"terminal"}]}},
    "implementation":{"status":"awaiting_approval","stage":"approval","phase":0,
        "phases":[{"id":"core","title":"Core values"},{"id":"more","title":"More"}],
        "branch":"gw/a","round":2,"roundLimit":5,
        "commands":[{"name":"setup-1","command":"make deps","setup":true},{"name":"check-1","command":"make test"}],
        "tasks":[{"id":"a","title":"Task a"},{"id":"b","title":"Task b"}],
        "units":[],"pending":[],"agents":[],"results":results,
        "reviews":{"race":[{"severity":"note","where":"src/a","problem":"a possible race","fix":"add a lock"}],"legibility":[]},
        "offer":{"phase":"core","commit":COMMIT,"checks":"abc","omits":[],"results":results},
        "approvals":[],"merges":[],"feedback":[]}})
}

fn working() -> Value {
    let mut s = implementation();
    s["run"]["status"] = json!("running");
    let i = &mut s["implementation"];
    i["status"] = json!("running");
    i["stage"] = json!("work");
    i["units"] = json!([{"task":"a","step":"implement"}]);
    i["pending"] = json!(["b"]);
    i["agents"] = json!([{"action":"1","type":"implement","task":"a"}]);
    i.as_object_mut().unwrap().remove("offer");
    s
}

fn asking(id: &str, kind: &str) -> Value {
    let mut s = implementation();
    let i = &mut s["implementation"];
    i["status"] = json!("asking");
    i["question"] = json!({"id":id,"kind":kind,"reason":"not clean after 5 review rounds"});
    i.as_object_mut().unwrap().remove("offer");
    s
}

fn serve(runs: Vec<Value>) -> Rc<RefCell<Service>> {
    let service = Rc::new(RefCell::new(Service {
        old: false,
        imported: false,
        template: template(),
        runs,
        diff: Ok("diff --git a/src/a b/src/a\n+good\n-bad\n".into()),
        records: vec![],
        sent: vec![],
        #[cfg(unix)]
        hosts: false,
    }));
    let shared = service.clone();
    fake::set(move |method, params| {
        let mut s = shared.borrow_mut();
        Ok(match method {
            "templates.catalog" => {
                let mut catalog = vec![json!({"slug":"test","version":1,"builtin":false})];
                if s.imported {
                    catalog.push(json!({"slug":"implementation","version":1,"builtin":false}));
                }
                json!(catalog)
            }
            "templates.get" if params["slug"] == "implementation" => {
                implementation()["run"]["template"].clone()
            }
            "templates.get" => s.template.clone(),
            "runs.list" => json!(s.runs.iter().map(|r| {
                let mut row = json!({"id":r["id"],"goal":r["run"]["goal"],
                    "status":r["run"]["status"],"node":r["run"]["node"]});
                if let Some(name) = r.get("workflow") {
                    row["template"] = name.clone();
                }
                row
            }).collect::<Vec<_>>()),
            "runs.get" => s.runs.iter().find(|r| r["id"] == params["id"]).cloned().ok_or(Error::Invalid)?,
            "runs.events" => json!([]),
            method if method.starts_with("implementation.") && s.old => {
                #[cfg(unix)]
                return Err(Error::Service("unknown method".into()));
                #[cfg(not(unix))]
                return Err(Error::Invalid);
            }
            "optimization.diff" => return Err(Error::Invalid),
            // The probe: a request without a key is refused for what it lacks.
            "implementation.create" if params["key"].is_null() => {
                #[cfg(unix)]
                return Err(Error::Service(if s.hosts {
                    "Expected a request key".into()
                } else {
                    "Unexpected field \"checkHost\" in implementation.create".into()
                }));
                #[cfg(not(unix))]
                return Err(Error::Invalid);
            }
            "implementation.diff" => {
                if params["id"].is_null() {
                    #[cfg(unix)]
                    return Err(Error::Service("Expected run ID".into()));
                    #[cfg(not(unix))]
                    return Ok(json!({}));
                }
                let text = s.diff.clone().map_err(|()| Error::Invalid)?;
                json!({"commit":params["commit"],"base":"b","text":text,"next":null,"truncated":false})
            }
            "implementation.records" => {
                let after = params["after"].as_u64().unwrap_or(0);
                let records = s.records.iter().filter(|r| r["n"].as_u64() > Some(after)).cloned().collect::<Vec<_>>();
                json!({"records":records,"next":null})
            }
            _ => {
                s.sent.push((method.into(), params.clone()));
                if method == "runs.create" && s.runs.is_empty() {
                    s.runs.push(json!({"id":"new","seq":1,"attempts":{},"artifacts":{},
                        "run":{"goal":"Draft","status":"completed","node":"end","template":template()}}));
                }
                s.runs.first().cloned().unwrap_or_else(implementation)
            }
        })
    });
    service
}

fn settle(cx: &mut VisualTestContext) {
    for _ in 0..6 {
        cx.run_until_parked();
        cx.update(|w, cx| {
            _ = w.draw(cx);
        });
    }
}

fn open(cx: &mut TestAppContext) -> (gpui_kit::Entity<WorkflowsView>, &mut VisualTestContext) {
    cx.update(gpui_kit::init);
    let (view, cx) = cx.add_window_view(|w, cx| {
        let mut v = WorkflowsView::new(if cfg!(windows) { r"C:\work" } else { "/work" }.into(), w, cx);
        v._poll = Task::ready(());
        v
    });
    cx.simulate_resize(size(px(900.), px(3200.)));
    poll(&view, cx);
    (view, cx)
}

fn poll(view: &gpui_kit::Entity<WorkflowsView>, cx: &mut VisualTestContext) {
    view.update(cx, |v, cx| v.refresh(cx));
    settle(cx);
}

fn click(cx: &mut VisualTestContext, id: &'static str) {
    let at = cx.debug_bounds(id).unwrap_or_else(|| panic!("missing {id}")).center();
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

fn sent(service: &Rc<RefCell<Service>>) -> Vec<(String, Value)> {
    let mut sent = std::mem::take(&mut service.borrow_mut().sent);
    for (_, params) in &mut sent {
        assert!(params.as_object_mut().unwrap().remove("key").is_some());
    }
    sent
}

fn type_into(view: &gpui_kit::Entity<WorkflowsView>, cx: &mut VisualTestContext, field: &str, text: &str) {
    cx.update(|w, cx| {
        view.update(cx, |v, cx| {
            let form = v.implementation.form.as_ref();
            let input = match field {
                "goal" => v.goal.clone(),
                "checks" => form.unwrap().checks.clone(),
                "setup" => form.unwrap().setup.clone(),
                _ => v.implementation.comment.clone().unwrap(),
            };
            input.update(cx, |s, cx| s.set_value(text.to_owned(), w, cx));
            cx.notify();
        })
    });
    settle(cx);
}

#[gpui_kit::test]
fn older_service_simply_does_not_offer_implementation(cx: &mut TestAppContext) {
    let service = serve(vec![]);
    service.borrow_mut().old = true;
    let (view, cx) = open(cx);
    shown(cx, &["start-disabled"]);
    hidden(cx, &["workflow-implementation", "impl-form", "workflow-connection"]);
    service.borrow_mut().old = false;
    poll(&view, cx);
    shown(cx, &["workflow-implementation", "workflow-edit"]);
    hidden(cx, &["impl-form"]);
    // Other templates start as before.
    type_into(&view, cx, "goal", "Draft");
    click(cx, "start-ready");
    assert_eq!(
        sent(&service),
        [(
            "runs.create".to_string(),
            json!({"template":"test","version":1,"goal":"Draft"})
        )]
    );
    view.read_with(cx, |v, cx| assert_eq!(v.goal.read(cx).value().as_ref(), ""));
    // The built-in graph has no template to edit. Creating scrolled to the run.
    view.update(cx, |v, cx| {
        v.body_scroll.set_offset(gpui_kit::point(px(0.), px(0.)));
        cx.notify();
    });
    settle(cx);
    click(cx, "workflow-implementation");
    shown(cx, &["impl-form"]);
    hidden(cx, &["workflow-edit"]);
}

#[gpui_kit::test]
fn starting_needs_a_goal_repository_and_check_and_sends_exactly_them(cx: &mut TestAppContext) {
    let mut plan = implementation();
    plan["id"] = json!("plan");
    plan["run"]["status"] = json!("completed");
    plan["run"]["template"]["planning"] = json!(true);
    plan["structured"] = json!({"proposal":{}});
    plan.as_object_mut().unwrap().remove("implementation");
    let mut draft = plan.clone();
    draft["id"] = json!("draft");
    draft["run"]["template"]["planning"] = json!(false);
    let service = serve(vec![draft, plan]);
    let (view, cx) = open(cx);
    click(cx, "workflow-implementation");
    shown(cx, &["impl-form", "impl-access", "start-disabled", "impl-need-check", "impl-plan-none", "impl-plan-0"]);
    hidden(cx, &["impl-plan-1"]);
    type_into(&view, cx, "goal", "Add values");
    shown(cx, &["start-disabled"]);
    type_into(&view, cx, "setup", "make deps");
    shown(cx, &["start-disabled"]);
    type_into(&view, cx, "checks", "make test\n\nmake lint");
    hidden(cx, &["impl-need-check"]);
    click(cx, "impl-plan-0");
    click(cx, "start-ready");
    let repo = if cfg!(windows) { r"C:\work" } else { "/work" };
    assert_eq!(
        sent(&service),
        [("implementation.create".to_string(), json!({"goal":"Add values","repository":repo,
            "checks":[{"command":"make test"},{"command":"make lint"}],
            "setup":[{"command":"make deps"}],"planning":"plan"}))]
    );
    view.read_with(cx, |v, cx| assert_eq!(v.goal.read(cx).value().as_ref(), ""));
}

#[gpui_kit::test]
fn an_imported_template_is_started_with_its_revision(cx: &mut TestAppContext) {
    let service = serve(vec![]);
    service.borrow_mut().template = implementation()["run"]["template"].clone();
    let (view, cx) = open(cx);
    shown(cx, &["impl-form", "impl-access"]);
    type_into(&view, cx, "goal", "Goal");
    type_into(&view, cx, "checks", "true");
    click(cx, "start-ready");
    let sent = sent(&service);
    assert_eq!(sent[0].0, "implementation.create");
    assert_eq!((&sent[0].1["template"], &sent[0].1["version"]), (&json!("test"), &json!(1)));
}

#[gpui_kit::test]
fn approve_only_after_the_offer_was_shown_bound_to_commit_and_checks(cx: &mut TestAppContext) {
    let service = serve(vec![implementation()]);
    let (view, cx) = open(cx);
    shown(cx, &["impl-offer", "impl-commit", "impl-omits-none", "impl-diff", "impl-review-offer"]);
    hidden(cx, &["impl-approve", "impl-send-back", "impl-omits", "impl-unmerged", "impl-cannot-approve"]);
    click(cx, "impl-review-offer");
    shown(cx, &["impl-approve"]);
    assert!(sent(&service).is_empty());
    // Another offer, or a lost connection, takes the consent back.
    service.borrow_mut().runs[0]["implementation"]["offer"]["checks"] = json!("def");
    poll(&view, cx);
    hidden(cx, &["impl-approve"]);
    click(cx, "impl-review-offer");
    view.update(cx, |v, cx| {
        v.missed_poll(Error::Invalid);
        cx.notify();
    });
    settle(cx);
    hidden(cx, &["impl-approve"]);
    poll(&view, cx);
    shown(cx, &["impl-approve"]);
    click(cx, "impl-approve");
    assert_eq!(
        sent(&service),
        [("implementation.approve".to_string(), json!({"id":"a","commit":COMMIT,"checks":"def"}))]
    );
    // A stored request is not sent against another offer.
    view.update(cx, |v, _| {
        let stale = Request::new("implementation.approve", json!({"id":"a","commit":COMMIT,"checks":"abc"}));
        assert!(v.begin(Some(stale)).is_none());
        let unshown = Request::new("implementation.approve", json!({"id":"a","commit":COMMIT,"checks":"def"}));
        assert!(v.pending.is_none() && v.begin(Some(unshown)).is_none());
    });
}

#[gpui_kit::test]
fn failing_or_missing_checks_and_an_unread_diff_show_no_approve_button(cx: &mut TestAppContext) {
    let mut failing = implementation();
    failing["implementation"]["offer"]["results"][1]["code"] = json!(1);
    let service = serve(vec![failing]);
    let (view, cx) = open(cx);
    shown(cx, &["impl-cannot-approve"]);
    click(cx, "impl-review-offer");
    hidden(cx, &["impl-approve"]);
    shown(cx, &["impl-send-back-disabled"]);
    let mut missing = implementation();
    missing["implementation"]["offer"]["results"].as_array_mut().unwrap().pop();
    missing["seq"] = json!(8);
    service.borrow_mut().runs[0] = missing;
    poll(&view, cx);
    shown(cx, &["impl-cannot-approve", "impl-check-missing"]);
    click(cx, "impl-review-offer");
    hidden(cx, &["impl-approve"]);
    // The diff of a new offer cannot be read: nothing to approve until it can.
    let mut next = implementation();
    next["seq"] = json!(9);
    next["implementation"]["offer"]["commit"] = json!("f".repeat(40));
    {
        let mut s = service.borrow_mut();
        s.runs[0] = next;
        s.diff = Err(());
    }
    poll(&view, cx);
    shown(cx, &["impl-diff-error", "impl-diff-retry"]);
    click(cx, "impl-review-offer");
    hidden(cx, &["impl-approve", "impl-diff"]);
    service.borrow_mut().diff = Ok("+new\n".into());
    click(cx, "impl-diff-retry");
    shown(cx, &["impl-diff"]);
    hidden(cx, &["impl-approve"]);
    click(cx, "impl-review-offer");
    shown(cx, &["impl-approve"]);
}

#[gpui_kit::test]
fn left_out_work_and_unmerged_files_are_shown_with_the_offer(cx: &mut TestAppContext) {
    let mut s = implementation();
    s["implementation"]["offer"]["omits"] = json!(["a".repeat(40)]);
    s["implementation"]["merges"] = json!([{"outOfScope":[{"task":"a","path":"extra","type":"directory"}],"ignored":[]}]);
    serve(vec![s]);
    let (_, cx) = open(cx);
    shown(cx, &["impl-omits", "impl-unmerged"]);
    hidden(cx, &["impl-omits-none"]);
}

#[gpui_kit::test]
fn a_source_file_in_a_folder_named_like_a_build_keeps_the_warning(cx: &mut TestAppContext) {
    let file = |path: &str| json!({"task":"a","path":path,"type":"file"});
    let mut s = implementation();
    s["implementation"]["merges"] = json!([
        {"outOfScope":[file("src/build/plan.rs"), file("tools/dist/x.py")],"ignored":[]}]);
    let service = serve(vec![s]);
    let (view, cx) = open(cx);
    shown(cx, &["impl-unmerged"]);
    hidden(cx, &["impl-litter"]);
    crate::shared::copy::drawn::take();
    cx.update(|window, _| window.refresh());
    settle(cx);
    let drawn = crate::shared::copy::drawn::take();
    let drawn: Vec<_> = drawn.into_iter().map(|text| text.shown.to_string()).collect();
    for path in ["src/build/plan.rs", "tools/dist/x.py"] {
        assert!(drawn.iter().any(|text| text.starts_with(path)), "{path}: {drawn:?}");
    }
    // A cache, and a build folder git ignores, are one quiet line.
    let mut left = implementation();
    left["seq"] = json!(8);
    left["implementation"]["merges"] = json!([
        {"outOfScope":[file("src/__pycache__/x.pyc"), file("node_modules/a/i.js")],
         "ignored":[file("target/debug/app"), file("dist/app.js")]}]);
    service.borrow_mut().runs[0] = left;
    poll(&view, cx);
    shown(cx, &["impl-litter"]);
    hidden(cx, &["impl-unmerged"]);
}

#[gpui_kit::test]
fn a_long_diff_is_paged(cx: &mut TestAppContext) {
    let service = serve(vec![implementation()]);
    service.borrow_mut().diff = Ok("+line\n".repeat(301));
    let (_, cx) = open(cx);
    shown(cx, &["impl-diff-next"]);
    cx.simulate_resize(size(px(900.), px(12000.)));
    settle(cx);
    let first = cx.debug_bounds("impl-diff").unwrap().size.height;
    click(cx, "impl-diff-next");
    assert!(cx.debug_bounds("impl-diff").unwrap().size.height < first / 10.);
}

#[gpui_kit::test]
fn send_back_needs_comments_and_the_shown_offer(cx: &mut TestAppContext) {
    let service = serve(vec![implementation()]);
    let (view, cx) = open(cx);
    type_into(&view, cx, "comment", "Keep the old flag");
    hidden(cx, &["impl-send-back"]);
    click(cx, "impl-review-offer");
    shown(cx, &["impl-send-back"]);
    click(cx, "impl-send-back");
    assert_eq!(
        sent(&service),
        [("implementation.send_back".to_string(),
            json!({"id":"a","commit":COMMIT,"checks":"abc","feedback":"Keep the old flag"}))]
    );
    view.read_with(cx, |v, cx| {
        assert_eq!(v.implementation.comment.as_ref().unwrap().read(cx).value().as_ref(), "");
    });
}

#[gpui_kit::test]
fn retry_answers_the_question_shown_with_an_optional_comment(cx: &mut TestAppContext) {
    let service = serve(vec![asking("q1", "rounds")]);
    let (view, cx) = open(cx);
    shown(cx, &["impl-question", "impl-comment", "impl-retry"]);
    hidden(cx, &["impl-offer", "impl-approve", "impl-review-offer"]);
    click(cx, "impl-retry");
    assert_eq!(sent(&service), [("implementation.retry".to_string(), json!({"id":"a","question":"q1"}))]);
    type_into(&view, cx, "comment", "Try harder");
    click(cx, "impl-retry");
    assert_eq!(
        sent(&service),
        [("implementation.retry".to_string(), json!({"id":"a","question":"q1","feedback":"Try harder"}))]
    );
    // A comment written for one question is not sent with the next, and a
    // request for the old question is not sent at all.
    type_into(&view, cx, "comment", "Only for q1");
    let mut next = asking("q2", "service");
    next["seq"] = json!(9);
    service.borrow_mut().runs[0] = next;
    poll(&view, cx);
    hidden(cx, &["impl-comment"]);
    click(cx, "impl-retry");
    assert_eq!(sent(&service), [("implementation.retry".to_string(), json!({"id":"a","question":"q2"}))]);
    view.update(cx, |v, _| {
        let stale = Request::new("implementation.retry", json!({"id":"a","question":"q1"}));
        assert!(v.begin(Some(stale)).is_none());
    });
}

#[gpui_kit::test]
fn a_question_of_an_agent_that_gave_up_reads_in_plain_words(cx: &mut TestAppContext) {
    let mut run = asking("q1", "attempts");
    let i = &mut run["implementation"];
    i["tasks"] = json!([{"id":"api","title":"Add the endpoint"}]);
    i["question"]["reason"] = json!("write_tests:api did not finish 3 times: No tests ran");
    let service = serve(vec![run.clone()]);
    let (view, cx) = open(cx);
    let said = |cx: &mut VisualTestContext| {
        crate::shared::copy::drawn::take();
        cx.update(|window, _| window.refresh());
        settle(cx);
        let texts = crate::shared::copy::drawn::take().into_iter();
        texts.map(|text| text.shown.to_string()).collect::<Vec<_>>()
    };
    let drawn = said(cx);
    let plain = "The agent for Add the endpoint gave no usable answer in 3 tries: No tests ran";
    assert!(drawn.iter().any(|text| text == plain), "{drawn:?}");
    assert!(!drawn.iter().any(|text| text.contains("did not finish")), "{drawn:?}");
    // Worded otherwise, the reason stays as sent.
    run["seq"] = json!(9);
    run["implementation"]["question"]["reason"] = json!("api did not finish: No tests ran");
    service.borrow_mut().runs[0] = run;
    poll(&view, cx);
    let drawn = said(cx);
    assert!(drawn.iter().any(|text| text == "api did not finish: No tests ran"), "{drawn:?}");
}

#[gpui_kit::test]
fn progress_shows_turns_tasks_output_findings_and_controls(cx: &mut TestAppContext) {
    let service = serve(vec![working()]);
    service.borrow_mut().records = vec![json!({"n":2,"kind":"turn","data":{}}), json!({"n":5,"kind":"turn","data":{}})];
    let (view, cx) = open(cx);
    shown(cx, &["impl-phase", "impl-stage", "impl-turns", "impl-task-0", "impl-task-1", "impl-limits",
        "impl-check-0", "impl-findings", "runs.pause", "runs.cancel"]);
    hidden(cx, &["impl-output-1", "impl-offer", "impl-question", "impl-approve", "impl-retry", "runs.step"]);
    // Later polls count only new turns.
    service.borrow_mut().records.push(json!({"n":9,"kind":"turn","data":{}}));
    poll(&view, cx);
    view.read_with(cx, |v, _| {
        let turns = v.page.as_ref().unwrap().service.turns.as_ref().unwrap();
        assert_eq!((turns.count, turns.after), (3, 9));
    });
    click(cx, "impl-show-output-1");
    shown(cx, &["impl-output-1"]);
    click(cx, "impl-show-output-1");
    hidden(cx, &["impl-output-1"]);
    click(cx, "runs.cancel");
    assert!(sent(&service).is_empty(), "cancel needs confirmation");
    click(cx, "runs.cancel");
    assert_eq!(sent(&service)[0].0, "runs.cancel");
    click(cx, "runs.pause");
    assert_eq!(sent(&service)[0].0, "runs.pause");
}

#[gpui_kit::test]
fn a_finished_run_says_where_the_work_is_and_unknown_states_stay_quiet(cx: &mut TestAppContext) {
    let mut done = implementation();
    done["run"]["status"] = json!("completed");
    done["implementation"]["status"] = json!("completed");
    done["implementation"]["approvals"] = json!([{"phase":"core","commit":COMMIT}]);
    done["implementation"].as_object_mut().unwrap().remove("offer");
    let service = serve(vec![done]);
    let (view, cx) = open(cx);
    shown(cx, &["impl-branch", "impl-copy"]);
    hidden(cx, &["impl-offer", "runs.pause", "runs.cancel"]);
    click(cx, "impl-copy");
    assert_eq!(
        cx.read_from_clipboard().and_then(|c| c.text()),
        Some("git log -p gw/a".into())
    );
    service.borrow_mut().runs[0] = json!({"id":"a","seq":9,"attempts":{},"artifacts":{},
        "run":done_run(),"implementation":{"status":"later","stage":"warp","tasks":"many","results":7,
            "offer":{"commit":3},"question":[],"merges":{},"extra":true}});
    poll(&view, cx);
    shown(cx, &["impl-stage"]);
    hidden(cx, &["impl-offer", "impl-approve", "impl-review-offer", "impl-retry", "impl-branch", "runs.cancel"]);
}

fn done_run() -> Value {
    let mut run = implementation()["run"].clone();
    run["status"] = json!("later");
    run
}

#[gpui_kit::test]
fn narrow_windows_wrap(cx: &mut TestAppContext) {
    let mut s = implementation();
    s["run"]["goal"] = json!("goal ".repeat(40));
    s["implementation"]["offer"]["omits"] = json!(["a".repeat(40)]);
    s["implementation"]["merges"] = json!([{"ignored":[{"task":"a","path":"long/".repeat(40)}]}]);
    s["implementation"]["commands"][1]["command"] = json!("make test ".repeat(30));
    let service = serve(vec![s]);
    service.borrow_mut().diff = Ok(format!("+{}\n", "x".repeat(600)));
    let (_, cx) = open(cx);
    cx.simulate_resize(size(px(420.), px(5000.)));
    settle(cx);
    click(cx, "impl-review-offer");
    for id in ["impl-phase", "impl-turns", "impl-limits", "impl-commit", "impl-omits", "impl-unmerged",
        "impl-check-1", "impl-diff", "impl-approve", "impl-send-back-disabled", "impl-comment"]
    {
        let bounds = cx.debug_bounds(id).unwrap_or_else(|| panic!("missing {id}"));
        assert!(bounds.left() >= px(0.) && bounds.right() <= px(420.), "{id}: {bounds:?}");
    }
}

#[gpui_kit::test]
fn a_long_question_leaves_room_for_the_run(cx: &mut TestAppContext) {
    let mut s = asking("q1", "attempts");
    s["implementation"]["question"]["reason"] = json!("agent did not finish ".repeat(200));
    serve(vec![s]);
    let (_, cx) = open(cx);
    cx.simulate_resize(size(px(420.), px(700.)));
    settle(cx);
    let body = cx.debug_bounds("workflows-body").unwrap();
    let footer = cx.debug_bounds("workflow-actions").unwrap();
    assert!(body.size.height > px(200.), "{body:?} {footer:?}");
    shown(cx, &["impl-retry"]);
    assert!(cx.debug_bounds("impl-retry").unwrap().bottom() <= px(700.));
}

fn plain(id: &str, status: &str) -> Value {
    json!({"id":id,"seq":1,"attempts":{},"artifacts":{},
        "run":{"goal":"Same goal","status":status,"node":"draft","template":template()}})
}

fn selected(view: &gpui_kit::Entity<WorkflowsView>, cx: &mut VisualTestContext) -> String {
    view.read_with(cx, |v, _| v.selected.clone().unwrap())
}

fn bounds(cx: &mut VisualTestContext, id: &'static str) -> gpui_kit::Bounds<gpui_kit::Pixels> {
    cx.debug_bounds(id).unwrap_or_else(|| panic!("missing {id}"))
}

#[gpui_kit::test]
fn a_waiting_run_is_listed_first_and_selected_on_opening(cx: &mut TestAppContext) {
    serve(vec![
        plain("c", "completed"),
        plain("r", "running"),
        plain("w", "waiting_approval"),
        plain("p", "paused"),
        plain("v", "waiting_approval"),
    ]);
    let (view, cx) = open(cx);
    assert_eq!(selected(&view, cx), "w");
    let tops = ["run-w", "run-v", "run-p", "run-r", "run-c"].map(|id| bounds(cx, id).top());
    assert!(tops.windows(2).all(|pair| pair[0] < pair[1]), "{tops:?}");
}

#[gpui_kit::test]
fn without_a_waiting_run_the_newest_is_selected(cx: &mut TestAppContext) {
    serve(vec![plain("c", "completed"), plain("r", "running")]);
    let (view, cx) = open(cx);
    assert_eq!(selected(&view, cx), "c");
    assert!(bounds(cx, "run-r").top() < bounds(cx, "run-c").top());
}

#[gpui_kit::test]
fn the_run_list_shows_a_cut_row_a_count_and_the_selected_run(cx: &mut TestAppContext) {
    const IDS: [&str; 12] = [
        "r00", "r01", "r02", "r03", "r04", "r05", "r06", "r07", "r08", "r09", "r10", "r11",
    ];
    serve(IDS.iter().map(|id| plain(id, "completed")).collect());
    let (view, cx) = open(cx);
    shown(cx, &["workflow-runs-heading"]);
    view.read_with(cx, |_, cx| {
        assert_eq!(super::super::runs_heading(12, cx), "Runs · 12");
    });
    let list = bounds(cx, "workflow-runs");
    let rows = list.size.height / bounds(cx, "run-r00").size.height;
    assert!((6.3..6.7).contains(&rows), "{rows}");
    let visible = |cx: &mut VisualTestContext, id| {
        let (list, row) = (bounds(cx, "workflow-runs"), bounds(cx, id));
        row.top() >= list.top() && row.bottom() <= list.bottom() + px(0.5)
    };
    assert!(!visible(cx, "run-r11"));
    view.update(cx, |v, _| {
        v.selected = Some("r11".into());
        v.generation += 1;
    });
    poll(&view, cx);
    assert!(visible(cx, "run-r11"));
    // Looking further up is not undone by the next poll.
    let at = bounds(cx, "workflow-runs").center();
    cx.simulate_event(gpui_kit::ScrollEvent {
        position: at,
        delta: gpui_kit::ScrollDelta::Pixels(gpui_kit::point(px(0.), px(2000.))),
        ..Default::default()
    });
    settle(cx);
    assert!(visible(cx, "run-r00"));
    poll(&view, cx);
    assert!(visible(cx, "run-r00"));
}

#[gpui_kit::test]
fn rows_name_the_workflow_when_the_service_sends_it(cx: &mut TestAppContext) {
    let mut named = plain("w", "waiting_approval");
    named["workflow"] = json!("A rather long workflow name ".repeat(4));
    named["run"]["goal"] = json!("first line\nsecond line\nthird line");
    serve(vec![named, plain("x", "completed")]);
    let (_, cx) = open(cx);
    shown(cx, &["run-template-w"]);
    hidden(cx, &["run-template-x"]);
    cx.simulate_resize(size(px(420.), px(3200.)));
    settle(cx);
    let (row, name) = (bounds(cx, "run-w"), bounds(cx, "run-template-w"));
    assert!(name.left() >= row.left() && name.right() <= row.right(), "{name:?} {row:?}");
    assert_eq!(row.size.height, bounds(cx, "run-x").size.height);
}

#[gpui_kit::test]
fn an_imported_implementation_template_replaces_the_built_in_entry(cx: &mut TestAppContext) {
    let service = serve(vec![]);
    let (view, cx) = open(cx);
    click(cx, "workflow-implementation");
    shown(cx, &["impl-form"]);
    service.borrow_mut().imported = true;
    poll(&view, cx);
    hidden(cx, &["workflow-implementation", "impl-form"]);
    shown(cx, &["template-implementation", "workflow-edit"]);
    click(cx, "template-implementation");
    shown(cx, &["impl-form", "workflow-edit"]);
    type_into(&view, cx, "goal", "Goal");
    type_into(&view, cx, "checks", "true");
    click(cx, "start-ready");
    let sent = sent(&service);
    assert_eq!(
        (&sent[0].1["template"], &sent[0].1["version"]),
        (&json!("implementation"), &json!(1))
    );
}

fn finished(status: &str) -> Value {
    let mut s = implementation();
    s["run"]["status"] = json!(status);
    s["implementation"]["status"] = json!(status);
    s["implementation"]["approvals"] = json!([{"phase":"core","commit":COMMIT}]);
    s["implementation"].as_object_mut().unwrap().remove("offer");
    s
}

#[gpui_kit::test]
fn a_finished_run_shows_its_result_first(cx: &mut TestAppContext) {
    let service = serve(vec![finished("completed")]);
    let (view, cx) = open(cx);
    for (status, seq) in [("completed", 7), ("cancelled", 8)] {
        let mut s = finished(status);
        s["seq"] = json!(seq);
        service.borrow_mut().runs[0] = s;
        poll(&view, cx);
        let result = bounds(cx, "impl-result");
        for below in ["impl-phase", "impl-task-0", "impl-findings"] {
            assert!(result.bottom() <= bounds(cx, below).top(), "{status} {below}");
        }
        for inside in ["impl-branch", "impl-result-commit", "impl-copy"] {
            assert!(result.contains(&bounds(cx, inside).center()), "{inside}");
        }
    }
    let mut running = finished("running");
    running["seq"] = json!(9);
    service.borrow_mut().runs[0] = running;
    poll(&view, cx);
    assert!(bounds(cx, "impl-result").top() > bounds(cx, "impl-phase").top());
}

#[gpui_kit::test]
fn completing_brings_the_result_into_view(cx: &mut TestAppContext) {
    let service = serve(vec![implementation()]);
    let (view, cx) = open(cx);
    cx.simulate_resize(size(px(1200.), px(850.)));
    settle(cx);
    click(cx, "impl-review-offer");
    let mut done = finished("completed");
    done["seq"] = json!(8);
    done["run"]["node"] = json!("done");
    service.borrow_mut().runs[0] = done;
    poll(&view, cx);
    let (body, result) = (bounds(cx, "workflows-body"), bounds(cx, "impl-result"));
    assert!(
        result.top() >= body.top() && result.bottom() <= body.bottom(),
        "{result:?} {body:?}"
    );
}

#[gpui_kit::test]
fn reviewers_without_findings_share_one_line(cx: &mut TestAppContext) {
    let mut one = implementation();
    one["implementation"]["reviews"].as_object_mut().unwrap().remove("legibility");
    one["implementation"]["reviews"]["frugality"] = json!([]);
    let mut three = one.clone();
    three["seq"] = json!(8);
    three["implementation"]["reviews"]["legibility"] = json!([]);
    three["implementation"]["reviews"]["duplication"] = json!([]);
    let service = serve(vec![one]);
    let (view, cx) = open(cx);
    shown(cx, &["impl-no-findings"]);
    let height = bounds(cx, "workflow-detail").size.height;
    service.borrow_mut().runs[0] = three;
    poll(&view, cx);
    assert_eq!(bounds(cx, "workflow-detail").size.height, height);
}

#[gpui_kit::test]
fn creating_an_implementation_run_says_it_is_being_prepared(cx: &mut TestAppContext) {
    serve(vec![plain("c", "completed")]);
    let (view, cx) = open(cx);
    hidden(cx, &["workflow-preparing"]);
    for (method, prepares) in [("runs.create", false), ("implementation.create", true)] {
        let request = view.update(cx, |v, cx| {
            cx.notify();
            v.begin(Some(Request::new(method, json!({"goal":"Goal"})))).unwrap()
        });
        settle(cx);
        assert_eq!(cx.debug_bounds("workflow-preparing").is_some(), prepares, "{method}");
        cx.update(|w, cx| {
            view.update(cx, |v, cx| {
                v.finish(request, Err(Error::Invalid), w, cx);
                v.failure = None;
                cx.notify();
            })
        });
        settle(cx);
        hidden(cx, &["workflow-preparing"]);
    }
}

#[cfg(unix)]
fn set_host(view: &gpui_kit::Entity<WorkflowsView>, cx: &mut VisualTestContext, host: &str) {
    cx.update(|w, cx| {
        view.update(cx, |v, cx| {
            let input = v.implementation.form.as_ref().unwrap().place.host.clone();
            input.update(cx, |s, cx| s.set_value(host.to_owned(), w, cx));
            cx.notify();
        })
    });
    settle(cx);
}

#[cfg(unix)]
#[gpui_kit::test]
fn checks_can_run_on_an_ssh_host_where_the_service_takes_it(cx: &mut TestAppContext) {
    let service = serve(vec![]);
    service.borrow_mut().template = implementation()["run"]["template"].clone();
    let (view, cx) = open(cx);
    shown(cx, &["impl-form"]);
    hidden(cx, &["impl-where-here", "impl-where-ssh"]);
    service.borrow_mut().hosts = true;
    poll(&view, cx);
    shown(cx, &["impl-where-here", "impl-where-ssh"]);
    hidden(cx, &["impl-where-host"]);
    type_into(&view, cx, "goal", "Goal");
    type_into(&view, cx, "checks", "true");
    shown(cx, &["start-ready"]);
    click(cx, "impl-where-ssh");
    shown(cx, &["impl-where-host", "impl-where-note", "start-disabled"]);
    hidden(cx, &["impl-where-invalid"]);
    set_host(&view, cx, "me@box");
    shown(cx, &["impl-where-invalid", "start-disabled"]);
    set_host(&view, cx, " gpu-box ");
    hidden(cx, &["impl-where-invalid"]);
    cx.simulate_resize(size(px(420.), px(3200.)));
    settle(cx);
    for id in ["impl-where-here", "impl-where-ssh", "impl-where-host", "impl-where-note"] {
        let at = bounds(cx, id);
        assert!(at.left() >= px(0.) && at.right() <= px(420.), "{id}: {at:?}");
    }
    click(cx, "start-ready");
    assert_eq!(sent(&service)[0].1["checkHost"], "gpu-box");
}

#[cfg(unix)]
#[gpui_kit::test]
fn this_computer_and_older_services_are_sent_no_check_host(cx: &mut TestAppContext) {
    let service = serve(vec![]);
    service.borrow_mut().template = implementation()["run"]["template"].clone();
    service.borrow_mut().hosts = true;
    let (view, cx) = open(cx);
    type_into(&view, cx, "goal", "Goal");
    type_into(&view, cx, "checks", "true");
    click(cx, "impl-where-ssh");
    set_host(&view, cx, "gpu-box");
    click(cx, "impl-where-here");
    hidden(cx, &["impl-where-host"]);
    click(cx, "impl-where-ssh");
    service.borrow_mut().hosts = false;
    poll(&view, cx);
    hidden(cx, &["impl-where-ssh", "impl-where-host"]);
    click(cx, "start-ready");
    let sent = sent(&service);
    assert_eq!(sent[0].0, "implementation.create");
    assert_eq!(sent[0].1.get("checkHost"), None);
}

#[gpui_kit::test]
fn a_run_says_which_host_its_checks_run_on(cx: &mut TestAppContext) {
    let mut remote = implementation();
    remote["implementation"]["checkHost"] = json!("gpu-box");
    let service = serve(vec![remote]);
    let (view, cx) = open(cx);
    shown(cx, &["impl-check-host"]);
    let mut here = implementation();
    here["seq"] = json!(99);
    service.borrow_mut().runs[0] = here;
    poll(&view, cx);
    hidden(cx, &["impl-check-host"]);
}

#[gpui_kit::test]
fn a_branch_that_has_not_moved_is_not_said_to_hold_the_approval(cx: &mut TestAppContext) {
    let (base, next) = ("b".repeat(40), "f".repeat(40));
    let mut moving = working();
    moving["implementation"]["stage"] = json!("advance");
    moving["implementation"]["approved"] = json!(base);
    moving["implementation"]["approvals"] = json!([{"phase":"core","commit":COMMIT}]);
    let service = serve(vec![moving.clone()]);
    let (view, cx) = open(cx);
    hidden(cx, &["impl-result", "impl-branch", "impl-copy"]);
    // Cancelled while the branch was moving, and it never did.
    let mut cancelled = moving.clone();
    cancelled["seq"] = json!(8);
    cancelled["run"]["status"] = json!("cancelled");
    cancelled["implementation"]["status"] = json!("cancelled");
    service.borrow_mut().runs[0] = cancelled;
    poll(&view, cx);
    hidden(cx, &["impl-result", "impl-branch", "impl-delivered"]);
    // An earlier phase is on the branch already, while the next one moves it.
    let mut second = moving.clone();
    second["seq"] = json!(9);
    second["implementation"]["approved"] = json!(COMMIT);
    second["implementation"]["approvals"] =
        json!([{"phase":"core","commit":COMMIT},{"phase":"more","commit":next}]);
    service.borrow_mut().runs[0] = second;
    poll(&view, cx);
    shown(cx, &["impl-branch", "impl-result-commit"]);
    // Once it has moved, the branch holds it.
    let mut done = moving;
    done["seq"] = json!(10);
    done["implementation"]["stage"] = json!("work");
    done["implementation"]["approved"] = json!(COMMIT);
    service.borrow_mut().runs[0] = done;
    poll(&view, cx);
    shown(cx, &["impl-branch"]);
}

#[gpui_kit::test]
fn a_check_that_cannot_test_anything_is_warned_about_and_still_starts(cx: &mut TestAppContext) {
    let service = serve(vec![]);
    let (view, cx) = open(cx);
    click(cx, "workflow-implementation");
    type_into(&view, cx, "goal", "Add values");
    type_into(&view, cx, "checks", "make test");
    hidden(cx, &["impl-checks-passes"]);
    type_into(&view, cx, "checks", "make test\necho ok");
    shown(cx, &["impl-checks-passes", "start-ready"]);
    type_into(&view, cx, "setup", "ls");
    type_into(&view, cx, "checks", "make test");
    // Setup prepares and is no check.
    hidden(cx, &["impl-checks-passes", "impl-setup-passes"]);
    type_into(&view, cx, "checks", "true");
    shown(cx, &["impl-checks-passes"]);
    click(cx, "start-ready");
    assert_eq!(sent(&service)[0].1["checks"], json!([{"command":"true"}]));
}
