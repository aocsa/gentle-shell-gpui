use super::{Error, Request, WorkflowsView, json};
use crate::platform::workflows::fake;
use gpui_kit::{Bounds, Entity, Modifiers, Pixels, Task, TestAppContext, VisualTestContext, px, size};
use serde_json::Value;
use std::{cell::RefCell, rc::Rc, time::Duration};

struct Service {
    runs: Vec<Value>,
    rows: Value,
    /// Coverage cannot be read.
    broken: bool,
    /// Answers coverage over all batches.
    batches: bool,
    #[cfg(unix)]
    /// Takes `userExclude`.
    named: bool,
    /// A folder took the name of a proposed file.
    folder: bool,
    /// How many binary files the reviewer choice also withholds.
    binaries: usize,
    /// What the next launch meets.
    lose: Option<Error>,
    previews: Vec<Value>,
    sent: Vec<(String, Value)>,
}

fn template() -> Value {
    json!({"review":true,"repository":"read","entry":"choose","params":[],
        "roles":{"reviewer_tests":{"label":"Reviewer: Tests"}},"limits":{"maxAttemptsPerNode":3},
        "nodes":[{"id":"choose","type":"review-gate","next":{"launch":"reviewers"}},
            {"id":"reviewers","type":"fanout","next":{"success":"review"}},
            {"id":"review","type":"review-gate","next":{"choose":"choose","finish":"finish"}},
            {"id":"finish","type":"terminal"}]})
}

fn local(node: &str, status: &str) -> Value {
    json!({"id":"a","seq":3,"attempts":{},"artifacts":{},
        "run":{"goal":"Review add","status":status,"node":node,"template":template(),
            "repository":{"root":"/work","head":"a".repeat(40),"branch":"feature",
                "base":"b".repeat(40),"baseRef":"refs/heads/main"}},
        "review":{"batch":1,"total":2,"active":1,"skipped":[],"problems":[]},
        "localReview":{"branch":"feature","baseRef":"refs/heads/main","base":"b".repeat(40),
            "head":"a".repeat(40),"commits":2,"files":3,"additions":12,"deletions":1,
            "withheld":[{"path":".env","reason":"looks like a secret"}]}})
}

fn coverage() -> Value {
    json!({"items":[{"role":"reviewer_tests","section":1,"count":2,"files":["src/app.py"],
        "missing":[],"problems":[]}],"unaccounted":[],"withheld":[{"path":".env","reason":"looks like a secret"}]})
}

fn serve(runs: Vec<Value>) -> Rc<RefCell<Service>> {
    let row = |id: u64, state: &str, title: &str| {
        json!({"id":id,"revision":1,"state":state,"severity":"major","title":title,"body":"Body",
            "user":false,"roles":["reviewer_tests"],"history":[],
            "placement":{"kind":"line","file":"src/app.py","side":"RIGHT","line":2,"start_line":2}})
    };
    let service = Rc::new(RefCell::new(Service {
        runs,
        rows: json!([row(1, "draft", "Subtracts"), row(2, "withdrawn", "Gone")]),
        broken: false,
        batches: false,
        #[cfg(unix)]
        named: false,
        folder: false,
        binaries: 0,
        lose: None,
        previews: vec![],
        sent: vec![],
    }));
    let shared = service.clone();
    fake::set(move |method, params| {
        let mut s = shared.borrow_mut();
        Ok(match method {
            "templates.catalog" => json!([{"slug":"local-review","version":1,"builtin":false}]),
            "templates.get" => template(),
            "runs.list" => json!(s.runs.iter().map(|r| json!({"id":r["id"],"goal":r["run"]["goal"],
                "status":r["run"]["status"]})).collect::<Vec<_>>()),
            "runs.get" => s.runs.iter().find(|r| r["id"] == params["id"]).cloned().ok_or(Error::Invalid)?,
            "runs.events" => json!([]),
            // An engine without the model list: the model is typed.
            "models.list" => return Err(Error::Invalid),
            "optimization.diff" => return Err(Error::Invalid),
            "implementation.diff" => return Err(Error::Invalid),
            "review.catalog" => {
                let mut withheld = vec![json!({"path":".env","reason":"looks like a secret"})];
                withheld.extend((0..s.binaries).map(
                    |i| json!({"path":format!("assets/icon-{i}.png"),"reason":"binary"}),
                ));
                json!({"reviewers":[{"key":"tests","label":"Reviewer: Tests",
                    "focus":"Tests","model":"a/model","effort":"medium"}],
                    "exclude":["gen.lock"],"withheld":withheld})
            }
            // The probe: older services ignore the field and miss the reviewers.
            #[cfg(unix)]
            "review.preview" if params["userExclude"] == "" => {
                return Err(Error::Service(if s.named {
                    "Expected userExclude as a list of paths".into()
                } else {
                    "Choose 1\u{2013}16 reviewers".into()
                }));
            }
            "review.preview" => {
                s.previews.push(params.clone());
                json!({"turns":1,"maxFollowing":6,
                    "sections":[{"index":1,"lines":3,"files":[{"path":"src/app.py"}]}]})
            }
            "review.coverage" if s.broken => return Err(Error::Invalid),
            "review.coverage" if s.batches => {
                let mut all = coverage();
                let items = all["items"].clone();
                all["batches"] = json!([{"batch":1,"items":items},{"batch":2,"items":items}]);
                all["excluded"] = json!([{"path":"gen.lock","reason":"excluded by you"},
                    {"path":"long/".repeat(40),"oldPath":"old.py","reason":"excluded: vendored code ".repeat(6)}]);
                all["unaccounted"] = json!(["docs/a.md", "docs/b.md"]);
                all
            }
            "review.coverage" => coverage(),
            "comments.list" => {
                let rows = s.rows.as_array().unwrap().iter();
                json!(rows.filter(|r| params["all"] == true || r["state"] == "draft").collect::<Vec<_>>())
            }
            // As the service answers for a local review: the context lists no files.
            "runs.context" => {
                let part = if params["part"] == "structured" {
                    let mut files = json!([{"path":"src/app.py","hunks":[]},{"path":"gen.lock","hunks":[]},
                        {"path":".env","hunks":[]}]);
                    if s.folder {
                        files.as_array_mut().unwrap().push(json!({"path":"gen.lock/inner","hunks":[]}));
                    }
                    files
                } else {
                    json!({"source":"Committed changes of a local branch","commits":[]})
                };
                json!({"text":part.to_string(),"next":null})
            }
            _ => {
                s.sent.push((method.into(), params.clone()));
                if method == "review.launch"
                    && let Some(error) = s.lose.take()
                {
                    return Err(error);
                }
                if s.runs.is_empty() {
                    s.runs.push(local("choose", "waiting_approval"));
                }
                s.runs[0].clone()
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
        let folder = if cfg!(windows) { r"C:\work" } else { "/work" };
        let mut v = WorkflowsView::new(folder.into(), w, cx);
        v._poll = Task::ready(());
        v
    });
    cx.simulate_resize(size(px(900.), px(3200.)));
    poll(&view, cx);
    (view, cx)
}

fn bounds(cx: &mut VisualTestContext, id: &'static str) -> Bounds<Pixels> {
    cx.debug_bounds(id).unwrap_or_else(|| panic!("missing {id}"))
}

fn click(cx: &mut VisualTestContext, id: &'static str) {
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

fn sent(service: &Rc<RefCell<Service>>) -> Vec<(String, Value)> {
    let mut sent = std::mem::take(&mut service.borrow_mut().sent);
    for (_, params) in &mut sent {
        assert!(params.as_object_mut().unwrap().remove("key").is_some());
    }
    sent
}

/// Nothing that leads to GitHub may exist in a local review.
const POSTING: [&str; 8] = [
    "review.payload", "review.post", "pr-show-preview", "pr-post-disabled",
    "pr-event-hint", "pr-payload", "pr-open", "pr-header",
];

#[gpui_kit::test]
fn a_local_review_starts_from_a_repository_a_base_branch_and_a_goal(cx: &mut TestAppContext) {
    let service = serve(vec![]);
    let (view, cx) = open(cx);
    shown(cx, &["workflow-folder", "workflow-base", "local-note", "start-disabled"]);
    let set = |cx: &mut VisualTestContext, goal: bool, value: &str| {
        cx.update(|w, cx| {
            view.update(cx, |v, cx| {
                let input = v.forms[&v.page.as_ref().unwrap().form_key()].base.clone().unwrap();
                if goal {
                    v.goal.update(cx, |s, cx| s.set_value(value.to_owned(), w, cx));
                } else {
                    input.update(cx, |s, cx| s.set_value(value.to_owned(), w, cx));
                }
                cx.notify();
            })
        });
        settle(cx);
    };
    view.read_with(cx, |v, cx| {
        let form = &v.forms[&v.page.as_ref().unwrap().form_key()];
        assert_eq!(form.base.as_ref().unwrap().read(cx).value().as_ref(), "main");
    });
    set(cx, true, "Review add");
    shown(cx, &["start-ready"]);
    set(cx, false, "  ");
    shown(cx, &["start-disabled"]);
    set(cx, false, " develop ");
    click(cx, "start-ready");
    let repository = if cfg!(windows) { r"C:\work" } else { "/work" };
    assert_eq!(
        sent(&service),
        [(
            "runs.create".to_string(),
            json!({"template":"local-review","version":1,"goal":"Review add",
                "repository":repository,"base":"develop","params":{}})
        )]
    );
}

#[gpui_kit::test]
fn creating_a_local_review_says_it_is_being_prepared(cx: &mut TestAppContext) {
    serve(vec![local("review", "waiting_approval")]);
    let (view, cx) = open(cx);
    view.update(cx, |v, cx| {
        let create = Request::new("runs.create", json!({"goal":"g","base":"main"}));
        assert!(v.begin(Some(create)).is_some());
        cx.notify();
    });
    settle(cx);
    shown(cx, &["workflow-preparing"]);
}

#[gpui_kit::test]
fn the_header_names_the_branch_and_what_reviewers_are_not_shown(cx: &mut TestAppContext) {
    let service = serve(vec![local("review", "waiting_approval")]);
    let (view, cx) = open(cx);
    shown(cx, &["local-header", "local-branch", "local-counts", "local-withheld"]);
    hidden(cx, &POSTING);
    cx.simulate_resize(size(px(420.), px(3200.)));
    settle(cx);
    for id in ["local-branch", "local-counts", "local-withheld", "local-copy", "local-save"] {
        let at = bounds(cx, id);
        assert!(at.left() >= px(0.) && at.right() <= px(420.), "{id}: {at:?}");
    }
    let mut all_shown = local("review", "waiting_approval");
    all_shown["seq"] = json!(4);
    all_shown["localReview"]["withheld"] = json!([]);
    service.borrow_mut().runs[0] = all_shown;
    poll(&view, cx);
    shown(cx, &["local-header"]);
    hidden(cx, &["local-withheld"]);
}

#[gpui_kit::test]
fn choosing_reviewers_uses_the_pinned_paths_and_shows_turns(cx: &mut TestAppContext) {
    let service = serve(vec![local("choose", "waiting_approval")]);
    let (_, cx) = open(cx);
    // Two files besides the withheld one: a suggested exclusion and a change.
    shown(cx, &["pr-role-tests", "pr-withheld", "pr-proposed", "pr-included", "pr-file-1", "pr-file-2"]);
    hidden(cx, &["pr-file-0", "review.launch", "local-copy"]);
    hidden(cx, &POSTING);
    click(cx, "pr-role-tests");
    cx.executor().advance_clock(Duration::from_millis(300));
    settle(cx);
    click(cx, "review.launch");
    assert_eq!(
        sent(&service),
        [(
            "review.launch".to_string(),
            json!({"id":"a","seq":3,"exclude":["gen.lock"],"sectioned":true,
                "reviewers":[{"key":"tests","model":"a/model","effort":"medium"}]})
        )]
    );
}

#[gpui_kit::test]
fn drafts_are_curated_and_finished_without_any_way_to_post(cx: &mut TestAppContext) {
    let service = serve(vec![local("review", "waiting_approval")]);
    let (_, cx) = open(cx);
    shown(cx, &["pr-filter-2", "pr-add", "pr-edit-1", "comments.delete-1", "pr-diff-1",
        "pr-history-1", "review.choose", "review.finish", "runs.cancel"]);
    hidden(cx, &POSTING);
    click(cx, "comments.delete-1");
    assert_eq!(
        sent(&service),
        [("comments.delete".to_string(), json!({"id":"a","comment":1,"revision":1}))]
    );
    click(cx, "review.finish");
    assert!(sent(&service).is_empty(), "finishing needs confirmation");
    click(cx, "review.finish");
    assert_eq!(sent(&service)[0].0, "review.finish");
    click(cx, "review.choose");
    assert_eq!(sent(&service)[0].0, "review.choose");
}

/// Type into one of the comment form's fields.
fn write(cx: &mut VisualTestContext, field: &'static str, text: &str) {
    click(cx, field);
    cx.simulate_input(text);
    settle(cx);
}

#[gpui_kit::test]
fn the_side_and_severity_of_your_own_comment_are_chosen(cx: &mut TestAppContext) {
    let service = serve(vec![local("review", "waiting_approval")]);
    let (view, cx) = open(cx);
    let add = |cx: &mut VisualTestContext, chosen: &[&'static str]| {
        poll(&view, cx);
        click(cx, "pr-add");
        // Chosen, not typed: there is no field to write them in.
        shown(cx, &["pr-side-RIGHT", "pr-side-LEFT", "pr-severity-blocking", "pr-severity-major",
            "pr-severity-minor", "pr-severity-nit"]);
        hidden(cx, &["pr-side-field", "pr-severity-field"]);
        write(cx, "pr-file-field", "src/app.py");
        write(cx, "pr-line-field", "2");
        write(cx, "pr-title-field", "Adds twice");
        write(cx, "pr-body-field", "Say why");
        for id in chosen {
            click(cx, id);
        }
        click(cx, "pr-save");
    };
    let request = |severity: &str, side: &str| {
        (
            "comments.add".to_string(),
            json!({"id":"a","revision":0,"comment":null,"title":"Adds twice","body":"Say why",
                "severity":severity,"file":"src/app.py","line":2,"side":side}),
        )
    };
    add(cx, &[]);
    assert_eq!(sent(&service), [request("minor", "RIGHT")]);
    add(cx, &["pr-side-LEFT", "pr-severity-blocking"]);
    assert_eq!(sent(&service), [request("blocking", "LEFT")]);
    add(cx, &["pr-severity-nit", "pr-side-LEFT", "pr-side-RIGHT"]);
    assert_eq!(sent(&service), [request("nit", "RIGHT")]);
    // A comment that is there keeps its severity unless another is chosen.
    poll(&view, cx);
    click(cx, "pr-edit-1");
    hidden(cx, &["pr-side-RIGHT"]);
    click(cx, "pr-save");
    assert_eq!(sent(&service)[0].1["severity"], "major");
    poll(&view, cx);
    click(cx, "pr-edit-1");
    click(cx, "pr-severity-minor");
    click(cx, "pr-save");
    assert_eq!(sent(&service)[0].1["severity"], "minor");
}

#[gpui_kit::test]
fn more_reviewers_has_a_way_back_where_the_service_offers_it(cx: &mut TestAppContext) {
    let service = serve(vec![local("choose", "waiting_approval")]);
    let (view, cx) = open(cx);
    hidden(cx, &["review.back"]);
    let at = |node: &str, seq: u64, back: bool| {
        let mut run = local(node, "waiting_approval");
        run["seq"] = json!(seq);
        if back {
            run["review"]["back"] = json!(true);
        }
        run
    };
    service.borrow_mut().runs[0] = at("choose", 4, true);
    poll(&view, cx);
    shown(cx, &["review.back", "pr-role-tests"]);
    click(cx, "pr-role-tests");
    cx.executor().advance_clock(Duration::from_millis(300));
    settle(cx);
    assert!(sent(&service).is_empty());
    // The answer is the run at its comments again.
    service.borrow_mut().runs[0] = at("review", 5, false);
    click(cx, "review.back");
    assert_eq!(
        sent(&service),
        [("review.back".to_string(), json!({"id":"a","seq":4}))]
    );
    shown(cx, &["pr-card-1", "review.choose", "review.finish"]);
    hidden(cx, &["review.back"]);
    // Choosing again, the ticks made before are still there.
    service.borrow_mut().runs[0] = at("choose", 6, true);
    click(cx, "review.choose");
    assert_eq!(sent(&service)[0].0, "review.choose");
    cx.executor().advance_clock(Duration::from_millis(300));
    settle(cx);
    click(cx, "review.launch");
    let launched = sent(&service);
    assert_eq!(launched[0].0, "review.launch");
    assert_eq!(launched[0].1["reviewers"][0]["key"], "tests");
}

#[cfg(unix)]
#[gpui_kit::test]
fn the_comments_are_copied_and_saved_as_review_md(cx: &mut TestAppContext) {
    let dir = crate::TestDir::new();
    let root = dir.0.canonicalize().unwrap();
    let service = serve(vec![local("review", "waiting_approval")]);
    let (view, cx) = open(cx);
    hidden(cx, &["local-copied", "local-saved", "local-save-failed"]);
    click(cx, "local-copy");
    shown(cx, &["local-copied"]);
    let copied = cx.read_from_clipboard().and_then(|c| c.text()).unwrap();
    assert!(copied.starts_with("# Local review: Review add\n"), "{copied}");
    assert!(copied.contains("## Comments (1)\n\n### 1. major: Subtracts"), "{copied}");
    assert!(!copied.contains("Gone"), "{copied}");
    // The finished run keeps both, over comments that can no longer change.
    let mut done = local("finish", "completed");
    done["seq"] = json!(4);
    service.borrow_mut().runs[0] = done;
    poll(&view, cx);
    shown(cx, &["local-result", "local-copy", "local-save", "pr-history-1"]);
    hidden(cx, &["pr-edit-1", "pr-add", "comments.delete-1", "review.finish", "local-copied"]);
    hidden(cx, &POSTING);
    let save = |cx: &mut VisualTestContext| {
        click(cx, "local-save");
        let folder = root.clone();
        cx.simulate_path_prompt_response(move |_| Some(vec![folder]));
        settle(cx);
    };
    save(cx);
    shown(cx, &["local-saved"]);
    let file = root.join("review.md");
    assert_eq!(std::fs::read_to_string(&file).unwrap(), copied);
    std::fs::write(&file, "mine").unwrap();
    save(cx);
    shown(cx, &["local-save-failed"]);
    hidden(cx, &["local-saved"]);
    assert_eq!(std::fs::read_to_string(&file).unwrap(), "mine");
}

#[gpui_kit::test]
fn the_worst_draft_comes_first_on_screen_and_in_the_report(cx: &mut TestAppContext) {
    let service = serve(vec![local("review", "waiting_approval")]);
    {
        let mut s = service.borrow_mut();
        s.rows[0]["severity"] = json!("minor");
        s.rows[1]["state"] = json!("draft");
        s.rows[1]["severity"] = json!("blocking");
    }
    let (_, cx) = open(cx);
    assert!(bounds(cx, "pr-card-2").top() < bounds(cx, "pr-card-1").top());
    // As the command line writes it since it sorts too, with the ids.
    click(cx, "local-copy");
    let copied = cx.read_from_clipboard().and_then(|c| c.text()).unwrap();
    assert!(copied.contains("### 1. blocking: Gone (comment 2)"), "{copied}");
    assert!(copied.contains("### 2. minor: Subtracts (comment 1)"), "{copied}");
}

#[gpui_kit::test]
fn a_report_that_cannot_be_read_whole_is_not_copied(cx: &mut TestAppContext) {
    let service = serve(vec![local("review", "waiting_approval")]);
    let (_, cx) = open(cx);
    service.borrow_mut().broken = true;
    click(cx, "local-copy");
    shown(cx, &["local-failed"]);
    hidden(cx, &["local-copied"]);
    assert!(cx.read_from_clipboard().is_none());
}

#[gpui_kit::test]
fn a_finished_review_opens_with_its_result(cx: &mut TestAppContext) {
    let service = serve(vec![local("review", "waiting_approval")]);
    let (view, cx) = open(cx);
    cx.simulate_resize(size(px(1200.), px(700.)));
    settle(cx);
    let mut done = local("finish", "completed");
    done["seq"] = json!(4);
    service.borrow_mut().runs[0] = done;
    poll(&view, cx);
    let (body, result) = (bounds(cx, "workflows-body"), bounds(cx, "local-result"));
    assert!(result.top() >= body.top() && result.bottom() <= body.bottom(), "{result:?} {body:?}");
}

#[gpui_kit::test]
fn excluded_and_unaccounted_files_are_shown_over_all_batches(cx: &mut TestAppContext) {
    let service = serve(vec![local("review", "waiting_approval")]);
    service.borrow_mut().batches = true;
    let (_, cx) = open(cx);
    cx.simulate_resize(size(px(420.), px(6000.)));
    settle(cx);
    let fits = |cx: &mut VisualTestContext, ids: &[&'static str]| {
        for id in ids {
            let at = bounds(cx, id);
            assert!(at.left() >= px(0.) && at.right() <= px(420.), "{id}: {at:?}");
        }
    };
    fits(cx, &["coverage-excluded", "coverage-unaccounted"]);
    // Its own page says it with every batch, once.
    click(cx, "pr-filter-2");
    fits(cx, &["tab-excluded", "tab-batch-1", "tab-batch-2"]);
    hidden(cx, &["coverage-excluded", "coverage-unaccounted"]);
}

#[gpui_kit::test]
fn an_older_service_keeps_the_coverage_it_had(cx: &mut TestAppContext) {
    serve(vec![local("review", "waiting_approval")]);
    let (_, cx) = open(cx);
    click(cx, "pr-filter-2");
    hidden(cx, &["coverage-excluded", "coverage-unaccounted", "tab-excluded", "tab-batch-1"]);
}

#[cfg(unix)]
fn choose(cx: &mut VisualTestContext, button: &'static str) {
    click(cx, button);
    cx.executor().advance_clock(Duration::from_millis(300));
    settle(cx);
}

#[cfg(unix)]
#[gpui_kit::test]
fn preview_and_launch_say_which_exclusions_the_user_named(cx: &mut TestAppContext) {
    let service = serve(vec![local("choose", "waiting_approval")]);
    service.borrow_mut().named = true;
    let (_, cx) = open(cx);
    choose(cx, "pr-role-tests");
    let last = |service: &Rc<RefCell<Service>>| service.borrow().previews.last().unwrap().clone();
    assert_eq!(last(&service)["exclude"], json!(["gen.lock"]));
    assert_eq!(last(&service)["userExclude"], json!([]));
    // Exclude src/app.py by hand.
    choose(cx, "pr-file-2");
    assert_eq!(last(&service)["userExclude"], json!(["src/app.py"]));
    // Put the proposed file back and exclude it again: now the user named it.
    choose(cx, "pr-file-1");
    assert_eq!(last(&service)["userExclude"], Value::Null);
    choose(cx, "pr-file-1");
    assert_eq!(last(&service)["userExclude"], json!(["gen.lock", "src/app.py"]));
    choose(cx, "pr-file-2");
    click(cx, "review.launch");
    let launched = sent(&service);
    assert_eq!(launched[0].1["exclude"], json!(["gen.lock"]));
    assert_eq!(launched[0].1["userExclude"], json!(["gen.lock"]));
}

#[cfg(unix)]
#[gpui_kit::test]
fn a_lost_launch_is_sent_again_exactly_as_it_was(cx: &mut TestAppContext) {
    let mut other = local("choose", "waiting_approval");
    other["id"] = json!("b");
    let service = serve(vec![local("choose", "waiting_approval"), other]);
    service.borrow_mut().named = true;
    let (view, cx) = open(cx);
    choose(cx, "pr-role-tests");
    let launch = |cx: &mut VisualTestContext, error: Option<Error>| {
        service.borrow_mut().lose = error;
        click(cx, "review.launch");
        let mut sent = std::mem::take(&mut service.borrow_mut().sent);
        assert_eq!(sent.len(), 1);
        sent.remove(0).1
    };
    let first = launch(cx, Some(Error::Invalid));
    assert_eq!(first["userExclude"], json!([]));
    // Reading again keeps the choices, and still no new request is made of them.
    click(cx, "pr-reload");
    cx.executor().advance_clock(Duration::from_millis(300));
    settle(cx);
    assert_eq!(launch(cx, Some(Error::Offline)), first);
    assert_eq!(launch(cx, Some(Error::Invalid)), first);
    // Another choice is another request.
    choose(cx, "pr-file-2");
    let changed = launch(cx, Some(Error::Service("Choose reviewers first".into())));
    assert_ne!(changed["key"], first["key"]);
    // A refusal is an answer: nothing was lost, so nothing is repeated.
    let lost = launch(cx, Some(Error::Invalid));
    assert_ne!(lost["key"], changed["key"]);
    // Looking at another run does not forget it; the same choices made again
    // are the same request.
    for run in ["b", "a"] {
        view.update(cx, |v, _| v.selected = Some(run.into()));
        poll(&view, cx);
    }
    choose(cx, "pr-role-tests");
    choose(cx, "pr-file-2");
    assert_eq!(launch(cx, None), lost);
}

#[cfg(unix)]
#[gpui_kit::test]
fn an_older_service_is_told_only_what_to_exclude(cx: &mut TestAppContext) {
    let service = serve(vec![local("choose", "waiting_approval")]);
    let (_, cx) = open(cx);
    choose(cx, "pr-role-tests");
    choose(cx, "pr-file-2");
    assert!(service.borrow().previews.iter().all(|p| p.get("userExclude").is_none()));
    click(cx, "review.launch");
    let launched = sent(&service);
    assert_eq!(launched[0].1["exclude"], json!(["gen.lock", "src/app.py"]));
    assert_eq!(launched[0].1.get("userExclude"), None);
}

#[cfg(unix)]
#[gpui_kit::test]
fn a_file_under_an_excluded_name_is_shown_as_excluded_with_it(cx: &mut TestAppContext) {
    let service = serve(vec![local("choose", "waiting_approval")]);
    service.borrow_mut().folder = true;
    let (_, cx) = open(cx);
    // The withheld file, gen.lock (proposed), gen.lock/inner and src/app.py.
    shown(cx, &["pr-file-1", "pr-covered-2", "pr-file-3"]);
    hidden(cx, &["pr-file-2"]);
    choose(cx, "pr-file-1");
    shown(cx, &["pr-file-2"]);
    hidden(cx, &["pr-covered-2"]);
}

#[gpui_kit::test]
fn the_launcher_names_the_workflows_still_to_be_imported(cx: &mut TestAppContext) {
    let imported = Rc::new(RefCell::new(Vec::<&str>::new()));
    let catalog = imported.clone();
    let service = serve(vec![]);
    let (view, cx) = open(cx);
    fake::set(move |method, params| {
        Ok(match method {
            "templates.catalog" => {
                let mut all = vec![json!({"slug":"standard","version":1,"builtin":true})];
                all.extend(catalog.borrow().iter().map(
                    |slug| json!({"slug":slug,"version":1,"builtin":false}),
                ));
                json!(all)
            }
            "templates.get" => {
                let mut t = template();
                t["review"] = Value::Null;
                t["repository"] = json!(false);
                match params["slug"].as_str().unwrap() {
                    "planning" => t["planning"] = json!(true),
                    "local-review" => t = template(),
                    "pr-review" => t["repository"] = json!("pull-request"),
                    "push-pr" => {
                        t["repository"] = json!(true);
                        t["nodes"] = json!([{"id":"publish","type":"publish","next":{"success":"done"}}]);
                    }
                    _ => {}
                }
                t
            }
            "runs.list" => json!([]),
            // Present in every service that runs these workflows.
            "implementation.diff" => json!({}),
            _ => return Err(Error::Invalid),
        })
    });
    drop(service);
    view.update(cx, |v, _| {
        v.choice = None;
        v.generation += 1;
    });
    poll(&view, cx);
    let missing = [
        "import-missing-planning",
        "import-missing-local-review",
        "import-missing-pr-review",
        "import-missing-push-pr",
    ];
    shown(cx, &["workflow-import-hint"]);
    shown(cx, &missing);
    imported.borrow_mut().push("local-review");
    poll(&view, cx);
    shown(cx, &["workflow-import-hint", missing[0], missing[2], missing[3]]);
    hidden(cx, &[missing[1]]);
    imported.borrow_mut().extend(["planning", "pr-review", "push-pr"]);
    poll(&view, cx);
    hidden(cx, &["workflow-import-hint"]);
    hidden(cx, &missing);
}

#[gpui_kit::test]
fn a_pull_request_link_in_a_text_only_workflow_offers_pr_review(cx: &mut TestAppContext) {
    let service = serve(vec![]);
    let (view, cx) = open(cx);
    fake::set(move |method, params| {
        Ok(match method {
            "templates.catalog" => json!([
                {"slug":"standard","version":1,"builtin":true},
                {"slug":"pr-review","version":1,"builtin":false},
                {"slug":"pr-review","version":2,"builtin":false}]),
            "templates.get" => {
                let mut t = template();
                t["review"] = Value::Null;
                t["repository"] = json!(false);
                if params["slug"] == "pr-review" {
                    t["repository"] = json!("pull-request");
                }
                t
            }
            "runs.list" => json!([]),
            _ => return Err(Error::Invalid),
        })
    });
    drop(service);
    view.update(cx, |v, _| {
        v.choice = None;
        v.generation += 1;
    });
    poll(&view, cx);
    let goal = |value: &'static str, cx: &mut VisualTestContext| {
        cx.update(|w, cx| {
            view.update(cx, |v, cx| {
                v.goal.update(cx, |s, cx| s.set_value(value, w, cx));
                cx.notify();
            })
        });
        poll(&view, cx);
    };
    goal("add retries", cx);
    hidden(cx, &["pull-hint", "pull-hint-use"]);
    goal("can you review this PR https://github.com/a/b/pull/7?", cx);
    shown(cx, &["pull-hint", "pull-hint-use"]);
    let at = bounds(cx, "pull-hint-use").center();
    cx.simulate_click(at, Modifiers::none());
    poll(&view, cx);
    hidden(cx, &["pull-hint"]);
    shown(cx, &["start-ready"]);
    view.read_with(cx, |v, cx| {
        let page = v.page.as_ref().unwrap();
        assert_eq!((page.revision.slug.as_str(), page.revision.version), ("pr-review", 2));
        assert_eq!(v.goal.read(cx).value().to_string(), "https://github.com/a/b/pull/7");
    });
}

#[gpui_kit::test]
fn many_withheld_files_do_not_push_the_next_step_away(cx: &mut TestAppContext) {
    let mut run = local("choose", "waiting_approval");
    run["localReview"]["withheld"] = (0..40)
        .map(|i| json!({"path":format!("assets/icon-{i}.png"),"reason":"binary"}))
        .collect();
    serve(vec![run]).borrow_mut().binaries = 40;
    let (_, cx) = open(cx);
    // The same in the reviewer choice, which lists them again.
    assert!(bounds(cx, "pr-withheld-files").size.height <= px(200.));
    // All forty are in a list of its own height, which scrolls.
    assert!(bounds(cx, "local-withheld").size.height <= px(260.));
    assert!(bounds(cx, "local-withheld-files").size.height <= px(200.));
}

#[gpui_kit::test]
fn the_review_gate_looks_unavailable_while_the_service_does_not_answer(cx: &mut TestAppContext) {
    serve(vec![local("review", "waiting_approval")]);
    let (view, cx) = open(cx);
    shown(cx, &["review.choose", "review.finish"]);
    fake::set(|_, _| Err(Error::Invalid));
    poll(&view, cx);
    shown(cx, &["review.choose-disabled", "review.finish-disabled"]);
}

#[gpui_kit::test]
fn an_unfinished_review_can_still_be_copied_and_says_it_is_not_complete(cx: &mut TestAppContext) {
    let service = serve(vec![local("reviewers", "cancelled")]);
    service.borrow_mut().batches = true;
    let (_, cx) = open(cx);
    shown(cx, &["local-unfinished", "local-result", "local-copy", "local-save"]);
    // The drafts are still for a finished round only.
    hidden(cx, &["pr-card-1", "local-fix"]);
    click(cx, "local-copy");
    let copied = cx.read_from_clipboard().and_then(|c| c.text()).unwrap();
    assert!(copied.contains("**Not complete: the run was cancelled.**"), "{copied}");
}
