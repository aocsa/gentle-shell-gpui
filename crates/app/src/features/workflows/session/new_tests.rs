//! The page of a new workflow: one card for each workflow, what will happen,
//! the goal, the folder and Start.
use super::*;
use crate::features::workflows::session::Prefill;
use crate::platform::workflows::fake as service;
use gpui_kit::{AppContext as _, Bounds, Focusable as _, KeyUpEvent, Keystroke, Pixels};

type Sent = Rc<RefCell<Vec<(String, Value)>>>;

// Local forms require an absolute path on the machine running the test.
// The SSH fixtures below always use the remote machine's Unix paths.
const PROJECT: &str = if cfg!(windows) {
    r"C:\code\sirius"
} else {
    "/code/sirius"
};
const OTHER: &str = if cfg!(windows) {
    r"C:\code\other"
} else {
    "/code/other"
};
const PROJECT_TRAILING: &str = if cfg!(windows) {
    r"C:\code\sirius\"
} else {
    "/code/sirius/"
};

const SLUGS: [&str; 9] = [
    "standard",
    "optimization",
    "planning",
    "implementation",
    "local-review",
    "pr-review",
    "push-pr",
    "benchmark-optimization",
    "mine",
];

fn steps(ids: &[(&str, &str)]) -> Vec<Value> {
    let mut nodes: Vec<Value> = ids
        .iter()
        .enumerate()
        .map(|(i, (id, kind))| {
            let next = ids.get(i + 1).map_or("end", |(id, _)| id);
            let route = match *kind {
                "approval" => "approved",
                "review-gate" => "launch",
                "items" => "confirmed",
                _ => "success",
            };
            json!({"id":id,"type":kind,"next":{route:next}})
        })
        .collect();
    nodes.push(json!({"id":"end","type":"terminal"}));
    nodes
}

fn workflow(slug: &str) -> Value {
    let agent = |ids: &[&'static str]| ids.iter().map(|id| (*id, "agent")).collect::<Vec<_>>();
    let (path, extra): (Vec<(&str, &str)>, Value) = match slug {
        "standard" => (
            agent(&["plan", "approve", "implement", "review"]),
            json!({}),
        ),
        "optimization" => (
            agent(&["baseline", "optimize", "approve", "review"]),
            json!({}),
        ),
        "planning" => (
            agent(&[
                "clarify",
                "topics-confirm",
                "research",
                "architect",
                "design",
                "diagram-second-pass",
                "proposal",
                "accept",
            ]),
            json!({"planning":true,"repository":"read"}),
        ),
        "implementation" => (
            vec![("implement", "implementation")],
            json!({"implementation":true,"repository":"read"}),
        ),
        "benchmark-optimization" => (
            vec![("optimize", "optimization")],
            json!({"optimization":true,"repository":"read"}),
        ),
        "local-review" => (
            agent(&[
                "choose",
                "reviewers",
                "consolidate",
                "critique",
                "defend",
                "critic-round",
                "defend-2",
                "critic-round-2",
                "review",
            ]),
            json!({"review":true,"repository":"read"}),
        ),
        "pr-review" => (
            agent(&[
                "pull-request",
                "choose",
                "reviewers",
                "consolidate",
                "critique",
                "defend",
                "critic-round",
                "defend-2",
                "critic-round-2",
                "review",
            ]),
            json!({"review":true,"repository":"pull-request"}),
        ),
        "push-pr" => (
            agent(&["pr-rounds", "prepare", "review", "open-pr", "publish"]),
            json!({"repository":true}),
        ),
        _ => (
            vec![("think", "agent"), ("sign-off", "approval")],
            json!({"name":"House rules"}),
        ),
    };
    let mut template = json!({"entry":path[0].0,"limits":{"maxAttemptsPerNode":1},
        "nodes":steps(&path)});
    template
        .as_object_mut()
        .unwrap()
        .extend(extra.as_object().unwrap().clone());
    template
}

/// A service that offers every workflow of `catalog` as (slug, version), and
/// records what it is asked to create.
fn offering(catalog: Vec<(&'static str, u64)>) -> Sent {
    let sent = Sent::default();
    service::set(scripted(catalog, sent.clone()));
    sent
}

fn scripted(
    catalog: Vec<(&'static str, u64)>,
    seen: Sent,
) -> impl FnMut(&str, &Value) -> Result<Value, Error> {
    move |method, params| {
        if params["key"].is_string() {
            let mut params = params.clone();
            params.as_object_mut().unwrap().remove("key");
            seen.borrow_mut().push((method.into(), params));
            return Err(Error::Invalid);
        }
        Ok(match method {
            "templates.catalog" => Value::from(
                catalog
                    .iter()
                    .map(|(slug, version)| {
                        let builtin = *version == 1 && *slug == "standard";
                        json!({"slug":slug,"version":version,"builtin":builtin})
                    })
                    .collect::<Vec<_>>(),
            ),
            "templates.get" => workflow(params["slug"].as_str().unwrap()),
            "runs.list" => json!([]),
            "implementation.diff" if params["id"].is_null() => json!({}),
            _ => return Err(Error::Invalid),
        })
    }
}

fn all() -> Vec<(&'static str, u64)> {
    SLUGS.iter().map(|slug| (*slug, 1)).collect()
}

fn pane(
    cx: &mut TestAppContext,
    width: f32,
    height: f32,
) -> (Entity<WorkflowsView>, &mut VisualTestContext) {
    cx.update(gpui_kit::init);
    let (view, cx) = cx.add_window_view(|window, cx| {
        let host = crate::features::workflows::Host::local();
        WorkflowsView::session(host, PROJECT.into(), None, false, window, cx)
    });
    cx.simulate_resize(size(px(width), px(height)));
    settle(cx);
    settle(cx);
    (view, cx)
}

fn page(cx: &mut TestAppContext) -> (Entity<WorkflowsView>, &mut VisualTestContext) {
    pane(cx, 700., 1800.)
}

fn at(cx: &mut VisualTestContext, id: &'static str) -> Bounds<Pixels> {
    cx.debug_bounds(id)
        .unwrap_or_else(|| panic!("{id} is not shown"))
}

/// The accessibility node of the element `id`: its role, name and state.
fn aria(cx: &mut VisualTestContext, id: &str) -> Value {
    cx.simulate_accessibility_activation();
    cx.update(|window, _| window.refresh());
    settle(cx);
    let tree: Value = cx
        .update(|window, _| window.debug_a11y_tree_json())
        .and_then(|json| serde_json::from_str(&json).ok())
        .expect("an accessibility tree");
    let element = format!("Name(\"{id}\")");
    tree["nodes"]
        .as_object()
        .and_then(|nodes| nodes.values().find(|node| node["element_id"] == *element))
        .map(|node| node["aria"].clone())
        .unwrap_or_else(|| panic!("no node for {id}"))
}

fn name(cx: &mut VisualTestContext, id: &str) -> String {
    aria(cx, id)["label"].as_str().unwrap_or_default().into()
}

fn goal(view: &Entity<WorkflowsView>, cx: &mut VisualTestContext) -> (String, String) {
    view.read_with(cx, |v, cx| {
        let goal = v.goal.read(cx);
        (
            goal.value().to_string(),
            goal.presentation().placeholder().to_string(),
        )
    })
}

fn write(view: &Entity<WorkflowsView>, cx: &mut VisualTestContext, words: &'static str) {
    cx.update(|window, cx| {
        view.update(cx, |v, cx| {
            v.goal.update(cx, |s, cx| s.set_value(words, window, cx));
        })
    });
    settle(cx);
}

/// Puts `path` in the folder field, opening it first where that is offered.
fn folder(view: &Entity<WorkflowsView>, cx: &mut VisualTestContext, path: &'static str) {
    if cx.debug_bounds("workflow-folder-change").is_some()
        && cx.debug_bounds("workflow-repository").is_none()
    {
        click(cx, "workflow-folder-change");
    }
    cx.update(|window, cx| {
        view.update(cx, |v, cx| {
            v.folder.update(cx, |s, cx| s.set_value(path, window, cx));
        })
    });
    settle(cx);
}

fn choose(cx: &mut VisualTestContext, id: &'static str) {
    click(cx, id);
    settle(cx);
}

/// Each key down and up: a control is pressed when its key is let go.
fn press(cx: &mut VisualTestContext, keys: &'static str) {
    for key in keys.split(' ') {
        cx.simulate_keystrokes(key);
        cx.simulate_event(KeyUpEvent {
            keystroke: Keystroke::parse(key).unwrap(),
        });
        settle(cx);
    }
}

const MAIN: [&str; 7] = [
    "template-planning",
    "template-implementation",
    "template-local-review",
    "template-pr-review",
    "template-push-pr",
    "template-benchmark-optimization",
    "template-mine",
];
const TEXT: [&str; 2] = ["template-standard", "template-optimization"];

/// D7.1
#[gpui_kit::test]
fn each_workflow_is_a_card_with_its_name_and_what_comes_out(cx: &mut TestAppContext) {
    offering(all());
    let (_, cx) = page(cx);
    shown(cx, &["workflow-question", "workflow-text-only"]);
    let names = [
        "Plan a change",
        "Build a change",
        "Review my branch",
        "Review a pull request",
        "Push and open a pull request",
        "Make it faster",
        "House rules",
        "Draft and review a text",
        "Improve a text",
    ];
    for (id, expected) in MAIN.iter().chain(&TEXT).zip(names) {
        assert_eq!(name(cx, id), expected);
        assert_eq!(aria(cx, id)["role"], "RadioButton", "{id}");
    }
    let about = aria(cx, "template-planning")["description"].clone();
    assert_eq!(about, "A written proposal you accept");
    // Reading order, the text ones after the rest.
    let order: Vec<_> = MAIN
        .iter()
        .chain(&TEXT)
        .map(|id| {
            let origin = at(cx, id).origin;
            (origin.y.as_f32() as i32, origin.x.as_f32() as i32)
        })
        .collect();
    assert!(order.is_sorted(), "{order:?}");
    assert!(at(cx, "workflow-text-only").top() > at(cx, "template-mine").bottom());
    // No version while each is there once.
    hidden(cx, &["workflow-version-planning-1"]);
}

/// D7.1: an older service, or a model not asked yet, offers its own graphs.
#[gpui_kit::test]
fn the_built_in_graphs_are_cards_too(cx: &mut TestAppContext) {
    offering(vec![("standard", 1)]);
    let (_, cx) = page(cx);
    assert_eq!(name(cx, "workflow-implementation"), "Build a change");
    choose(cx, "workflow-implementation");
    shown(cx, &["workflow-picked-implementation", "impl-form"]);
    hidden(cx, &["template-picked-standard"]);
}

/// D7.1
#[gpui_kit::test]
fn a_workflow_there_twice_shows_its_versions_and_changed_steps_their_own_name(
    cx: &mut TestAppContext,
) {
    offering(vec![
        ("planning", 1),
        ("standard", 2),
        ("standard", 3),
        ("push-pr", 2),
    ]);
    let (_, cx) = page(cx);
    shown(
        cx,
        &["workflow-version-standard-2", "workflow-version-standard-3"],
    );
    hidden(
        cx,
        &["workflow-version-planning-1", "workflow-version-push-pr-2"],
    );
}

/// D7.2
#[gpui_kit::test]
fn choosing_marks_the_card_and_keeps_the_goal_and_folder(cx: &mut TestAppContext) {
    offering(all());
    let (view, cx) = page(cx);
    choose(cx, "template-planning");
    write(&view, cx, "Retry the uploads");
    folder(&view, cx, OTHER);
    for (card, mark) in [
        ("template-local-review", "template-picked-local-review"),
        ("template-implementation", "template-picked-implementation"),
        (
            "template-benchmark-optimization",
            "template-picked-benchmark-optimization",
        ),
        ("template-push-pr", "template-picked-push-pr"),
    ] {
        choose(cx, card);
        shown(cx, &[mark]);
        hidden(cx, &["template-picked-planning"]);
        assert_eq!(aria(cx, card)["toggled"], "True", "{card}");
        assert_eq!(goal(&view, cx).0, "Retry the uploads", "{card}");
        let typed = view.read_with(cx, |v, cx| v.folder.read(cx).value().to_string());
        assert_eq!(typed, OTHER, "{card}");
    }
}

/// D7.3
#[gpui_kit::test]
fn under_the_cards_the_steps_say_which_wait_for_you(cx: &mut TestAppContext) {
    offering(all());
    let (_, cx) = page(cx);
    choose(cx, "template-planning");
    shown(cx, &["workflow-happens"]);
    assert_eq!(name(cx, "workflow-step-0"), "Questions · you");
    assert_eq!(name(cx, "workflow-step-2"), "Research");
    assert_eq!(name(cx, "workflow-step-7"), "Accept · you");
    assert!(cx.debug_bounds("workflow-step-8").is_none());
    assert!(at(cx, "workflow-happens").top() > at(cx, "template-optimization").bottom());
    // A workflow the app does not know shows its own steps.
    choose(cx, "template-mine");
    assert_eq!(name(cx, "workflow-step-0"), "Think");
    assert_eq!(name(cx, "workflow-step-1"), "Sign off · you");
    assert!(cx.debug_bounds("workflow-step-2").is_none());
}

/// D7.3, D7.6: the chips wrap and are never clipped.
#[gpui_kit::test]
fn the_steps_and_cards_fit_a_narrow_pane_in_one_column(cx: &mut TestAppContext) {
    offering(all());
    let (_, cx) = pane(cx, 420., 900.);
    choose(cx, "template-planning");
    let cards: Vec<_> = MAIN.iter().chain(&TEXT).map(|id| at(cx, id)).collect();
    assert!(cards.windows(2).all(|two| two[1].top() >= two[0].bottom()));
    assert!(cards.iter().all(|card| card.left() == cards[0].left()));
    assert!(cards.iter().all(|card| card.right() <= px(420.)));
    for step in ["workflow-step-0", "workflow-step-5", "workflow-step-7"] {
        assert!(at(cx, step).right() <= px(420.), "{step}");
    }
}

/// D7.6: the Workflows screen shows the same cards, and fits them too.
#[gpui_kit::test]
fn the_workflows_screen_fits_its_cards_in_a_narrow_window(cx: &mut TestAppContext) {
    offering(all());
    cx.update(gpui_kit::init);
    let (_, cx) = cx.add_window_view(|window, cx| WorkflowsView::new(PROJECT.into(), window, cx));
    cx.simulate_resize(size(px(420.), px(1800.)));
    settle(cx);
    let cards: Vec<_> = MAIN.iter().map(|id| at(cx, id)).collect();
    assert!(cards.iter().all(|card| card.left() == cards[0].left()));
}

/// D7.6: the pane of an 1100 by 860 window.
#[gpui_kit::test]
fn six_workflows_take_two_rows_and_the_goal_needs_no_scrolling(cx: &mut TestAppContext) {
    offering(SLUGS[..8].iter().map(|slug| (*slug, 1)).collect());
    let (_, cx) = pane(cx, 690., 780.);
    choose(cx, "template-planning");
    let mut rows: Vec<_> = MAIN[..6]
        .iter()
        .map(|id| at(cx, id).top().as_f32() as i32)
        .collect();
    rows.dedup();
    assert!(rows.len() <= 2, "{rows:?}");
    assert!(at(cx, "workflow-goal").bottom() <= px(780.));
}

/// The goal's box holds its text, as the chat's input does: it grows with it,
/// scrolls once it is tall, and is small again when the text is gone.
#[gpui_kit::test]
fn the_goals_box_grows_with_its_text(cx: &mut TestAppContext) {
    offering(all());
    let (view, cx) = pane(cx, 690., 2400.);
    let write = |cx: &mut VisualTestContext, words: &str| {
        cx.update(|window, cx| {
            let goal = view.read(cx).goal.clone();
            goal.update(cx, |goal, cx| goal.set_value(words.to_owned(), window, cx));
        });
        settle(cx);
        settle(cx);
        at(cx, "workflow-goal")
    };
    let lines = |n: usize| vec!["one line"; n].join("\n");
    for card in [
        "template-planning",
        "template-implementation",
        "template-optimization",
        "template-benchmark-optimization",
    ] {
        choose(cx, card);
        let empty = write(cx, "").size.height;
        let row = write(cx, &lines(6)).size.height - write(cx, &lines(5)).size.height;
        assert!(row > px(10.), "{card}: {row:?}");
        // Words that wrap count as the lines they take.
        let long = write(cx, &"Say what should be different, and why. ".repeat(12));
        assert!(long.size.height >= empty + row * 2., "{card}: {long:?}");
        let ten = write(cx, &lines(10));
        assert!(ten.size.height >= row * 10., "{card}: {ten:?}");
        assert_eq!(write(cx, &lines(40)).size.height, ten.size.height, "{card}");
        // What follows moves down with it, and Start stays in sight.
        assert!(at(cx, "workflow-start-row").top() >= ten.bottom(), "{card}");
        assert_eq!(write(cx, "").size.height, empty, "{card}");
    }
    // A link needs a small box, which holds a long one all the same.
    let words = at(cx, "workflow-goal").size.height;
    choose(cx, "template-pr-review");
    let link = write(cx, "").size.height;
    assert!(link < words, "{link:?}");
    assert!(
        write(cx, &"https://github.com/a/b/pull/1 ".repeat(12))
            .size
            .height
            > link
    );
    // Back on a card that takes words, what was written still shows whole.
    choose(cx, "template-planning");
    assert!(at(cx, "workflow-goal").size.height > words);
}

/// D7.4
#[gpui_kit::test]
fn the_goal_comes_first_then_the_folder_then_what_the_workflow_needs(cx: &mut TestAppContext) {
    offering(all());
    let (view, cx) = page(cx);
    for (card, example) in [
        (
            "template-planning",
            "Add retries with backoff to the HTTP client",
        ),
        (
            "template-implementation",
            "Add a --json flag to the report command",
        ),
        (
            "template-local-review",
            "Check the new retry logic for races",
        ),
        ("template-pr-review", "octo/demo#42"),
        (
            "template-push-pr",
            "Open a PR for the retry changes, mention the new flag",
        ),
        (
            "template-benchmark-optimization",
            "Make parsing large CSV files faster",
        ),
        ("template-standard", "Release notes for version 2.0"),
        (
            "template-optimization",
            "Shorten this error message and keep the next step",
        ),
        ("template-mine", "Say what you want done"),
    ] {
        choose(cx, card);
        assert_eq!(goal(&view, cx).1, example, "{card}");
    }
    choose(cx, "template-implementation");
    // One quiet row: a session of this folder offers no other one.
    hidden(cx, &["workflow-repository", "workflow-folder-change"]);
    let order = [
        "workflow-goal",
        "workflow-folder",
        "impl-checks",
        "workflow-start-row",
    ];
    let tops: Vec<_> = order.iter().map(|id| at(cx, id).top()).collect();
    assert!(tops.is_sorted(), "{tops:?}");
    shown(cx, &["workflow-folder-name", "workflow-folder-path"]);
    folder(&view, cx, OTHER);
    hidden(cx, &["workflow-repository"]);
    // The field and its picker come with "Change".
    click(cx, "workflow-folder-change");
    shown(cx, &["workflow-repository", "workflow-pick"]);
    // A folder that cannot be used is shown in its field.
    folder(&view, cx, "relative");
    click(cx, "workflow-folder-change");
    shown(cx, &["workflow-repository", "start-disabled"]);
}

/// D7.5
#[gpui_kit::test]
fn start_says_one_true_sentence_and_the_rest_quietly(cx: &mut TestAppContext) {
    offering(all());
    let (_, cx) = page(cx);
    let notes = [
        "note-runs",
        "note-creates",
        "note-agents",
        "note-readsPull",
        "note-committed",
        "note-nothingPosted",
        "note-lastCommit",
        "note-noBuild",
        "note-textOnly",
        "note-private",
        "note-measures",
    ];
    for (card, said) in [
        ("template-planning", &["note-runs", "note-noBuild"][..]),
        ("template-implementation", &["note-agents", "note-private"]),
        (
            "template-local-review",
            &["note-nothingPosted", "note-committed"],
        ),
        ("template-pr-review", &["note-readsPull"]),
        ("template-push-pr", &["note-runs", "note-lastCommit"]),
        (
            "template-benchmark-optimization",
            &["note-agents", "note-measures"],
        ),
        ("template-standard", &["note-runs", "note-textOnly"]),
    ] {
        choose(cx, card);
        shown(cx, said);
        let unsaid: Vec<_> = notes.into_iter().filter(|n| !said.contains(n)).collect();
        hidden(cx, &unsaid);
    }
    choose(cx, "template-implementation");
    shown(cx, &["impl-access"]);
}

/// The same choices send the same request as before.
#[gpui_kit::test]
fn a_card_and_a_typed_folder_create_the_same_run(cx: &mut TestAppContext) {
    let sent = offering(all());
    let (view, cx) = page(cx);
    choose(cx, "template-planning");
    write(&view, cx, "Retry the uploads");
    folder(&view, cx, PROJECT_TRAILING);
    choose(cx, "template-push-pr");
    choose(cx, "template-planning");
    click(cx, "start-ready");
    settle(cx);
    assert_eq!(
        *sent.borrow(),
        [(
            "runs.create".to_string(),
            json!({"template":"planning","version":1,"repository":PROJECT_TRAILING,
                "goal":"Retry the uploads"})
        )]
    );
}

/// The goal has the keyboard as soon as the tab opens, and Tab reaches the
/// cards, which Space and Enter choose.
#[gpui_kit::test]
fn the_keyboard_writes_the_goal_and_chooses_a_card(cx: &mut TestAppContext) {
    offering(all());
    // In a window of the kit, where Tab walks the controls.
    cx.update(gpui_kit::init);
    let built = Rc::new(RefCell::new(None));
    let slot = built.clone();
    let opening = cx.update(|cx| {
        gpui_kit::open_window(gpui_kit::WindowOptions::default(), cx, move |window, cx| {
            let view = cx.new(|cx| {
                let host = crate::features::workflows::Host::local();
                WorkflowsView::session(host, PROJECT.into(), None, false, window, cx)
            });
            *slot.borrow_mut() = Some(view.clone());
            view
        })
    });
    let (handle, _) = cx.foreground_executor().block_test(opening).unwrap();
    let view: Entity<WorkflowsView> = built.borrow().clone().unwrap();
    let mut cx = VisualTestContext::from_window(handle, cx);
    let cx = &mut cx;
    cx.simulate_resize(size(px(700.), px(1800.)));
    settle(cx);
    settle(cx);
    // As the workspace opens a tab.
    cx.update(|window, cx| view.focus_handle(cx).focus(window, cx));
    settle(cx);
    let typing = |cx: &mut VisualTestContext| {
        cx.update(|window, cx| {
            let goal = view.read(cx).goal.clone();
            goal.focus_handle(cx).is_focused(window)
        })
    };
    assert!(typing(cx));
    // Backwards from the goal: the last card is just before it.
    press(cx, "shift-tab space");
    shown(cx, &["template-picked-optimization"]);
    // Choosing leaves the keyboard in the goal.
    assert!(typing(cx));
    press(cx, "shift-tab shift-tab enter");
    shown(cx, &["template-picked-standard"]);
    assert_eq!(goal(&view, cx).0, "");
}

/// D7.7: what the machine offered last is drawn before it answers again.
#[gpui_kit::test]
fn a_new_tab_shows_the_cards_before_the_machine_answers(cx: &mut TestAppContext) {
    service::set_at("me@zeno", scripted(all(), Sent::default()));
    cx.update(gpui_kit::init);
    let zeno = |window: &mut gpui_kit::Window, cx: &mut gpui_kit::Context<WorkflowsView>| {
        let host = crate::features::workflows::Host::machine("ssh://me@zeno");
        WorkflowsView::session(host, "/srv/sirius".into(), None, false, window, cx)
    };
    let (_, first) = cx.add_window_view(zeno);
    first.simulate_resize(size(px(700.), px(1800.)));
    settle(first);
    shown(first, &["template-planning"]);
    service::set_at("me@zeno", |_, _| Err(Error::Invalid));
    let (_, cx) = cx.add_window_view(zeno);
    cx.simulate_resize(size(px(700.), px(1800.)));
    cx.update(|window, cx| {
        _ = window.draw(cx);
    });
    shown(
        cx,
        &[
            "workflow-question",
            "template-planning",
            "template-mine",
            "workflow-goal",
        ],
    );
}

/// A service with one finished Planning run, "Retries", which `lists` says is
/// among its runs or not; `reads` records what it is asked.
fn planned(catalog: &'static [&'static str], lists: bool) -> (Sent, Rc<RefCell<Vec<String>>>) {
    let sent = Sent::default();
    let reads = Rc::new(RefCell::new(Vec::new()));
    let (seen, asked) = (sent.clone(), reads.clone());
    service::set(move |method, params| {
        if params["key"].is_string() {
            let mut params = params.clone();
            params.as_object_mut().unwrap().remove("key");
            seen.borrow_mut().push((method.into(), params));
            return Err(Error::Invalid);
        }
        asked.borrow_mut().push(method.into());
        Ok(match method {
            "templates.catalog" => Value::from(
                catalog
                    .iter()
                    .map(|slug| json!({"slug":slug,"version":1,"builtin":*slug == "standard"}))
                    .collect::<Vec<_>>(),
            ),
            "templates.get" => workflow(params["slug"].as_str().unwrap()),
            "runs.list" if lists => json!([{"id":"p1","goal":"# Retries","status":"completed"}]),
            "runs.list" => json!([]),
            "runs.get" => json!({"id":"p1","seq":9,"attempts":{},"artifacts":{},
                "structured":{"proposal":{}},
                "run":{"goal":"# Retries","node":"done","status":"completed",
                    "template":workflow("planning")}}),
            "implementation.diff" if params["id"].is_null() => json!({}),
            _ => return Err(Error::Invalid),
        })
    });
    (sent, reads)
}

/// Writes a check, without which nothing is built.
fn check(view: &Entity<WorkflowsView>, cx: &mut VisualTestContext) {
    cx.update(|window, cx| {
        view.update(cx, |v, cx| {
            let checks = v.implementation.form.as_ref().unwrap().checks.clone();
            checks.update(cx, |s, cx| s.set_value("make test", window, cx));
        })
    });
    settle(cx);
}

#[gpui_kit::test]
fn build_chosen_by_hand_lists_the_finished_plans(cx: &mut TestAppContext) {
    for (catalog, card) in [
        (&["standard"][..], "workflow-implementation"),
        (
            &["standard", "implementation"][..],
            "template-implementation",
        ),
    ] {
        planned(catalog, true);
        let (_, cx) = page(cx);
        choose(cx, card);
        shown(cx, &["impl-plan-chosen-none", "impl-plan-0"]);
        assert_eq!(name(cx, "impl-plan-0"), "Retries", "{card}");
        // What is built is decided before how it is checked.
        assert!(at(cx, "impl-planning").bottom() <= at(cx, "impl-checks").top());
    }
}

/// The other forms cost what they did: no list of runs is asked for.
#[gpui_kit::test]
fn a_plain_form_asks_for_no_runs(cx: &mut TestAppContext) {
    let (_, reads) = planned(&["standard", "planning", "push-pr"], true);
    let (_, cx) = page(cx);
    choose(cx, "template-planning");
    choose(cx, "template-push-pr");
    assert!(!reads.borrow().iter().any(|method| method == "runs.list"));
}

#[gpui_kit::test]
fn build_this_plan_shows_its_plan_at_once_and_sends_it(cx: &mut TestAppContext) {
    for (catalog, lists) in [
        (&["standard"][..], true),
        (&["standard"][..], false),
        (&["standard", "implementation"][..], true),
    ] {
        let (sent, _) = planned(catalog, lists);
        let (view, cx) = page(cx);
        view.update(cx, |v, cx| {
            let prefill = Prefill::Build {
                folder: PROJECT.into(),
                plan: "p1".into(),
                goal: "Build the plan: Retries".into(),
            };
            v.prefill(prefill, cx)
        });
        settle(cx);
        settle(cx);
        shown(cx, &["impl-planning", "impl-plan-chosen-0"]);
        hidden(cx, &["impl-plan-chosen-none", "impl-plan-1"]);
        assert_eq!(name(cx, "impl-plan-0"), "Retries", "{lists}");
        // Picking none leaves it there to pick again.
        click(cx, "impl-plan-none");
        shown(cx, &["impl-plan-chosen-none", "impl-plan-0"]);
        click(cx, "impl-plan-0");
        shown(cx, &["impl-plan-chosen-0"]);
        check(&view, cx);
        click(cx, "start-ready");
        settle(cx);
        assert_eq!(sent.borrow()[0].0, "implementation.create");
        assert_eq!(sent.borrow()[0].1["planning"], "p1", "{lists}");
    }
}

/// The commands are asked for once: the next form of the same folder starts
/// with the ones that were accepted, and one of another folder does not.
#[gpui_kit::test]
fn a_project_is_checked_again_with_the_commands_it_was_built_with(cx: &mut TestAppContext) {
    let sent = Sent::default();
    let seen = sent.clone();
    service::set(move |method, params| {
        if params["key"].is_string() {
            seen.borrow_mut().push((method.into(), params.clone()));
            return Ok(implementation());
        }
        Ok(match method {
            "templates.catalog" => json!([{"slug":"standard","version":1,"builtin":true}]),
            "templates.get" => workflow("standard"),
            "runs.list" => json!([]),
            "runs.get" => implementation(),
            "runs.events" => json!([]),
            // Offered: it knows this method.
            "implementation.diff" if params["id"].is_null() => json!({}),
            _ => return Err(Error::Invalid),
        })
    });
    for round in 0..2 {
        let (view, cx) = page(cx);
        let written = |cx: &mut VisualTestContext| {
            view.read_with(cx, |v, cx| {
                let form = v.implementation.form.as_ref().unwrap();
                form.checks.read(cx).value().to_string()
            })
        };
        let build = |folder: &str, cx: &mut VisualTestContext| {
            view.update(cx, |v, cx| {
                let prefill = Prefill::Build {
                    folder: folder.into(),
                    plan: "p1".into(),
                    goal: "Build it".into(),
                };
                v.prefill(prefill, cx)
            });
            settle(cx);
            settle(cx);
        };
        build(PROJECT, cx);
        if round == 0 {
            assert_eq!(written(cx), "");
            check(&view, cx);
            click(cx, "start-ready");
            settle(cx);
            assert_eq!(sent.borrow().len(), 1);
            continue;
        }
        assert_eq!(written(cx), "make test");
    }
}

/// A long form scrolls under Start, which is always there to press; and it
/// lists the plans of its own folder.
#[gpui_kit::test]
fn start_stays_in_sight_and_only_this_projects_plans_are_listed(cx: &mut TestAppContext) {
    service::set(move |method, params| {
        let plan = |id: &str, root: &str| json!({"id":id,"goal":format!("# Plan {id}"),"status":"completed","root":root});
        Ok(match method {
            "templates.catalog" => json!([{"slug":"standard","version":1,"builtin":true}]),
            "templates.get" => workflow("standard"),
            "runs.list" => json!([plan("p1", OTHER), plan("p2", PROJECT), plan("p3", OTHER)]),
            "runs.get" => json!({"id":params["id"],"seq":9,"attempts":{},"artifacts":{},
                "structured":{"proposal":{}},
                "run":{"goal":"# Plan","node":"done","status":"completed",
                    "template":workflow("planning")}}),
            "implementation.diff" if params["id"].is_null() => json!({}),
            _ => return Err(Error::Invalid),
        })
    });
    let (view, cx) = pane(cx, 700., 600.);
    view.update(cx, |v, cx| {
        let prefill = Prefill::Build {
            folder: PROJECT.into(),
            plan: "p2".into(),
            goal: "Build the plan: Plan p2".into(),
        };
        v.prefill(prefill, cx)
    });
    settle(cx);
    settle(cx);
    let start = at(cx, "start-disabled");
    assert!(start.bottom() <= px(600.), "{start:?}");
    let body = at(cx, "workflows-body");
    assert!(start.top() >= body.bottom(), "{start:?} {body:?}");
    cx.simulate_resize(size(px(700.), px(1800.)));
    settle(cx);
    // Under a form that fits, it follows the last field.
    let last = at(cx, "impl-form");
    let start = at(cx, "start-disabled");
    assert!(start.top() - last.bottom() < px(60.), "{start:?} {last:?}");
    shown(cx, &["impl-plan-chosen-0"]);
    assert_eq!(name(cx, "impl-plan-0"), "Plan p2");
    hidden(cx, &["impl-plan-1"]);
}

/// A service that offers Build and accepts what it is asked to create, on
/// this computer and on the machine `me@zeno`.
fn accepting() -> Sent {
    let sent = Sent::default();
    let answers = |seen: Sent| {
        move |method: &str, params: &Value| {
            if params["key"].is_string() {
                let mut params = params.clone();
                params.as_object_mut().unwrap().remove("key");
                seen.borrow_mut().push((method.into(), params));
                return Ok(implementation());
            }
            Ok(match method {
                "templates.catalog" => json!([{"slug":"standard","version":1,"builtin":true}]),
                "templates.get" => workflow("standard"),
                "runs.list" => json!([]),
                "runs.get" => implementation(),
                "runs.events" => json!([]),
                "implementation.diff" if params["id"].is_null() => json!({}),
                _ => return Err(Error::Invalid),
            })
        }
    };
    service::set(answers(sent.clone()));
    service::set_at("me@zeno", answers(sent.clone()));
    sent
}

/// The Workflows screen of `machine` (empty: this computer), starting at
/// `folder`: unlike a tab, it starts in whichever folder is typed.
fn screen<'a>(
    cx: &'a mut TestAppContext,
    machine: &str,
    folder: &str,
) -> (Entity<WorkflowsView>, &'a mut VisualTestContext) {
    let host = match machine {
        "" => crate::features::workflows::Host::local(),
        machine => crate::features::workflows::Host::machine(machine),
    };
    let folder = folder.to_owned();
    let (view, cx) = cx.add_window_view(|window, cx| WorkflowsView::on(host, folder, window, cx));
    cx.simulate_resize(size(px(900.), px(3200.)));
    settle(cx);
    settle(cx);
    (view, cx)
}

/// A new form of `folder` on `machine`, at Build.
fn build_form<'a>(
    cx: &'a mut TestAppContext,
    machine: &str,
    folder: &str,
) -> (Entity<WorkflowsView>, &'a mut VisualTestContext) {
    let (view, cx) = screen(cx, machine, folder);
    choose(cx, "workflow-implementation");
    (view, cx)
}

/// What the form holds: its check and setup commands.
fn held(view: &Entity<WorkflowsView>, cx: &mut VisualTestContext) -> (String, String) {
    view.read_with(cx, |v, cx| {
        let form = v.implementation.form.as_ref().unwrap();
        let value = |field: &Entity<gpui_kit::component::input::TextareaState>| {
            field.read(cx).value().to_string()
        };
        (value(&form.checks), value(&form.setup))
    })
}

fn pair(checks: &str, setup: &str) -> (String, String) {
    (checks.into(), setup.into())
}

/// The goal and the commands, as the person writes them.
fn written(
    view: &Entity<WorkflowsView>,
    cx: &mut VisualTestContext,
    checks: &'static str,
    setup: Option<&'static str>,
) {
    write(view, cx, "Build it");
    cx.update(|window, cx| {
        view.update(cx, |v, cx| {
            let form = v.implementation.form.as_ref().unwrap();
            let (check, set_up) = (form.checks.clone(), form.setup.clone());
            check.update(cx, |s, cx| s.set_value(checks, window, cx));
            if let Some(setup) = setup {
                set_up.update(cx, |s, cx| s.set_value(setup, window, cx));
            }
        })
    });
    settle(cx);
}

/// Erases the folder field and types `path` in it, one letter at a time.
fn type_path(view: &Entity<WorkflowsView>, cx: &mut VisualTestContext, path: &str) {
    if cx.debug_bounds("workflow-repository").is_none() {
        click(cx, "workflow-folder-change");
    }
    click(cx, "workflow-repository");
    press(cx, "end");
    let typed = view.read_with(cx, |v, cx| v.folder.read(cx).value().chars().count());
    for _ in 0..typed {
        press(cx, "backspace");
    }
    for letter in path.chars() {
        cx.simulate_input(&letter.to_string());
        settle(cx);
    }
    view.read_with(cx, |v, cx| {
        assert_eq!(v.folder.read(cx).value().as_ref(), path);
    });
}

/// A plan belongs to its folder: in another it is neither shown nor built.
#[gpui_kit::test]
fn a_chosen_plan_is_not_built_in_another_folder(cx: &mut TestAppContext) {
    let sent = Sent::default();
    let serve = || {
        let seen = sent.clone();
        service::set(move |method, params| {
            if params["key"].is_string() {
                seen.borrow_mut().push((method.into(), params.clone()));
                return Err(Error::Invalid);
            }
            Ok(match method {
                "templates.catalog" => json!([{"slug":"standard","version":1,"builtin":true}]),
                "templates.get" => workflow("standard"),
                "runs.list" => json!([{"id":"p1","goal":"# Retries","status":"completed",
                    "root":PROJECT}]),
                "runs.get" => json!({"id":"p1","seq":9,"attempts":{},"artifacts":{},
                    "structured":{"proposal":{}},
                    "run":{"goal":"# Retries","node":"done","status":"completed",
                        "template":workflow("planning")}}),
                "runs.events" => json!([]),
                "implementation.diff" if params["id"].is_null() => json!({}),
                _ => return Err(Error::Invalid),
            })
        });
    };
    serve();
    cx.update(gpui_kit::init);
    // Picked from the list.
    {
        let (view, cx) = build_form(cx, "", PROJECT);
        written(&view, cx, "make test", None);
        click(cx, "impl-plan-0");
        shown(cx, &["impl-plan-chosen-0"]);
        folder(&view, cx, OTHER);
        hidden(cx, &["impl-planning"]);
        click(cx, "start-ready");
        settle(cx);
        assert_eq!(sent.borrow()[0].0, "implementation.create");
        let params = &sent.borrow()[0].1;
        assert_eq!(params["repository"], OTHER);
        assert_eq!(params.get("planning"), None, "{params}");
        // Back in its folder it is offered again, and is not chosen by itself.
        folder(&view, cx, PROJECT);
        shown(cx, &["impl-plan-chosen-none", "impl-plan-0"]);
        hidden(cx, &["impl-plan-chosen-0"]);
    }
    // The one "Build this plan" opened a tab's form for.
    serve();
    let (view, cx) = pane(cx, 700., 1800.);
    view.update(cx, |v, cx| {
        let prefill = Prefill::Build {
            folder: PROJECT.into(),
            plan: "p1".into(),
            goal: "Build the plan: Retries".into(),
        };
        v.prefill(prefill, cx)
    });
    settle(cx);
    settle(cx);
    shown(cx, &["impl-plan-chosen-0"]);
    folder(&view, cx, OTHER);
    hidden(cx, &["impl-planning"]);
    folder(&view, cx, PROJECT);
    shown(cx, &["impl-plan-chosen-none", "impl-plan-0"]);
    hidden(cx, &["impl-plan-chosen-0"]);
}

#[gpui_kit::test]
fn commands_filled_in_by_themselves_follow_the_folder(cx: &mut TestAppContext) {
    let sent = accepting();
    cx.update(gpui_kit::init);
    {
        let (view, cx) = build_form(cx, "", PROJECT);
        written(&view, cx, "make test", Some("make deps"));
        click(cx, "start-ready");
        settle(cx);
        assert_eq!(sent.borrow().len(), 1);
    }
    {
        let (view, cx) = build_form(cx, "", PROJECT);
        assert_eq!(held(&view, cx), pair("make test", "make deps"));
        // The button, to a folder nothing is remembered of.
        folder(&view, cx, OTHER);
        assert_eq!(held(&view, cx), pair("", ""));
        shown(cx, &["start-disabled", "impl-need-check"]);
        // A path typed letter by letter through the remembered one.
        type_path(&view, cx, PROJECT);
        assert_eq!(held(&view, cx), pair("make test", "make deps"));
        cx.simulate_input("2");
        settle(cx);
        assert_eq!(held(&view, cx), pair("", ""));
        // What the person changed stays; what they did not goes with its folder.
        folder(&view, cx, PROJECT);
        written(&view, cx, "make lint", None);
        folder(&view, cx, OTHER);
        assert_eq!(held(&view, cx), pair("make lint", ""));
        click(cx, "start-ready");
        settle(cx);
        assert_eq!(sent.borrow().len(), 2);
        let params = &sent.borrow()[1].1;
        assert_eq!(params["repository"], OTHER);
        assert_eq!(params["checks"], json!([{"command":"make lint"}]));
        assert!(!params.to_string().contains("make deps"), "{params}");
    }
    // Remembered for the folder and machine it was started in.
    for (machine, folder, expected) in [
        ("", OTHER, pair("make lint", "")),
        ("", PROJECT, pair("make test", "make deps")),
        ("ssh://me@zeno", "/code/sirius", pair("", "")),
        ("ssh://me@zeno", "/code/other", pair("", "")),
    ] {
        let (view, cx) = build_form(cx, machine, folder);
        assert_eq!(held(&view, cx), expected, "{machine} {folder}");
    }
}

/// Only a command that cannot fail is said to always pass, and only such a
/// check is not worth remembering.
#[gpui_kit::test]
fn a_check_that_can_fail_is_not_said_to_always_pass_and_is_remembered(cx: &mut TestAppContext) {
    let sent = accepting();
    cx.update(gpui_kit::init);
    let can_fail = "ls dist/app\ncat VERSION";
    {
        let (view, cx) = build_form(cx, "", PROJECT);
        written(&view, cx, can_fail, None);
        hidden(cx, &["impl-checks-passes"]);
        click(cx, "start-ready");
        settle(cx);
    }
    {
        let (view, cx) = build_form(cx, "", PROJECT);
        assert_eq!(held(&view, cx), pair(can_fail, ""));
        written(
            &view,
            cx,
            "ls -la\ngit status --short\n:\necho ok\npwd",
            None,
        );
        shown(cx, &["impl-checks-passes"]);
        click(cx, "start-ready");
        settle(cx);
        assert_eq!(sent.borrow().len(), 2);
    }
    let (view, cx) = build_form(cx, "", PROJECT);
    assert_eq!(held(&view, cx), pair(can_fail, ""));
    hidden(cx, &["impl-checks-passes"]);
}
