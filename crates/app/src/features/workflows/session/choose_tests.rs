//! Choosing reviewers: the kinds of code each one reads, and the model list.
//! What is shown, and what `review.preview` and `review.launch` send.
use super::*;
use crate::shared::copy::drawn;
use gpui_kit::{AppContext as _, KeyUpEvent, Keystroke, Task};

struct Fake {
    run: Value,
    catalog: Value,
    /// What `review.preview` answers.
    plan: Value,
    coverage: Value,
    /// What `models.list` answers; `Err` is the engine's refusal.
    models: Result<Value, String>,
    /// How many times the models were asked.
    asked: usize,
    previews: Vec<Value>,
    sent: Vec<(String, Value)>,
}

fn files() -> Value {
    json!([
        {"path":"docs/a.md","kind":"production","lines":48},
        {"path":"gen.lock","kind":"production","lines":1000},
        {"path":"src/a.rs","kind":"production","lines":400},
        {"path":"tests/a.rs","kind":"tests","lines":244}
    ])
}

fn catalog() -> Value {
    json!({"reviewers":[
        {"key":"correctness","label":"Reviewer: Correctness","focus":"Bugs",
            "model":"anthropic/claude-sonnet","effort":"high"},
        {"key":"docs","label":"Reviewer: Docs","focus":"Words",
            "model":"anthropic/claude-sonnet","effort":"medium"}],
        "exclude":["gen.lock"],"withheld":[],"files":files()})
}

fn models() -> Value {
    json!({"models":[
        {"model":"anthropic/claude-opus","provider":"anthropic","name":"Claude Opus",
            "efforts":["low","medium","high","xhigh","max"]},
        {"model":"anthropic/claude-sonnet","provider":"anthropic","name":"Claude Sonnet",
            "efforts":["off","minimal","low","medium","high"]},
        {"model":"openai-codex/gpt-codex","provider":"openai-codex","name":"GPT Codex",
            "efforts":["minimal","low","medium"]}
    ]})
}

fn fake(run: Value) -> Fake {
    Fake {
        run,
        catalog: catalog(),
        plan: json!({"turns":2,"maxFollowing":6,"sections":[]}),
        coverage: json!({"items":[],"unaccounted":[],"withheld":[]}),
        models: Ok(models()),
        asked: 0,
        previews: vec![],
        sent: vec![],
    }
}

fn answer(s: &mut Fake, method: &str, params: &Value) -> Result<Value, Error> {
    if params["key"].is_string() {
        let mut params = params.clone();
        params.as_object_mut().unwrap().remove("key");
        s.sent.push((method.into(), params));
        return Ok(s.run.clone());
    }
    Ok(match method {
        "templates.catalog" => json!([{"slug":"local-review","version":1,"builtin":false}]),
        "templates.get" => s.run["run"]["template"].clone(),
        "runs.list" => json!([{"id":s.run["id"],"goal":s.run["run"]["goal"],
            "status":s.run["run"]["status"]}]),
        "runs.get" => s.run.clone(),
        "runs.events" => json!([]),
        "review.catalog" => s.catalog.clone(),
        "runs.context" => {
            let paths = json!([{"path":"docs/a.md"},{"path":"gen.lock"},{"path":"src/a.rs"},
                {"path":"tests/a.rs"}]);
            json!({"text":paths.to_string(),"next":null})
        }
        // The probe of a service that does not take `userExclude`.
        "review.preview" if params["userExclude"] == "" => return Err(Error::Invalid),
        "review.preview" => {
            s.previews.push(params.clone());
            s.plan.clone()
        }
        "models.list" => {
            s.asked += 1;
            match &s.models {
                Ok(models) => models.clone(),
                #[cfg(unix)]
                Err(said) => return Err(Error::Service(said.clone())),
                #[cfg(not(unix))]
                Err(_) => return Err(Error::Invalid),
            }
        }
        "comments.list" => json!([]),
        "review.coverage" => s.coverage.clone(),
        _ => return Err(Error::Invalid),
    })
}

fn serve_review(change: impl FnOnce(&mut Fake)) -> Rc<RefCell<Fake>> {
    let mut service = fake(local_review("choose"));
    change(&mut service);
    let service = Rc::new(RefCell::new(service));
    let shared = service.clone();
    fake::set(move |method, params| answer(&mut shared.borrow_mut(), method, params));
    service
}

/// The session page over a run at its choice of reviewers, tall enough for it.
fn page(cx: &mut TestAppContext) -> (Entity<WorkflowsView>, &mut VisualTestContext) {
    let (view, cx) = open(cx);
    cx.simulate_resize(size(px(1200.), px(3000.)));
    settle(cx);
    (view, cx)
}

/// The page in a window of the app's kind, where Tab moves the focus.
fn keyboard_page(cx: &mut TestAppContext) -> (Entity<WorkflowsView>, VisualTestContext) {
    cx.update(gpui_kit::init);
    let built = Rc::new(RefCell::new(None));
    let slot = built.clone();
    let opening = cx.update(|cx| {
        gpui_kit::open_window(Default::default(), cx, move |window, cx| {
            let view = cx.new(|cx| {
                WorkflowsView::session(
                    crate::features::workflows::Host::local(),
                    "/w".into(),
                    Some("a".into()),
                    false,
                    window,
                    cx,
                )
            });
            *slot.borrow_mut() = Some(view.clone());
            view
        })
    });
    let (handle, _) = cx.foreground_executor().block_test(opening).unwrap();
    let view = built.borrow().clone().unwrap();
    let mut cx = VisualTestContext::from_window(handle, cx);
    cx.simulate_resize(size(px(1200.), px(3000.)));
    settle(&mut cx);
    (view, cx)
}

fn tree(cx: &mut VisualTestContext) -> Value {
    cx.simulate_accessibility_activation();
    cx.update(|window, _| window.refresh());
    settle(cx);
    cx.update(|window, _| window.debug_a11y_tree_json())
        .and_then(|json| serde_json::from_str(&json).ok())
        .expect("an accessibility tree")
}

/// The accessibility node of the element `id`: its role, name and state.
fn aria(cx: &mut VisualTestContext, id: &str) -> Value {
    let element = format!("Name(\"{id}\")");
    tree(cx)["nodes"]
        .as_object()
        .and_then(|nodes| nodes.values().find(|node| node["element_id"] == *element))
        .map(|node| node["aria"].clone())
        .unwrap_or_else(|| panic!("no node for {id}"))
}

fn name(cx: &mut VisualTestContext, id: &str) -> String {
    aria(cx, id)["label"].as_str().unwrap_or_default().into()
}

fn toggled(cx: &mut VisualTestContext, id: &str) -> String {
    let node = aria(cx, id);
    assert_eq!(node["role"], "CheckBox", "{id}");
    node["toggled"].as_str().unwrap_or_default().into()
}

/// What is written on the screen.
fn words(cx: &mut VisualTestContext) -> Vec<String> {
    settle(cx);
    drawn::take();
    cx.update(|window, _| window.refresh());
    settle(cx);
    drawn::take()
        .into_iter()
        .map(|text| text.shown.to_string())
        .collect()
}

fn says(cx: &mut VisualTestContext, said: &str) {
    let all = words(cx);
    assert!(all.iter().any(|text| text == said), "{said:?} in {all:#?}");
}

/// The reviewers of the last preview asked.
fn previewed(service: &Rc<RefCell<Fake>>) -> Value {
    service.borrow().previews.last().expect("a preview")["reviewers"].clone()
}

fn launched(service: &Rc<RefCell<Fake>>) -> Value {
    let mut sent = std::mem::take(&mut service.borrow_mut().sent);
    assert_eq!(sent.len(), 1, "{sent:?}");
    let (method, params) = sent.remove(0);
    assert_eq!(method, "review.launch");
    params
}

fn reviewer(key: &str, effort: &str) -> Value {
    json!({"key":key,"model":"anthropic/claude-sonnet","effort":effort})
}

fn narrowed(mut reviewer: Value, kinds: &[&str]) -> Value {
    reviewer["kinds"] = json!(kinds);
    reviewer
}

/// Each key down and up: a button is pressed when its key is let go.
fn press(cx: &mut VisualTestContext, keys: &'static str) {
    for key in keys.split(' ') {
        cx.simulate_keystrokes(key);
        cx.simulate_event(KeyUpEvent {
            keystroke: Keystroke::parse(key).unwrap(),
        });
        settle(cx);
    }
}

fn field(view: &Entity<WorkflowsView>, cx: &mut VisualTestContext, name: &str) -> String {
    view.read_with(cx, |v, cx| v.pr.value(name, cx))
}

#[gpui_kit::test]
fn the_kinds_in_scope_are_counted_and_follow_exclude(cx: &mut TestAppContext) {
    serve_review(|_| {});
    let (_, cx) = page(cx);
    shown(cx, &["pr-in-scope"]);
    // The excluded gen.lock counts for nothing; 448 of 692 lines.
    assert_eq!(
        name(cx, "pr-kind-production"),
        "Production · 448 lines (65%) · 2 files"
    );
    assert_eq!(
        name(cx, "pr-kind-tests"),
        "Tests · 244 lines (35%) · 1 file"
    );
    hidden(cx, &["pr-kind-benchmark"]);
    assert_eq!(toggled(cx, "pr-kind-production"), "True");
    // docs/a.md is left out: the numbers follow at once.
    click(cx, "pr-file-0");
    assert_eq!(
        name(cx, "pr-kind-production"),
        "Production · 400 lines (62%) · 1 file"
    );
    assert_eq!(
        name(cx, "pr-kind-tests"),
        "Tests · 244 lines (38%) · 1 file"
    );
    // With one kind left, no boxes.
    click(cx, "pr-file-3");
    hidden(cx, &["pr-in-scope", "pr-kind-production", "pr-kind-tests"]);
}

#[gpui_kit::test]
fn an_untouched_page_sends_what_it_sends_today(cx: &mut TestAppContext) {
    let service = serve_review(|_| {});
    let (_, cx) = page(cx);
    click(cx, "pr-role-correctness");
    click(cx, "pr-role-docs");
    let whole = json!([reviewer("correctness", "high"), reviewer("docs", "medium")]);
    assert_eq!(previewed(&service), whole);
    decide(cx, "review.launch");
    assert_eq!(
        launched(&service),
        json!({"id":"a","seq":3,"exclude":["gen.lock"],"sectioned":true,"reviewers":whole})
    );
}

#[gpui_kit::test]
fn an_older_engine_and_a_single_kind_show_no_boxes(cx: &mut TestAppContext) {
    for files in [
        Value::Null,
        json!([{"path":"src/a.rs","kind":"production","lines":4}]),
    ] {
        let service = serve_review(|s| {
            s.catalog["files"] = files.clone();
            if files.is_null() {
                s.catalog.as_object_mut().unwrap().remove("files");
            }
        });
        let (_, cx) = page(cx);
        click(cx, "pr-role-docs");
        hidden(
            cx,
            &[
                "pr-in-scope",
                "pr-kind-production",
                "pr-kind-docs-production",
                "pr-kind-docs-tests",
            ],
        );
        assert_eq!(previewed(&service), json!([reviewer("docs", "medium")]));
    }
}

#[gpui_kit::test]
fn only_a_narrowed_reviewer_is_sent_with_kinds(cx: &mut TestAppContext) {
    let service = serve_review(|_| {});
    let (_, cx) = page(cx);
    click(cx, "pr-role-correctness");
    click(cx, "pr-role-docs");
    assert_eq!(toggled(cx, "pr-kind-docs-tests"), "True");
    assert_eq!(name(cx, "pr-kind-docs-tests"), "Tests");
    click(cx, "pr-kind-docs-tests");
    assert_eq!(toggled(cx, "pr-kind-docs-tests"), "False");
    let chosen = json!([
        reviewer("correctness", "high"),
        narrowed(reviewer("docs", "medium"), &["production"])
    ]);
    assert_eq!(previewed(&service), chosen);
    decide(cx, "review.launch");
    assert_eq!(launched(&service)["reviewers"], chosen);
    click(cx, "pr-kind-docs-tests");
    assert_eq!(
        previewed(&service),
        json!([reviewer("correctness", "high"), reviewer("docs", "medium")])
    );
}

#[gpui_kit::test]
fn the_last_kind_of_a_reviewer_cannot_be_taken_away(cx: &mut TestAppContext) {
    let service = serve_review(|_| {});
    let (_, cx) = page(cx);
    click(cx, "pr-role-docs");
    click(cx, "pr-kind-docs-tests");
    let asked = service.borrow().previews.len();
    click(cx, "pr-kind-docs-production");
    assert_eq!(toggled(cx, "pr-kind-docs-production"), "True");
    assert_eq!(service.borrow().previews.len(), asked);
}

#[gpui_kit::test]
fn the_row_changes_a_kind_for_every_reviewer_also_ticked_later(cx: &mut TestAppContext) {
    let service = serve_review(|_| {});
    let (_, cx) = page(cx);
    click(cx, "pr-role-correctness");
    click(cx, "pr-kind-tests");
    assert_eq!(toggled(cx, "pr-kind-tests"), "False");
    assert_eq!(
        previewed(&service),
        json!([narrowed(reviewer("correctness", "high"), &["production"])])
    );
    click(cx, "pr-role-docs");
    assert_eq!(toggled(cx, "pr-kind-docs-tests"), "False");
    assert_eq!(
        previewed(&service)[1],
        narrowed(reviewer("docs", "medium"), &["production"])
    );
    // Reviewers that differ show a third state; pressing it gives it to all.
    click(cx, "pr-kind-docs-tests");
    assert_eq!(toggled(cx, "pr-kind-tests"), "Mixed");
    click(cx, "pr-kind-tests");
    assert_eq!(toggled(cx, "pr-kind-tests"), "True");
    assert_eq!(
        previewed(&service),
        json!([reviewer("correctness", "high"), reviewer("docs", "medium")])
    );
    // A reviewer that reads tests alone keeps them when the row takes them.
    click(cx, "pr-kind-docs-production");
    click(cx, "pr-kind-tests");
    assert_eq!(
        previewed(&service),
        json!([
            narrowed(reviewer("correctness", "high"), &["production"]),
            narrowed(reviewer("docs", "medium"), &["tests"])
        ])
    );
}

#[gpui_kit::test]
fn kinds_follow_the_scope_and_an_idle_reviewer_says_so(cx: &mut TestAppContext) {
    let service = serve_review(|_| {});
    let (_, cx) = page(cx);
    click(cx, "pr-role-correctness");
    click(cx, "pr-role-docs");
    click(cx, "pr-kind-docs-production");
    hidden(cx, &["pr-idle-docs"]);
    // No test left in scope: docs reads nothing, which it is still sent with.
    service.borrow_mut().plan = json!({"turns":1,"maxFollowing":6,"sections":[],"idle":["docs"]});
    click(cx, "pr-file-3");
    assert_eq!(
        previewed(&service),
        json!([
            reviewer("correctness", "high"),
            narrowed(reviewer("docs", "medium"), &["tests", "benchmark"])
        ])
    );
    shown(cx, &["pr-idle-docs"]);
    hidden(cx, &["pr-idle-correctness", "pr-in-scope"]);
    says(
        cx,
        "Nothing to read: no file in scope is of the kinds it reads (Tests, Benchmarks).",
    );
    // The number of turns is the preview's.
    says(cx, "1 agent turn now, up to 6 more");
    // With nobody left who reads something there is nothing to start.
    service.borrow_mut().plan = json!({"turns":0,"maxFollowing":0,"sections":[],"idle":["docs"]});
    click(cx, "pr-role-correctness");
    shown(cx, &["pr-idle-docs", "review.launch-disabled"]);
    hidden(cx, &["review.launch"]);
    says(cx, "No chosen reviewer has anything to read.");
}

#[gpui_kit::test]
fn sections_and_files_name_their_kinds(cx: &mut TestAppContext) {
    serve_review(|s| {
        s.plan = json!({"turns":2,"maxFollowing":6,"sections":[
            {"index":1,"lines":3,"kinds":["production","tests"],"files":[{"path":"tests/a.rs"}]},
            {"index":2,"lines":1,"files":[{"path":"src/a.rs"}]}]});
    });
    let (_, cx) = page(cx);
    click(cx, "pr-role-docs");
    says(
        cx,
        "Section 1 · 3 changed lines · Production, Tests · tests/a.rs",
    );
    says(cx, "Section 2 · 1 changed line · src/a.rs");
    assert_eq!(name(cx, "pr-file-3"), "tests/a.rs · Tests");
    assert_eq!(name(cx, "pr-file-2"), "src/a.rs");
    says(cx, "Tests");
}

#[gpui_kit::test]
fn coverage_names_the_files_given_to_no_reviewer(cx: &mut TestAppContext) {
    serve_review(|s| {
        s.run = local_review("review");
        // As the service answers: what was given to nobody is accounted for by nobody either.
        let item = json!({"role":"reviewer_correctness","section":1,"files":["src/a.rs"],
            "missing":[],"problems":[]});
        s.coverage = json!({"batches":[{"batch":1,"items":[item]}],
            "excluded":[{"path":"a.lock","reason":"excluded by you"}],
            "unaccounted":["a.lock","bench/b.rs","src/left.rs","tests/a.rs"],
            "withheld":[],"unread":[{"path":"tests/a.rs","kind":"tests"},
                {"path":"bench/b.rs","kind":"benchmark"}]});
    });
    let (_, cx) = page(cx);
    shown(cx, &["coverage-unread"]);
    says(cx, "Not given to any reviewer: 2");
    says(cx, "tests/a.rs · Tests");
    says(cx, "bench/b.rs · Benchmarks");
    // Each file is named once: this one was given to a reviewer that left it out.
    says(cx, "Files no reviewer accounted for: 1");
    click(cx, "pr-filter-2");
    // The page that has it all says it, and the overview above no longer.
    shown(cx, &["tab-unread", "tab-excluded"]);
    hidden(
        cx,
        &[
            "coverage-unread",
            "coverage-excluded",
            "coverage-unaccounted",
        ],
    );
    says(cx, "Not covered by anyone: src/left.rs");
    // Every frame draws them again.
    let all: std::collections::BTreeSet<_> = words(cx).into_iter().collect();
    let count = |named: &str| all.iter().filter(|text| text.contains(named)).count();
    assert_eq!((count("tests/a.rs"), count("a.lock")), (1, 1), "{all:#?}");
    // Nothing is announced and then left empty.
    let open = |text: &&String| text.is_empty() || text.ends_with(": ") || text.ends_with("· ");
    assert!(!all.iter().any(|text| open(&text)), "{all:#?}");
}

#[gpui_kit::test]
fn the_boxes_are_reached_by_keyboard_and_fit_a_narrow_pane(cx: &mut TestAppContext) {
    let service = serve_review(|_| {});
    let (_, mut cx) = keyboard_page(cx);
    let cx = &mut cx;
    cx.update(|window, _| window.set_rem_size(px(24.)));
    cx.simulate_resize(size(px(420.), px(6000.)));
    settle(cx);
    click(cx, "pr-role-docs");
    for id in [
        "pr-in-scope",
        "pr-kind-production",
        "pr-kind-tests",
        "pr-kind-docs-production",
        "pr-kind-docs-tests",
        "pr-model-pick-docs",
        "pr-model-all",
    ] {
        let at = cx
            .debug_bounds(id)
            .unwrap_or_else(|| panic!("missing {id}"));
        assert!(
            at.left() >= px(0.) && at.right() <= px(420.),
            "{id}: {at:?}"
        );
    }
    // The press leaves the focus on the box, so the keyboard works it.
    click(cx, "pr-kind-docs-tests");
    press(cx, "space");
    assert_eq!(toggled(cx, "pr-kind-docs-tests"), "True");
    press(cx, "enter");
    assert_eq!(toggled(cx, "pr-kind-docs-tests"), "False");
    assert_eq!(
        previewed(&service),
        json!([narrowed(reviewer("docs", "medium"), &["production"])])
    );
    // The last one is not a stop, so it is not pressed by keyboard either.
    press(cx, "space");
    assert_eq!(toggled(cx, "pr-kind-docs-tests"), "True");
    press(cx, "space tab space");
    assert_eq!(toggled(cx, "pr-kind-docs-production"), "True");
    assert_eq!(
        previewed(&service),
        json!([narrowed(reviewer("docs", "medium"), &["production"])])
    );
}

#[gpui_kit::test]
fn nothing_changes_while_a_request_is_being_sent(cx: &mut TestAppContext) {
    let service = serve_review(|_| {});
    let (view, cx) = page(cx);
    click(cx, "pr-role-docs");
    let asked = service.borrow().previews.len();
    view.update(cx, |v, cx| {
        v.sending = true;
        cx.notify();
    });
    settle(cx);
    click(cx, "pr-kind-tests");
    click(cx, "pr-kind-docs-tests");
    click(cx, "pr-model-pick-docs");
    hidden(cx, &["pr-model-row-anthropic/claude-opus"]);
    click(cx, "pr-model-all");
    hidden(cx, &["pr-model-row-anthropic/claude-opus"]);
    assert_eq!(toggled(cx, "pr-kind-docs-tests"), "True");
    assert_eq!(service.borrow().previews.len(), asked);
}

#[gpui_kit::test]
fn the_models_are_asked_once_and_name_the_button(cx: &mut TestAppContext) {
    let service = serve_review(|_| {});
    let (_, cx) = page(cx);
    assert_eq!(service.borrow().asked, 0, "nothing needs a name yet");
    click(cx, "pr-role-docs");
    assert_eq!(service.borrow().asked, 1);
    assert_eq!(name(cx, "pr-model-pick-docs"), "Claude Sonnet");
    hidden(cx, &["pr-docs-model-field"]);
    click(cx, "pr-role-correctness");
    click(cx, "pr-model-pick-docs");
    assert_eq!(service.borrow().asked, 1);
}

#[gpui_kit::test]
fn the_list_is_searched_and_chosen_as_the_profiles_menu(cx: &mut TestAppContext) {
    let service = serve_review(|_| {});
    let (view, cx) = page(cx);
    click(cx, "pr-role-correctness");
    click(cx, "pr-model-pick-correctness");
    shown(
        cx,
        &[
            "pr-model-row-anthropic/claude-opus",
            "pr-model-row-anthropic/claude-sonnet",
            "pr-model-row-openai-codex/gpt-codex",
            "pr-model-row-custom",
        ],
    );
    // Esc closes it and changes nothing.
    press(cx, "down escape");
    hidden(cx, &["pr-model-row-custom"]);
    assert_eq!(
        field(&view, cx, "correctness-model"),
        "anthropic/claude-sonnet"
    );
    // ↑ from the current model, then Enter.
    click(cx, "pr-model-pick-correctness");
    press(cx, "up enter");
    assert_eq!(
        field(&view, cx, "correctness-model"),
        "anthropic/claude-opus"
    );
    assert_eq!(field(&view, cx, "correctness-effort"), "high");
    hidden(cx, &["pr-model-row-custom"]);
    click(cx, "pr-model-pick-correctness");
    cx.simulate_input("codex");
    settle(cx);
    hidden(cx, &["pr-model-row-anthropic/claude-opus"]);
    press(cx, "enter");
    // It does not take "high": the nearest lower one is chosen, and seen.
    assert_eq!(field(&view, cx, "correctness-effort"), "medium");
    assert_eq!(aria(cx, "pr-effort-correctness-medium")["toggled"], "True");
    assert_eq!(name(cx, "pr-model-pick-correctness"), "GPT Codex");
    let chosen = json!([{"key":"correctness","model":"openai-codex/gpt-codex","effort":"medium"}]);
    assert_eq!(previewed(&service), chosen);
    decide(cx, "review.launch");
    assert_eq!(launched(&service)["reviewers"], chosen);
}

#[gpui_kit::test]
fn a_listed_model_offers_its_efforts_and_a_typed_one_all(cx: &mut TestAppContext) {
    let service = serve_review(|_| {});
    let (view, cx) = page(cx);
    click(cx, "pr-role-docs");
    shown(cx, &["pr-effort-docs-off", "pr-effort-docs-high"]);
    hidden(cx, &["pr-effort-docs-xhigh", "pr-effort-docs-max"]);
    click(cx, "pr-model-pick-docs");
    click(cx, "pr-model-row-custom");
    // The cursor is in the field.
    cx.simulate_input("z");
    settle(cx);
    assert!(field(&view, cx, "docs-model").contains('z'));
    shown(
        cx,
        &[
            "pr-docs-model-field",
            "pr-effort-docs-xhigh",
            "pr-effort-docs-max",
        ],
    );
    click(cx, "pr-docs-model-field");
    press(
        cx,
        if cfg!(target_os = "macos") {
            "cmd-a"
        } else {
            "ctrl-a"
        },
    );
    cx.simulate_input("local/llama");
    settle(cx);
    assert_eq!(name(cx, "pr-model-pick-docs"), "llama");
    click(cx, "pr-effort-docs-max");
    decide(cx, "review.launch");
    assert_eq!(
        launched(&service)["reviewers"],
        json!([{"key":"docs","model":"local/llama","effort":"max"}])
    );
}

#[gpui_kit::test]
fn one_model_for_all_sets_the_ticked_reviewers_only(cx: &mut TestAppContext) {
    let service = serve_review(|_| {});
    let (view, cx) = page(cx);
    shown(cx, &["pr-model-all-disabled"]);
    hidden(cx, &["pr-model-all"]);
    click(cx, "pr-role-correctness");
    click(cx, "pr-model-all");
    click(cx, "pr-model-row-openai-codex/gpt-codex");
    let codex = json!({"key":"correctness","model":"openai-codex/gpt-codex","effort":"medium"});
    assert_eq!(previewed(&service), json!([codex]));
    assert_eq!(field(&view, cx, "docs-model"), "anthropic/claude-sonnet");
    assert_eq!(field(&view, cx, "docs-effort"), "medium");
    // A typed one too.
    click(cx, "pr-role-docs");
    click(cx, "pr-model-all");
    click(cx, "pr-model-row-custom");
    click(cx, "pr-all-model-field");
    cx.simulate_input("local/llama");
    settle(cx);
    click(cx, "pr-all-model-use");
    hidden(cx, &["pr-all-model-field"]);
    assert_eq!(
        previewed(&service),
        json!([
            {"key":"correctness","model":"local/llama","effort":"medium"},
            {"key":"docs","model":"local/llama","effort":"medium"}
        ])
    );
}

#[gpui_kit::test]
fn the_menu_says_the_list_is_loading(cx: &mut TestAppContext) {
    serve_review(|_| {});
    let (view, cx) = page(cx);
    // Drawn before the answer: nothing runs the background read yet.
    cx.update(|window, cx| {
        view.update(cx, |v, cx| {
            v.pr.selected.insert("docs".into());
            cx.notify();
        });
        _ = window.draw(cx);
        view.update(cx, |v, cx| v.open_models(Some("docs".into()), window, cx));
        _ = window.draw(cx);
    });
    assert!(cx.debug_bounds("pr-model-loading").is_some());
    assert!(cx.debug_bounds("pr-model-row-custom").is_some());
    settle(cx);
    hidden(cx, &["pr-model-loading"]);
    shown(cx, &["pr-model-row-anthropic/claude-sonnet"]);
}

#[cfg(unix)]
#[gpui_kit::test]
fn an_engine_without_the_list_keeps_the_typed_field_and_says_why(cx: &mut TestAppContext) {
    for (refusal, said) in [
        (
            "unknown method",
            "This engine cannot list models. Type the model instead.",
        ),
        (
            "No provider is signed in.",
            "The model list could not be read: No provider is signed in. Type the model instead.",
        ),
    ] {
        let service = serve_review(|s| s.models = Err(refusal.into()));
        let (_, cx) = page(cx);
        click(cx, "pr-role-docs");
        shown(cx, &["pr-docs-model-field", "pr-effort-docs-max"]);
        hidden(
            cx,
            &[
                "pr-model-pick-docs",
                "pr-model-all",
                "pr-model-all-disabled",
            ],
        );
        says(cx, said);
        click(cx, "pr-role-correctness");
        assert_eq!(service.borrow().asked, 1);
        decide(cx, "review.launch");
        assert_eq!(
            launched(&service)["reviewers"],
            json!([reviewer("correctness", "high"), reviewer("docs", "medium")])
        );
    }
}

#[cfg(unix)]
#[gpui_kit::test]
fn the_models_are_those_of_the_runs_machine(cx: &mut TestAppContext) {
    let here = serve_review(|_| {});
    let mut away = fake(local_review("choose"));
    away.models = Ok(
        json!({"models":[{"model":"anthropic/claude-sonnet","provider":"anthropic",
        "name":"Sonnet on zeno","efforts":["medium"]}]}),
    );
    let away = Rc::new(RefCell::new(away));
    let shared = away.clone();
    fake::set_at("me@zeno", move |method, params| {
        answer(&mut shared.borrow_mut(), method, params)
    });
    cx.update(gpui_kit::init);
    let (_, cx) = cx.add_window_view(|window, cx| {
        WorkflowsView::session(
            crate::features::workflows::Host::machine("ssh://me@zeno"),
            "/w".into(),
            Some("a".into()),
            false,
            window,
            cx,
        )
    });
    cx.simulate_resize(size(px(1200.), px(3000.)));
    settle(cx);
    click(cx, "pr-role-docs");
    assert_eq!(name(cx, "pr-model-pick-docs"), "Sonnet on zeno");
    assert_eq!((away.borrow().asked, here.borrow().asked), (1, 0));
}

#[gpui_kit::test]
fn what_the_chat_ticks_keeps_models_and_kinds(cx: &mut TestAppContext) {
    let service = serve_review(|_| {});
    let (view, cx) = page(cx);
    click(cx, "pr-role-docs");
    click(cx, "pr-kind-docs-tests");
    click(cx, "pr-model-pick-docs");
    click(cx, "pr-model-row-anthropic/claude-opus");
    view.update(cx, |v, cx| {
        v.pr.tick_only(&["docs".into(), "correctness".into()], cx);
        cx.notify();
    });
    settle(cx);
    assert_eq!(
        previewed(&service),
        json!([
            reviewer("correctness", "high"),
            {"key":"docs","model":"anthropic/claude-opus","effort":"medium","kinds":["production"]}
        ])
    );
}

#[gpui_kit::test]
fn a_list_is_asked_when_opened_with_no_name_to_show(cx: &mut TestAppContext) {
    let service = serve_review(|s| {
        s.catalog["reviewers"][1]
            .as_object_mut()
            .unwrap()
            .remove("model");
    });
    let (_, cx) = page(cx);
    click(cx, "pr-role-docs");
    assert_eq!(name(cx, "pr-model-pick-docs"), "Choose a model");
    assert_eq!(service.borrow().asked, 0);
    click(cx, "pr-model-pick-docs");
    assert_eq!(service.borrow().asked, 1);
    shown(cx, &["pr-model-row-anthropic/claude-opus"]);
}

#[gpui_kit::test]
fn the_model_is_chosen_by_keyboard_alone(cx: &mut TestAppContext) {
    let service = serve_review(|_| {});
    let (view, mut cx) = keyboard_page(cx);
    let cx = &mut cx;
    click(cx, "pr-role-docs");
    click(cx, "pr-kind-docs-tests");
    click(cx, "pr-kind-docs-tests");
    // From the last box back to the model, open, the one before, choose.
    press(cx, "shift-tab shift-tab enter");
    shown(cx, &["pr-model-row-anthropic/claude-opus"]);
    press(cx, "up enter");
    hidden(cx, &["pr-model-row-anthropic/claude-opus"]);
    assert_eq!(field(&view, cx, "docs-model"), "anthropic/claude-opus");
    assert_eq!(previewed(&service)[0]["model"], "anthropic/claude-opus");
    // And one typed for all, sent with Enter: ↑ from the first is the last.
    click(cx, "pr-model-all");
    press(cx, "up enter");
    hidden(cx, &["pr-model-row-custom"]);
    cx.simulate_input("local/llama");
    press(cx, "enter");
    hidden(cx, &["pr-all-model-field"]);
    assert_eq!(previewed(&service)[0]["model"], "local/llama");
}

#[gpui_kit::test]
fn long_names_and_paths_stay_inside_a_narrow_pane(cx: &mut TestAppContext) {
    let long = "a-very-long-name-".repeat(12);
    let model = format!("anthropic/{long}");
    serve_review(|s| {
        s.catalog["reviewers"][1]["model"] = json!(model);
        s.catalog["files"][3]["path"] = json!(format!("tests/{long}.rs"));
        s.plan = json!({"turns":1,"maxFollowing":6,"idle":["docs"],"sections":[
            {"index":1,"lines":3,"kinds":["tests"],"files":[{"path":format!("tests/{long}.rs")}]}]});
        s.models = Ok(json!({"models":[{"model":model,"provider":"anthropic",
            "name":long,"efforts":["low","medium"]}]}));
    });
    let (_, cx) = page(cx);
    cx.update(|window, _| window.set_rem_size(px(24.)));
    cx.simulate_resize(size(px(420.), px(6000.)));
    settle(cx);
    click(cx, "pr-role-docs");
    let inside = |cx: &mut VisualTestContext, id: &'static str| {
        let at = cx
            .debug_bounds(id)
            .unwrap_or_else(|| panic!("missing {id}"));
        assert!(
            at.left() >= px(0.) && at.right() <= px(420.),
            "{id}: {at:?}"
        );
    };
    for id in [
        "pr-in-scope",
        "pr-idle-docs",
        "pr-model-pick-docs",
        "pr-file-3-card",
    ] {
        inside(cx, id);
    }
    click(cx, "pr-model-pick-docs");
    inside(cx, "pr-model-row-custom");
}

/// The Workflows screen's own page, which has rows in place of cards.
#[gpui_kit::test]
fn the_screen_has_the_same_boxes_and_models(cx: &mut TestAppContext) {
    let service = serve_review(|s| {
        s.plan = json!({"turns":1,"maxFollowing":6,"sections":[],"idle":[]});
    });
    cx.update(gpui_kit::init);
    let (view, cx) = cx.add_window_view(|window, cx| {
        let mut v = WorkflowsView::new("/w".into(), window, cx);
        v._poll = Task::ready(());
        v
    });
    cx.simulate_resize(size(px(900.), px(3200.)));
    view.update(cx, |v, cx| v.refresh(cx));
    settle(cx);
    shown(cx, &["pr-in-scope", "pr-model-all-disabled"]);
    says(cx, "tests/a.rs · Tests");
    click(cx, "pr-role-docs");
    click(cx, "pr-kind-docs-tests");
    click(cx, "pr-model-all");
    click(cx, "pr-model-row-anthropic/claude-opus");
    assert_eq!(
        previewed(&service),
        json!([{"key":"docs","model":"anthropic/claude-opus","effort":"medium",
            "kinds":["production"]}])
    );
}
