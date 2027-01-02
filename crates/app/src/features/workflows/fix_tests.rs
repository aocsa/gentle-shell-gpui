use super::{Error, Request, WorkflowsView, json};
use crate::platform::workflows::fake;
#[cfg(unix)]
use gpui_kit::Modifiers;
use gpui_kit::{Bounds, Entity, Pixels, Task, TestAppContext, VisualTestContext, px, size};
use serde_json::Value;
use std::{cell::RefCell, rc::Rc};

struct Service {
    /// Knows `implementation.*` at all.
    implementation: bool,
    /// Knows fix rounds, review branches and base commits.
    fixes: bool,
    /// The catalog also holds an imported Implementation template.
    imported: bool,
    /// Refuses to start a fix run.
    busy: bool,
    runs: Vec<Value>,
    sent: Vec<(String, Value)>,
    /// Takes a check host.
    hosts: bool,
}

fn local_template() -> Value {
    json!({"review":true,"repository":"read","entry":"choose","params":[],
        "roles":{"reviewer_tests":{"label":"Reviewer: Tests"}},"limits":{"maxAttemptsPerNode":3},
        "nodes":[{"id":"choose","type":"review-gate","next":{"launch":"review"}},
            {"id":"review","type":"review-gate","next":{"choose":"choose","finish":"finish"}},
            {"id":"finish","type":"terminal"}]})
}

fn build_template() -> Value {
    json!({"implementation":true,"repository":"read","entry":"implement","limits":{"maxAttemptsPerNode":1},
        "nodes":[{"id":"implement","type":"implementation","next":{"success":"done"}},{"id":"done","type":"terminal"}]})
}

fn review() -> Value {
    json!({"id":"r","seq":3,"attempts":{},"artifacts":{},
        "run":{"goal":"Review add","status":"waiting_approval","node":"review","template":local_template(),
            "repository":{"root":"/work","head":"b".repeat(40),"branch":"feature"}},
        "review":{"batch":1,"skipped":[],"problems":[]},
        "localReview":{"branch":"feature","baseRef":"refs/heads/main","base":"a".repeat(40),
            "head":"b".repeat(40),"commits":1,"files":2,"additions":2,"deletions":1,
            "withheld":[{"path":"model.dat","reason":"LFS pointer"}]}})
}

fn fix_run(status: &str) -> Value {
    json!({"id":"f","seq":4,"attempts":{},"artifacts":{},
        "run":{"goal":"Fix review comments: Review add","status":status,"node":"implement",
            "template":build_template(),
            "repository":{"root":"/work","head":"b".repeat(40),"branch":"feature"}},
        "implementation":{"status":status,"stage":"work","branch":"gw/f",
            "approved":if status == "completed" { "c".repeat(40) } else { "b".repeat(40) },
            "review":{"run":"r","comments":[1],"leftOut":[{"id":2,"reason":"withheld from agents: LFS pointer"}]}}})
}

#[cfg(unix)]
fn round(status: &str, comments: Value) -> Value {
    json!({"run":"f","branch":"gw/f","base":"b".repeat(40),"status":status,"comments":comments,
        "commit":(status == "completed").then(|| "c".repeat(40)),
        "leftOut":[{"id":2,"title":"Pointer","reason":"withheld from agents: LFS pointer"}]})
}

fn rows() -> Value {
    let row = |id: u64, state: &str, severity: &str, file: &str| {
        json!({"id":id,"revision":2,"state":state,"severity":severity,"title":format!("t{id}"),"body":"Body",
            "user":false,"roles":["reviewer_tests"],"history":[],
            "placement":{"kind":if file.is_empty() { "general" } else { "file" },"file":file}})
    };
    json!([
        row(1, "draft", "blocking", "src/app.py"),
        row(2, "draft", "minor", "model.dat"),
        row(3, "draft", "nit", ""),
        row(4, "withdrawn", "nit", "src/app.py"),
    ])
}

fn serve(runs: Vec<Value>) -> Rc<RefCell<Service>> {
    let service = Rc::new(RefCell::new(Service {
        implementation: true,
        fixes: true,
        imported: false,
        busy: false,
        runs,
        sent: vec![],
        hosts: false,
    }));
    let shared = service.clone();
    fake::set(move |method, params| {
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
        if method.starts_with("implementation.") && !s.implementation {
            return refused("unknown method");
        }
        Ok(match method {
            "templates.catalog" => {
                let mut catalog = vec![json!({"slug":"local-review","version":1,"builtin":false})];
                if s.imported {
                    catalog.push(json!({"slug":"implementation","version":1,"builtin":false}));
                }
                json!(catalog)
            }
            "templates.get" if params["slug"] == "implementation" => build_template(),
            "templates.get" => local_template(),
            "runs.list" => json!(s.runs.iter().map(|r| json!({"id":r["id"],"goal":r["run"]["goal"],
                "status":r["run"]["status"]})).collect::<Vec<_>>()),
            "runs.get" => s.runs.iter().find(|r| r["id"] == params["id"]).cloned().ok_or(Error::Invalid)?,
            "runs.events" => json!([]),
            "implementation.diff" if params["id"].is_null() => return refused("Expected run ID"),
            "optimization.diff" => return Err(Error::Invalid),
            "implementation.records" => json!({"records":[],"next":null}),
            // The probe: a request without a key is refused for what it lacks.
            "implementation.create" if params["key"].is_null() && !params["checkHost"].is_null() => {
                return refused(if s.hosts {
                    "Expected a request key"
                } else {
                    "Unexpected field \"checkHost\" in implementation.create"
                });
            }
            "implementation.create" if params["key"].is_null() => {
                return refused(if s.fixes {
                    "Expected a request key"
                } else {
                    "Unexpected field \"review\" in implementation.create"
                });
            }
            "implementation.create" if s.busy => return refused("The review is busy or held"),
            "review.coverage" => json!({"items":[],"unaccounted":[]}),
            "comments.list" => {
                let rows = rows();
                let rows = rows.as_array().unwrap().iter();
                json!(rows.filter(|r| params["all"] == true || r["state"] == "draft").collect::<Vec<_>>())
            }
            "runs.context" => json!({"text":"[]","next":null}),
            _ => {
                s.sent.push((method.into(), params.clone()));
                let created = match method {
                    "implementation.create" => fix_run("running"),
                    "runs.create" => {
                        let mut second = review();
                        second["id"] = json!("s");
                        second
                    }
                    _ => return Ok(s.runs[0].clone()),
                };
                if !s.runs.iter().any(|r| r["id"] == created["id"]) {
                    s.runs.push(created.clone());
                }
                created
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

fn poll(view: &Entity<WorkflowsView>, cx: &mut VisualTestContext) {
    view.update(cx, |v, cx| v.refresh(cx));
    settle(cx);
}

fn open(cx: &mut TestAppContext) -> (Entity<WorkflowsView>, &mut VisualTestContext) {
    cx.update(gpui_kit::init);
    let (view, cx) = cx.add_window_view(|w, cx| {
        let mut v = WorkflowsView::new("/work".into(), w, cx);
        v._poll = Task::ready(());
        v
    });
    cx.simulate_resize(size(px(900.), px(3600.)));
    poll(&view, cx);
    (view, cx)
}

fn bounds(cx: &mut VisualTestContext, id: &'static str) -> Bounds<Pixels> {
    cx.debug_bounds(id).unwrap_or_else(|| panic!("missing {id}"))
}

#[cfg(unix)]
/// Scrolls to the top first: opening or creating a run may have scrolled away.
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
fn selected(view: &Entity<WorkflowsView>, cx: &mut VisualTestContext) -> String {
    view.read_with(cx, |v, _| v.selected.clone().unwrap())
}

#[cfg(unix)]
fn set_commands(view: &Entity<WorkflowsView>, cx: &mut VisualTestContext, checks: &str, setup: &str) {
    cx.update(|w, cx| {
        view.update(cx, |v, cx| {
            let form = v.pr.fix.as_ref().unwrap();
            let (c, s) = (form.checks.clone(), form.setup.clone());
            c.update(cx, |f, cx| f.set_value(checks.to_owned(), w, cx));
            s.update(cx, |f, cx| f.set_value(setup.to_owned(), w, cx));
            cx.notify();
        })
    });
    settle(cx);
}

#[cfg(unix)]
#[gpui_kit::test]
fn fix_with_agents_sends_the_chosen_comments_and_opens_the_run(cx: &mut TestAppContext) {
    let service = serve(vec![review()]);
    let (view, cx) = open(cx);
    hidden(cx, &["fix-form"]);
    click(&view, cx, "fix-open");
    shown(cx, &["fix-form", "fix-access", "fix-comment-1", "fix-comment-3", "fix-blocked-2",
        "fix-selected-1", "fix-selected-3", "fix-start-disabled"]);
    hidden(cx, &["fix-comment-2", "fix-comment-4", "fix-template", "fix-selected-2"]);
    set_commands(&view, cx, "make test", "make deps");
    shown(cx, &["fix-start"]);
    // Nothing chosen, nothing to start.
    click(&view, cx, "fix-comment-1");
    click(&view, cx, "fix-comment-3");
    shown(cx, &["fix-start-disabled"]);
    hidden(cx, &["fix-selected-1", "fix-selected-3"]);
    click(&view, cx, "fix-comment-1");
    click(&view, cx, "fix-start");
    assert_eq!(
        sent(&service),
        [("implementation.create".to_string(), json!({"review":"r","comments":[1],
            "checks":[{"command":"make test"}],"setup":[{"command":"make deps"}]}))]
    );
    assert_eq!(selected(&view, cx), "f");
    shown(cx, &["fix-of"]);
}

#[cfg(unix)]
#[gpui_kit::test]
fn an_imported_implementation_template_is_used_for_fixes(cx: &mut TestAppContext) {
    let service = serve(vec![review()]);
    service.borrow_mut().imported = true;
    let (view, cx) = open(cx);
    click(&view, cx, "fix-open");
    shown(cx, &["fix-template"]);
    set_commands(&view, cx, "true", "");
    click(&view, cx, "fix-start");
    let sent = sent(&service);
    assert_eq!(
        (&sent[0].1["template"], &sent[0].1["version"], &sent[0].1["comments"]),
        (&json!("implementation"), &json!(1), &json!([1, 3]))
    );
}

#[cfg(unix)]
#[gpui_kit::test]
fn a_refused_fix_keeps_the_form_and_says_why_beside_it(cx: &mut TestAppContext) {
    let service = serve(vec![review()]);
    service.borrow_mut().busy = true;
    let (view, cx) = open(cx);
    click(&view, cx, "fix-open");
    set_commands(&view, cx, "true", "");
    click(&view, cx, "fix-start");
    shown(cx, &["fix-form", "fix-error", "fix-start-disabled"]);
    assert_eq!(selected(&view, cx), "r");
    view.read_with(cx, |v, cx| {
        let form = v.pr.fix.as_ref().unwrap();
        assert_eq!(form.checks.read(cx).value().as_ref(), "true");
    });
}

#[gpui_kit::test]
fn older_services_offer_neither_fixes_nor_a_branch(cx: &mut TestAppContext) {
    let service = serve(vec![review()]);
    service.borrow_mut().fixes = false;
    let (view, cx) = open(cx);
    shown(cx, &["local-result"]);
    hidden(cx, &["fix-open", "fix-form", "local-fixes"]);
    service.borrow_mut().implementation = false;
    poll(&view, cx);
    hidden(cx, &["fix-open"]);
    // The start form of the same services.
    service.borrow_mut().runs.clear();
    view.update(cx, |v, _| {
        v.selected = None;
        v.page = None;
    });
    for implementation in [false, true] {
        service.borrow_mut().implementation = implementation;
        poll(&view, cx);
        shown(cx, &["workflow-base"]);
        hidden(cx, &["workflow-branch"]);
    }
}

#[cfg(unix)]
#[gpui_kit::test]
fn an_open_round_blocks_another_and_links_to_it(cx: &mut TestAppContext) {
    let mut under_way = review();
    under_way["fixes"] = json!([round("open", json!([{"id":1,"revision":2,"state":"open","text":"fix in progress"}]))]);
    serve(vec![under_way, fix_run("running")]);
    let (view, cx) = open(cx);
    view.update(cx, |v, _| v.selected = Some("r".into()));
    poll(&view, cx);
    shown(cx, &["fix-still-open", "fix-link-open", "local-fixes", "fix-state-1"]);
    hidden(cx, &["fix-open"]);
    click(&view, cx, "fix-link-open");
    assert_eq!(selected(&view, cx), "f");
}

#[cfg(unix)]
#[gpui_kit::test]
fn each_comment_and_the_header_tell_what_is_known_about_the_fix(cx: &mut TestAppContext) {
    let mut fixed = review();
    fixed["fixes"] = json!([round("completed", json!([
        {"id":1,"revision":2,"state":"addressed_by_agents","fileChanged":false,"text":"addressed"},
        {"id":3,"revision":1,"state":"not_addressed","text":"not addressed: nothing was changed"}]))]);
    serve(vec![fixed, fix_run("completed")]);
    let (view, cx) = open(cx);
    view.update(cx, |v, _| v.selected = Some("r".into()));
    poll(&view, cx);
    shown(cx, &["local-fixes", "fix-round-0", "fix-counts-0", "fix-delivered-0", "fix-link-0",
        "fix-state-1", "fix-unchanged-1", "fix-state-3", "fix-reason-3", "fix-earlier-3", "fix-open"]);
    hidden(cx, &["fix-state-2", "fix-earlier-1", "fix-unchanged-3", "fix-reason-1", "fix-still-open"]);
    click(&view, cx, "fix-run-1");
    assert_eq!(selected(&view, cx), "f");
}

#[cfg(unix)]
#[gpui_kit::test]
fn a_finished_fix_run_links_back_and_offers_to_review_the_result(cx: &mut TestAppContext) {
    let service = serve(vec![fix_run("completed"), review()]);
    let (view, cx) = open(cx);
    view.update(cx, |v, _| v.selected = Some("f".into()));
    poll(&view, cx);
    shown(cx, &["fix-of", "fix-left-2", "fix-back", "fix-result"]);
    hidden(cx, &["result-review"]);
    click(&view, cx, "fix-result");
    shown(cx, &["result-review", "result-goal", "result-start"]);
    assert!(sent(&service).is_empty(), "the user confirms first");
    click(&view, cx, "result-start");
    assert_eq!(
        sent(&service),
        [("runs.create".to_string(), json!({"template":"local-review","version":1,
            "goal":"Check the fixes on gw/f","repository":"/work",
            "baseCommit":"b".repeat(40),"branch":"gw/f"}))]
    );
    assert_eq!(selected(&view, cx), "s");
    view.update(cx, |v, _| v.selected = Some("f".into()));
    poll(&view, cx);
    click(&view, cx, "fix-back");
    assert_eq!(selected(&view, cx), "r");
    // A cancelled run, and one that changed nothing, have nothing to review.
    let mut unchanged = fix_run("completed");
    unchanged["implementation"]["approved"] = json!("b".repeat(40));
    for (seq, mut run) in [(8, fix_run("cancelled")), (9, unchanged)] {
        run["seq"] = json!(seq);
        service.borrow_mut().runs[0] = run;
        view.update(cx, |v, _| v.selected = Some("f".into()));
        poll(&view, cx);
        shown(cx, &["fix-of"]);
        hidden(cx, &["fix-result", "result-review"]);
    }
}

#[cfg(unix)]
#[gpui_kit::test]
fn the_start_form_can_name_the_branch_to_review(cx: &mut TestAppContext) {
    let service = serve(vec![]);
    let (view, cx) = open(cx);
    shown(cx, &["workflow-base", "workflow-branch"]);
    let start = |cx: &mut VisualTestContext, branch: &str| {
        cx.update(|w, cx| {
            view.update(cx, |v, cx| {
                let input = v.forms[&v.page.as_ref().unwrap().form_key()].branch.clone().unwrap();
                v.goal.update(cx, |s, cx| s.set_value("Goal", w, cx));
                input.update(cx, |s, cx| s.set_value(branch.to_owned(), w, cx));
                cx.notify();
            })
        });
        settle(cx);
        click(&view, cx, "start-ready");
    };
    start(cx, "  ");
    let first = sent(&service);
    assert_eq!(first[0].1.get("branch"), None);
    // Back to the start form.
    service.borrow_mut().runs.clear();
    view.update(cx, |v, _| {
        v.selected = None;
        v.page = None;
    });
    poll(&view, cx);
    start(cx, " gw/x ");
    let second = sent(&service);
    assert_eq!((&second[0].1["base"], &second[0].1["branch"]), (&json!("main"), &json!("gw/x")));
}

#[gpui_kit::test]
fn a_review_of_a_result_says_it_is_being_prepared(cx: &mut TestAppContext) {
    serve(vec![review()]);
    let (view, cx) = open(cx);
    view.update(cx, |v, cx| {
        let create = Request::new("runs.create", json!({"goal":"g","baseCommit":"b"}));
        assert!(v.begin(Some(create)).is_some());
        cx.notify();
    });
    settle(cx);
    shown(cx, &["workflow-preparing"]);
}

#[gpui_kit::test]
fn a_posted_review_says_so_instead_of_stopped(cx: &mut TestAppContext) {
    let posted = json!({"id":"p","seq":9,"attempts":{},"artifacts":{},
        "reason":"Review is public; start a new run for more reviewers",
        "posting":{"phase":"public","result":{}},
        "run":{"goal":"Review","status":"completed","node":"finish","template":{"repository":"pull-request",
            "entry":"review","limits":{"maxAttemptsPerNode":3},"nodes":[
                {"id":"review","type":"review-gate","next":{"finish":"finish"}},{"id":"finish","type":"terminal"}]}}});
    serve(vec![posted]);
    let (_, cx) = open(cx);
    shown(cx, &["pr-posted"]);
    hidden(cx, &["workflow-stopped"]);
    assert!(bounds(cx, "pr-posted").top() < bounds(cx, "pr-header").top());
}

#[gpui_kit::test]
fn a_cancelled_run_says_the_branch_holds_the_delivered_commit(cx: &mut TestAppContext) {
    let mut late = fix_run("cancelled");
    late["implementation"]["delivered"] = json!("c".repeat(40));
    late["implementation"]["approved"] = json!("c".repeat(40));
    let service = serve(vec![late]);
    let (view, cx) = open(cx);
    shown(cx, &["impl-result", "impl-delivered", "impl-copy"]);
    let mut plain = fix_run("cancelled");
    plain["seq"] = json!(8);
    service.borrow_mut().runs[0] = plain;
    poll(&view, cx);
    hidden(cx, &["impl-delivered", "impl-result"]);
}

#[cfg(unix)]
#[gpui_kit::test]
fn the_fix_screens_wrap_in_a_narrow_window(cx: &mut TestAppContext) {
    let mut fixed = review();
    fixed["fixes"] = json!([round("completed", json!([
        {"id":1,"revision":2,"state":"not_addressed","text":"not addressed: ".repeat(30)}]))]);
    serve(vec![fixed]);
    let (view, cx) = open(cx);
    click(&view, cx, "fix-open");
    cx.simulate_resize(size(px(420.), px(6000.)));
    settle(cx);
    for id in ["local-fixes", "fix-delivered-0", "fix-counts-0", "fix-reason-1", "fix-form",
        "fix-access", "fix-comment-1", "fix-blocked-2", "fix-start-disabled"]
    {
        let at = bounds(cx, id);
        assert!(at.left() >= px(0.) && at.right() <= px(420.), "{id}: {at:?}");
    }
}

#[cfg(unix)]
#[gpui_kit::test]
fn a_fix_can_run_its_checks_on_an_ssh_host(cx: &mut TestAppContext) {
    let service = serve(vec![review()]);
    let (view, cx) = open(cx);
    click(&view, cx, "fix-open");
    hidden(cx, &["fix-where-here", "fix-where-ssh"]);
    service.borrow_mut().hosts = true;
    poll(&view, cx);
    set_commands(&view, cx, "true", "");
    click(&view, cx, "fix-where-ssh");
    shown(cx, &["fix-where-host", "fix-where-note", "fix-start-disabled"]);
    cx.update(|w, cx| {
        view.update(cx, |v, cx| {
            let input = v.pr.fix.as_ref().unwrap().place.host.clone();
            input.update(cx, |s, cx| s.set_value("gpu-box".to_owned(), w, cx));
            cx.notify();
        })
    });
    settle(cx);
    click(&view, cx, "fix-start");
    assert_eq!(sent(&service)[0].1["checkHost"], "gpu-box");
}

#[cfg(unix)]
#[gpui_kit::test]
fn a_changed_comment_drops_its_result_and_a_cancelled_delivery_shows(cx: &mut TestAppContext) {
    let mut fixed = review();
    fixed["fixes"] = json!([round("cancelled", json!([
        {"id":1,"revision":1,"state":"changed",
            "text":"the comment changed since the fix, which was made for revision 1; that result does not count"},
        {"id":3,"revision":2,"state":"addressed_by_agents","text":"addressed; cancelled after the delivery"}]))]);
    fixed["fixes"][0]["commit"] = json!("c".repeat(40));
    serve(vec![fixed]);
    let (view, cx) = open(cx);
    view.update(cx, |v, _| v.selected = Some("r".into()));
    poll(&view, cx);
    shown(cx, &["fix-round-0", "fix-delivered-0", "fix-counts-0", "fix-state-1", "fix-state-3"]);
    hidden(cx, &["fix-earlier-1", "fix-reason-1", "fix-unchanged-1"]);
}
