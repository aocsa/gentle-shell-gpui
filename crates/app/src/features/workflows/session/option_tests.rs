//! Lists the person picks from: one card for each option, ticked by mouse or
//! keyboard, with the same request as before for the same picks.
use super::*;
use gpui_kit::{KeyUpEvent, Keystroke};

/// The accessibility node of the element `id`, its role, name and state.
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

fn ticked(cx: &mut VisualTestContext, id: &str) -> bool {
    let node = aria(cx, id);
    assert_eq!(node["role"], "CheckBox", "{id}");
    node["toggled"] == "True"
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

fn proposals() -> Value {
    json!([
        {"id":"p1","title":"Cache the parse","mechanism":"Keeps the tree.",
            "predictedGain":"8 to 12%","files":["src/a","src/b"],
            "killCriteria":{"text":"No gain","minSpeedupPct":3},
            "findings":[{"citation":"src/a:1","verdict":"confirmed","claim":"Parsed twice"}]},
        {"id":"p2","title":"Fuse filter and probe","mechanism":"Filters in the kernel.",
            "predictedGain":"20%","files":["src/c"],
            "killCriteria":{"text":"Results differ","minSpeedupPct":null},
            "findings":[{"citation":"src/c:7","verdict":"confirmed","claim":"Written once"}]}
    ])
}

fn picking() -> Value {
    optimization(
        "picking",
        "pick",
        json!({"list":"l","proposals":proposals(),"target":"local"}),
    )
}

#[gpui_kit::test]
fn proposals_are_ticked_by_mouse_and_keyboard_and_sent_as_before(cx: &mut TestAppContext) {
    let service = serve(picking());
    let (_, mut cx) = open_window(cx);
    let cx = &mut cx;
    assert!(!ticked(cx, "opt-proposal-p1"));
    assert_eq!(aria(cx, "opt-proposal-p1")["label"], "Cache the parse");
    shown(cx, &["opt-pick-disabled"]);
    hidden(cx, &["opt-picked-p1", "opt-pick"]);
    click(cx, "opt-proposal-p1");
    assert!(ticked(cx, "opt-proposal-p1"));
    shown(cx, &["opt-picked-p1"]);
    assert_eq!(aria(cx, "opt-pick")["label"], "Try 1 change");
    // From the first card: its evidence, then the next card.
    press(cx, "tab tab space");
    assert!(ticked(cx, "opt-proposal-p2"));
    press(cx, "enter");
    assert!(!ticked(cx, "opt-proposal-p2"));
    press(cx, "space");
    assert_eq!(aria(cx, "opt-pick")["label"], "Try 2 changes");
    decide(cx, "opt-pick");
    assert_eq!(
        sent(&service),
        one(
            "optimization.pick",
            json!({"id":"a","list":"l","proposals":["p1","p2"]})
        )
    );
}

#[gpui_kit::test]
fn all_proposals_are_ticked_at_once_and_cleared(cx: &mut TestAppContext) {
    let service = serve(picking());
    let (_, cx) = open(cx);
    click(cx, "choose-all");
    shown(cx, &["opt-picked-p1", "opt-picked-p2"]);
    click(cx, "choose-all");
    hidden(cx, &["opt-picked-p1", "opt-picked-p2"]);
    assert!(sent(&service).is_empty());
}

#[gpui_kit::test]
fn a_card_leaves_out_what_its_option_does_not_say(cx: &mut TestAppContext) {
    let service = serve(optimization(
        "picking",
        "pick",
        json!({"list":"l","proposals":[{"id":"p1","title":"Bare"},
            {"id":"p2","title":"Files only","files":["src/a"],"mechanism":"",
                "predictedGain":"","killCriteria":{"text":""},"findings":[]}]}),
    ));
    let (_, cx) = open(cx);
    shown(
        cx,
        &["opt-proposal-p1-card", "opt-proposal-p2-fact-0-label"],
    );
    hidden(
        cx,
        &[
            "opt-proposal-p1-value",
            "opt-proposal-p1-facts",
            "detail-evidence-p1",
            "opt-proposal-p2-value",
            "opt-proposal-p2-fact-1-label",
            "detail-evidence-p2",
        ],
    );
    drop(service);
}

#[gpui_kit::test]
fn a_fold_or_a_link_inside_a_card_ticks_nothing(cx: &mut TestAppContext) {
    let service = serve(optimization(
        "picking",
        "pick",
        json!({"list":"l","proposals":[{"id":"p1","title":"Cache",
            "mechanism":"[docs](https://example.com/m)","files":["src/a"],
            "findings":[{"citation":"src/a:1","verdict":"confirmed","claim":"Twice"}]}]}),
    ));
    let (_, mut cx) = open_window(cx);
    let cx = &mut cx;
    hidden(cx, &["detail-evidence-p1-body"]);
    click(cx, "detail-evidence-p1");
    shown(cx, &["detail-evidence-p1-body", "finding-p1-0"]);
    let link = cx.debug_bounds("opt-mechanism-doc-p1").unwrap();
    cx.simulate_click(
        gpui_kit::point(link.left() + px(8.), link.top() + px(10.)),
        Modifiers::none(),
    );
    settle(cx);
    // Asked first, with the address.
    assert_eq!(cx.opened_url(), None);
    cx.simulate_keystrokes("enter");
    settle(cx);
    assert_eq!(cx.opened_url().as_deref(), Some("https://example.com/m"));
    click(cx, "opt-proposal-p1-fact-0-value");
    hidden(cx, &["opt-picked-p1"]);
    // The fold stays open across polls.
    settle(cx);
    shown(cx, &["finding-p1-0"]);
    assert!(sent(&service).is_empty());
}

#[gpui_kit::test]
fn a_changed_list_takes_the_ticks_with_it(cx: &mut TestAppContext) {
    let service = serve(picking());
    let (view, cx) = open(cx);
    click(cx, "opt-proposal-p1");
    // Polls, a narrow pane and a fold keep the choice.
    cx.simulate_resize(size(px(600.), px(1800.)));
    click(cx, "detail-evidence-p2");
    shown(cx, &["opt-picked-p1"]);
    service.borrow_mut().run = edit(picking(), |run| {
        run["seq"] = json!(8);
        run["optimization"]["list"] = json!("m");
    });
    settle(cx);
    hidden(cx, &["opt-picked-p1", "opt-pick"]);
    shown(cx, &["opt-pick-disabled"]);
    view.update(cx, |v, _| {
        let stale = super::super::super::Request::new(
            "optimization.pick",
            json!({"id":"a","list":"l","proposals":["p1"]}),
        );
        assert!(v.begin(Some(stale)).is_none());
    });
    assert!(sent(&service).is_empty());
}

#[gpui_kit::test]
fn the_notice_about_commands_is_in_the_dock(cx: &mut TestAppContext) {
    let service = serve(picking());
    let (_, cx) = open(cx);
    let dock = cx.debug_bounds("session-dock").unwrap();
    let notice = cx.debug_bounds("session-notice").expect("the notice");
    assert!(dock.contains(&notice.center()), "{dock:?} {notice:?}");
    let icon = cx.debug_bounds("notice-icon-warning").expect("its icon");
    assert!(notice.contains(&icon.center()), "{notice:?} {icon:?}");
    hidden(cx, &["opt-access"]);
    // Also while there is nothing to decide, and not once it ended.
    service.borrow_mut().run = edit(optimization("running", "build", json!({})), |run| {
        run["seq"] = json!(7)
    });
    settle(cx);
    shown(cx, &["session-notice"]);
    service.borrow_mut().run = edit(optimization("running", "deliver", json!({})), |run| {
        run["seq"] = json!(8);
        run["run"]["status"] = json!("completed");
    });
    settle(cx);
    hidden(cx, &["session-notice", "opt-access"]);
}

#[gpui_kit::test]
fn the_step_is_the_heading_with_its_round_beside_it(cx: &mut TestAppContext) {
    let service = serve(picking());
    let (_, cx) = open(cx);
    let heading = cx.debug_bounds("opt-stage").unwrap();
    let round = cx.debug_bounds("opt-round").unwrap();
    assert!(round.left() >= heading.right(), "{heading:?} {round:?}");
    assert!(round.top() < heading.bottom() && round.bottom() > heading.top());
    drop(service);
}

#[gpui_kit::test]
fn facts_stack_under_their_labels_in_a_narrow_pane(cx: &mut TestAppContext) {
    let service = serve(picking());
    let (_, cx) = open(cx);
    let at = |cx: &mut VisualTestContext, id: &'static str| {
        cx.debug_bounds(id)
            .unwrap_or_else(|| panic!("missing {id}"))
    };
    let label = at(cx, "opt-proposal-p1-fact-0-label");
    let value = at(cx, "opt-proposal-p1-fact-0-value");
    assert!(value.left() >= label.right() && value.top() == label.top());
    // The values line up in one column, and the gain is at the right.
    assert_eq!(value.left(), at(cx, "opt-proposal-p1-fact-1-value").left());
    let gain = at(cx, "opt-proposal-p1-value");
    assert!(gain.left() >= at(cx, "opt-proposal-p1-title").right());
    cx.simulate_resize(size(px(420.), px(1800.)));
    settle(cx);
    let label = at(cx, "opt-proposal-p1-fact-0-label");
    let value = at(cx, "opt-proposal-p1-fact-0-value");
    assert!(value.top() >= label.bottom(), "{label:?} {value:?}");
    let card = at(cx, "opt-proposal-p1-card");
    assert!(card.right() <= px(420.) && value.right() <= card.right());
    drop(service);
}

fn topics() -> Value {
    planning(
        "items",
        json!({"structured":{"list":{"items":[
            {"name":"API","complexity":"complex"},{"name":"UI","complexity":"simple"}]}}}),
    )
}

#[gpui_kit::test]
fn topics_are_ticked_and_only_those_are_confirmed(cx: &mut TestAppContext) {
    let service = serve(topics());
    let (view, mut cx) = open_window(cx);
    let cx = &mut cx;
    assert!(ticked(cx, "topic-0"));
    assert_eq!(aria(cx, "topic-0")["label"], "API");
    shown(cx, &["workflow-topic"]);
    hidden(cx, &["remove-topic"]);
    assert_eq!(aria(cx, "confirmed")["label"], "Confirm 2 topics");
    click(cx, "topic-1");
    assert!(!ticked(cx, "topic-1"));
    assert_eq!(aria(cx, "confirmed")["label"], "Confirm 1 topic");
    press(cx, "space");
    assert!(ticked(cx, "topic-1"));
    press(cx, "enter");
    decide(cx, "confirmed");
    assert_eq!(
        sent(&service),
        one(
            "approvals.respond",
            json!({"id":"a","seq":3,"items":[{"name":"API","complexity":"complex"}],
                "decision":"confirmed"})
        )
    );
    // With none ticked the dock says what it waits for.
    click(cx, "choose-all");
    click(cx, "choose-all");
    hidden(cx, &["topic-0-picked", "topic-1-picked"]);
    shown(cx, &["confirmed-disabled"]);
    let snapshot: gentle_core::workflows::Snapshot = serde_json::from_value(topics()).unwrap();
    view.read_with(cx, |v, cx| {
        let asked = v.question(&snapshot, &[], &snapshot.actions(), cx);
        assert_eq!(asked.1.as_deref(), Some("Select at least one topic above."));
    });
    // A new list starts ticked again.
    service.borrow_mut().run = edit(topics(), |run| {
        run["seq"] = json!(4);
        run["structured"]["list"]["items"][0]["name"] = json!("HTTP API");
    });
    settle(cx);
    shown(cx, &["topic-0-picked", "topic-1-picked"]);
    assert!(sent(&service).is_empty());
}

fn reviewers() -> Value {
    json!({"reviewers":[
        {"key":"tests","label":"Reviewer: Tests","focus":"Looks at the tests",
            "model":"a/model","effort":"medium"},
        {"key":"docs","label":"Reviewer: Docs","focus":""}],
        "exclude":["gen.lock"],"withheld":[]})
}

#[gpui_kit::test]
fn reviewers_and_files_are_ticked_and_launched_as_before(cx: &mut TestAppContext) {
    let service = serve(local_review("choose"));
    {
        let mut s = service.borrow_mut();
        s.catalog = reviewers();
        s.context = r#"[{"path":"src/a.rs"},{"path":"gen.lock"}]"#.into();
    }
    let (_, mut cx) = open_window(cx);
    let cx = &mut cx;
    assert!(!ticked(cx, "pr-role-tests"));
    assert_eq!(aria(cx, "pr-role-tests")["label"], "Tests");
    shown(
        cx,
        &[
            "review.launch-disabled",
            "pr-model-tests",
            "pr-role-docs-card",
        ],
    );
    hidden(cx, &["pr-model-docs", "pr-role-tests-facts"]);
    // The proposed file starts left out, the other in.
    assert!(!ticked(cx, "pr-file-0"));
    assert!(ticked(cx, "pr-file-1"));
    click(cx, "pr-role-tests");
    assert!(ticked(cx, "pr-role-tests"));
    press(cx, "space");
    assert!(!ticked(cx, "pr-role-tests"));
    press(cx, "enter");
    click(cx, "pr-file-1");
    assert!(!ticked(cx, "pr-file-1"));
    press(cx, "space");
    assert!(ticked(cx, "pr-file-1"));
    press(cx, "enter");
    assert!(!ticked(cx, "pr-file-1"));
    hidden(cx, &["pr-file-1-facts", "pr-file-1-value"]);
    assert_eq!(aria(cx, "review.launch")["label"], "Start 1 reviewer");
    decide(cx, "review.launch");
    assert_eq!(
        sent(&service),
        one(
            "review.launch",
            json!({"id":"a","seq":3,"exclude":["gen.lock","src/a.rs"],"sectioned":true,
                "reviewers":[{"key":"tests","model":"a/model","effort":"medium"}]})
        )
    );
    click(cx, "choose-all");
    assert_eq!(aria(cx, "review.launch")["label"], "Start 2 reviewers");
}

#[gpui_kit::test]
fn comments_to_fix_are_ticked_and_sent_as_before(cx: &mut TestAppContext) {
    let service = serve(edit(local_review("review"), |run| {
        run["localReview"]["withheld"] = json!([{"path":"assets/blob.bin","reason":"binary"}]);
    }));
    {
        let mut s = service.borrow_mut();
        s.fixes = true;
        let row = |id: u64, file: &str| {
            json!({"id":id,"revision":1,"state":"draft","severity":"major",
                "title":format!("Problem {id}"),"body":"Explained here","roles":[],"history":[],
                "placement":{"file":file,"line":4}})
        };
        s.rows = json!([
            row(1, "src/a.rs"),
            row(2, "src/b.rs"),
            row(3, "assets/blob.bin")
        ]);
    }
    let (view, mut cx) = open_window(cx);
    let cx = &mut cx;
    click(cx, "fix-open");
    assert!(ticked(cx, "fix-comment-1"));
    assert_eq!(aria(cx, "fix-comment-1")["label"], "#1 Problem 1");
    shown(
        cx,
        &[
            "fix-comment-1-value",
            "fix-comment-1-facts",
            "fix-comment-3-blocked",
        ],
    );
    // No reviewer is named, so the place is the only fact.
    hidden(
        cx,
        &[
            "fix-selected-3",
            "detail-comment-1-body",
            "fix-comment-1-fact-1-label",
        ],
    );
    click(cx, "detail-comment-1");
    shown(cx, &["detail-comment-1-body"]);
    assert!(ticked(cx, "fix-comment-1"));
    click(cx, "fix-comment-3");
    cx.update(|window, cx| {
        view.update(cx, |v, cx| {
            let form = v.pr.fix.as_ref().unwrap();
            form.checks
                .update(cx, |s, cx| s.set_value("make test", window, cx));
            cx.notify();
        })
    });
    settle(cx);
    assert_eq!(aria(cx, "fix-start")["label"], "Fix 2 comments");
    click(cx, "fix-comment-1");
    assert_eq!(aria(cx, "fix-start")["label"], "Fix 1 comment");
    press(cx, "space");
    press(cx, "enter");
    click(cx, "fix-start");
    assert_eq!(
        sent(&service),
        one(
            "implementation.create",
            json!({"review":"a","comments":[2],"checks":[{"command":"make test"}]})
        )
    );
    click(cx, "choose-all");
    click(cx, "choose-all");
    shown(cx, &["fix-start-disabled", "session-fix-reason"]);
}

#[gpui_kit::test]
fn a_one_line_goal_is_not_said_twice(cx: &mut TestAppContext) {
    let first = edit(gate(), |run| {
        run["history"] = json!([]);
        run["notes"] = json!([]);
        run["attempts"] = json!({});
        run["run"]["node"] = json!("draft");
        run["run"]["status"] = json!("running");
    });
    let service = serve(first.clone());
    let (_, cx) = open(cx);
    hidden(cx, &["session-input", "fold-goal"]);
    click(cx, "about-fold");
    shown(cx, &["about-goal"]);
    service.borrow_mut().run = edit(first, |run| {
        run["seq"] = json!(4);
        run["run"]["goal"] = json!("Goal a\nwith more to say");
    });
    settle(cx);
    shown(cx, &["session-input"]);
    hidden(cx, &["about-goal"]);
}

fn measured(stage: &str) -> Value {
    optimization(
        "picking",
        stage,
        json!({"list":"l","proposals":proposals(),"target":"local",
            "baseline":{"units":[{"name":"join","median":412,"noisePct":1.5,"runs":[412,413,411]}]},
            "metric":{"unit":"ms","better":"lower"},"runs":3,"maxNoisePct":5}),
    )
}

#[gpui_kit::test]
fn the_baseline_and_findings_come_before_the_pick(cx: &mut TestAppContext) {
    let service = serve(measured("pick"));
    let (_, mut cx) = open_window(cx);
    let cx = &mut cx;
    assert_eq!(
        aria(cx, "fold-before")["label"],
        "Before this: the baseline and 2 findings"
    );
    hidden(cx, &["opt-baseline-runs", "opt-metric", "finding-before-0"]);
    click(cx, "fold-before");
    shown(
        cx,
        &[
            "opt-baseline-runs",
            "opt-metric",
            "finding-before-0",
            "finding-before-1",
        ],
    );
    // The one-line goal is the title, and stays out of the group.
    hidden(cx, &["fold-goal"]);
    service.borrow_mut().run = edit(measured("pick"), |run| {
        run["seq"] = json!(7);
        run["run"]["goal"] = json!("Faster\nand why");
    });
    settle(cx);
    assert_eq!(
        aria(cx, "fold-before")["label"],
        "Before this: your goal, the baseline and 2 findings"
    );
    shown(cx, &["fold-goal"]);
    // While the baseline is being measured nothing is behind it yet.
    service.borrow_mut().run = edit(measured("baseline"), |run| run["seq"] = json!(8));
    settle(cx);
    hidden(cx, &["fold-before"]);
    assert!(sent(&service).is_empty());
}

#[gpui_kit::test]
fn approved_phases_and_merged_tasks_come_before_an_implementations_gate(cx: &mut TestAppContext) {
    let run = edit(implementation(), |run| {
        let i = &mut run["implementation"];
        i["phase"] = json!(1);
        i["approvals"] = json!([{"phase":"core","commit":COMMIT}]);
        i["approved"] = json!(COMMIT);
        i["tasks"] = json!([{"id":"a","title":"Task a"},{"id":"b","title":"Task b"}]);
        i["units"] = json!([]);
        i["pending"] = json!([]);
    });
    let service = serve(run.clone());
    let (_, mut cx) = open_window(cx);
    let cx = &mut cx;
    assert_eq!(
        aria(cx, "fold-before")["label"],
        "Before this: 1 approved phase and 2 merged tasks"
    );
    hidden(cx, &["impl-task-0", "before-approved-0"]);
    click(cx, "fold-before");
    shown(cx, &["impl-task-0", "impl-task-1", "before-approved-0"]);
    // The approved phase's result opens the group again.
    click(cx, "fold-before");
    hidden(cx, &["before-approved-0"]);
    click(cx, "session-open-0");
    shown(cx, &["before-approved-0"]);
    // Work still under way is not behind the run.
    service.borrow_mut().run = edit(run, |run| {
        run["seq"] = json!(9);
        let i = &mut run["implementation"];
        i["approvals"] = json!([]);
        i["approved"] = json!("");
        i["pending"] = json!(["b"]);
    });
    settle(cx);
    hidden(cx, &["fold-before"]);
    shown(cx, &["impl-task-0"]);
    assert!(sent(&service).is_empty());
}

#[gpui_kit::test]
fn the_screen_keeps_its_own_lists(cx: &mut TestAppContext) {
    let service = serve(picking());
    cx.update(gpui_kit::init);
    let (_, cx) = cx.add_window_view(|window, cx| WorkflowsView::new("/w".into(), window, cx));
    cx.simulate_resize(size(px(1200.), px(2400.)));
    settle(cx);
    shown(
        cx,
        &[
            "opt-proposal-p1",
            "opt-access",
            "opt-comment",
            "opt-pick-none",
        ],
    );
    hidden(
        cx,
        &[
            "opt-proposal-p1-card",
            "choose-all",
            "session-notice",
            "opt-pick-disabled",
        ],
    );
    click(cx, "opt-proposal-p1");
    shown(cx, &["opt-picked-p1", "opt-pick"]);
    assert!(sent(&service).is_empty());
}

#[gpui_kit::test]
fn turns_that_cannot_be_read_are_not_labelled(cx: &mut TestAppContext) {
    let service = serve(picking());
    let (view, cx) = open(cx);
    shown(cx, &["opt-turns"]);
    view.update(cx, |v, cx| {
        v._poll = gpui_kit::Task::ready(());
        v.page.as_mut().unwrap().service.agent_turns = None;
        cx.notify();
    });
    cx.update(|window, cx| {
        _ = window.draw(cx);
    });
    hidden(cx, &["opt-turns"]);
    drop(service);
}

fn bounds(cx: &mut VisualTestContext, id: &'static str) -> gpui_kit::Bounds<gpui_kit::Pixels> {
    cx.debug_bounds(id)
        .unwrap_or_else(|| panic!("missing {id}"))
}

/// The text of the topic at `i`, as its field holds it.
fn topic(view: &Entity<WorkflowsView>, cx: &VisualTestContext, i: usize) -> String {
    view.read_with(cx, |v, cx| {
        v.planning.fields[i].0.read(cx).value().to_string()
    })
}

/// Click into the first topic's name and select all of it.
fn edit_first_name(cx: &mut VisualTestContext) {
    click(cx, "topic-0-name");
    cx.simulate_keystrokes(if cfg!(target_os = "macos") {
        "cmd-a"
    } else {
        "ctrl-a"
    });
}

#[gpui_kit::test]
fn a_topic_is_one_row_that_stacks_when_narrow(cx: &mut TestAppContext) {
    let service = serve(topics());
    let (_, cx) = open(cx);
    let (card, name, level) = (
        bounds(cx, "topic-0-card"),
        bounds(cx, "topic-0-name"),
        bounds(cx, "topic-0-level"),
    );
    assert!(card.size.height < px(72.), "{card:?}");
    assert!(level.left() >= name.right() && level.top() < name.bottom());
    hidden(cx, &["topic-0-value", "topic-0-facts", "topic-0-title"]);
    cx.simulate_resize(size(px(420.), px(1800.)));
    settle(cx);
    let (card, name, level) = (
        bounds(cx, "topic-0-card"),
        bounds(cx, "topic-0-name"),
        bounds(cx, "topic-0-level"),
    );
    assert!(level.top() >= name.bottom(), "{name:?} {level:?}");
    assert!(
        card.right() <= px(420.) && name.right() <= card.right() && level.right() <= card.right()
    );
    drop(service);
}

#[gpui_kit::test]
fn a_topics_name_is_typed_without_ticking_it(cx: &mut TestAppContext) {
    let service = serve(topics());
    let (view, mut cx) = open_window(cx);
    let cx = &mut cx;
    assert_eq!(aria(cx, "topic-0")["label"], "API");
    let tree: Value = cx
        .update(|window, _| window.debug_a11y_tree_json())
        .and_then(|json| serde_json::from_str(&json).ok())
        .unwrap();
    let field = tree["nodes"]
        .as_object()
        .unwrap()
        .values()
        .find(|node| node["aria"]["label"] == "Topic 1 name");
    assert!(field.is_some_and(|node| node["aria"]["role"] != "Group"));
    edit_first_name(cx);
    cx.simulate_input("Core");
    press(cx, "space");
    cx.simulate_input("API");
    settle(cx);
    assert_eq!(topic(&view, cx, 0), "Core API");
    assert!(ticked(cx, "topic-0"));
    assert_eq!(aria(cx, "topic-0")["label"], "Core API");
    // While empty the checkbox goes by its number.
    edit_first_name(cx);
    press(cx, "backspace");
    assert_eq!(topic(&view, cx, 0), "");
    assert_eq!(aria(cx, "topic-0")["label"], "Topic 1");
    assert!(ticked(cx, "topic-0"));
    assert!(sent(&service).is_empty());
}

#[gpui_kit::test]
fn renamed_unticked_and_relevelled_topics_are_confirmed_as_before(cx: &mut TestAppContext) {
    let service = serve(topics());
    let (_, mut cx) = open_window(cx);
    let cx = &mut cx;
    edit_first_name(cx);
    cx.simulate_input("Core");
    settle(cx);
    click(cx, "topic-1");
    // Its left half is Simple; then the arrows, from the control itself.
    let level = bounds(cx, "topic-0-level");
    cx.simulate_click(
        gpui_kit::point(level.left() + px(20.), level.center().y),
        Modifiers::none(),
    );
    settle(cx);
    press(cx, "right");
    press(cx, "left");
    decide(cx, "confirmed");
    assert_eq!(
        sent(&service),
        one(
            "approvals.respond",
            json!({"id":"a","seq":3,"items":[{"name":"Core","complexity":"simple"}],
                "decision":"confirmed"})
        )
    );
}

#[gpui_kit::test]
fn nothing_but_the_padding_is_above_the_step_without_a_group(cx: &mut TestAppContext) {
    let service = serve(picking());
    let (_, cx) = open(cx);
    let gap = |cx: &mut VisualTestContext, first: &'static str| {
        let top = bounds(cx, first).top();
        top - bounds(cx, "workflows-body").top()
    };
    assert_eq!(gap(cx, "opt-head"), px(16.));
    service.borrow_mut().run = edit(topics(), |run| run["seq"] = json!(7));
    settle(cx);
    assert_eq!(gap(cx, "session-step-heading"), px(16.));
    service.borrow_mut().run = edit(local_review("choose"), |run| run["seq"] = json!(8));
    settle(cx);
    assert_eq!(gap(cx, "session-step-heading"), px(16.));
    assert!(sent(&service).is_empty());
}

#[gpui_kit::test]
fn select_all_stays_at_the_right_of_its_row(cx: &mut TestAppContext) {
    let service = serve(picking());
    let (_, cx) = open(cx);
    cx.simulate_resize(size(px(420.), px(1800.)));
    settle(cx);
    let at_the_right = |cx: &mut VisualTestContext, row: &'static str| {
        let (all, row) = (bounds(cx, "choose-all"), bounds(cx, row));
        assert_eq!(all.right(), row.right(), "{all:?} {row:?}");
        assert!(all.top() - row.top() < px(10.), "{all:?} {row:?}");
    };
    at_the_right(cx, "opt-head");
    service.borrow_mut().run = edit(topics(), |run| run["seq"] = json!(7));
    settle(cx);
    at_the_right(cx, "topic-head");
    service.borrow_mut().run = edit(local_review("choose"), |run| run["seq"] = json!(8));
    settle(cx);
    at_the_right(cx, "pr-head");
    // The count starts the row: no label repeats the heading above it.
    assert_eq!(
        bounds(cx, "pr-selected-count").left(),
        bounds(cx, "pr-head").left()
    );
    assert!(sent(&service).is_empty());
}

#[gpui_kit::test]
fn the_reviewers_step_is_headed_in_words(cx: &mut TestAppContext) {
    let service = serve(local_review("choose"));
    let (view, cx) = open(cx);
    let heading = |run: Value| {
        let snapshot: gentle_core::workflows::Snapshot = serde_json::from_value(run).unwrap();
        view.read_with(cx, |v, cx| v.step_heading(&snapshot, cx))
    };
    // The step has no label: its id would be all the heading says.
    assert_eq!(
        heading(local_review("choose")).as_deref(),
        Some("Choose reviewers")
    );
    let labelled = edit(local_review("choose"), |run| {
        run["run"]["template"]["nodes"][0]["label"] = json!("Pick who reviews");
    });
    assert_eq!(heading(labelled).as_deref(), Some("Pick who reviews"));
    assert_eq!(heading(gate()).as_deref(), Some("Check"));
    assert_eq!(heading(picking()), None);
    drop(service);
}

#[gpui_kit::test]
fn a_choice_uses_the_apps_checkbox(cx: &mut TestAppContext) {
    let service = serve(picking());
    let (_, cx) = open(cx);
    let card = bounds(cx, "opt-proposal-p1");
    let empty = bounds(cx, "checkbox-off");
    hidden(cx, &["checkbox-on"]);
    assert_eq!(empty.size, size(px(16.), px(16.)));
    click(cx, "opt-proposal-p1");
    let checked = bounds(cx, "checkbox-on");
    assert!(card.contains(&checked.center()), "{card:?} {checked:?}");
    assert!(sent(&service).is_empty());
}

/// The baseline as the service reports each unit.
fn measured_as(units: Value) -> Value {
    edit(measured("pick"), |run| {
        run["optimization"]["baseline"]["units"] = units;
    })
}

#[gpui_kit::test]
fn what_the_pick_depends_on_shows_without_opening_a_fold(cx: &mut TestAppContext) {
    let service = serve(measured_as(json!([
        {"name":"join","median":412,"noisePct":1.5,"noisy":false,"runs":[412]},
        {"name":"scan","median":90,"noisePct":49.0,"noisy":true,"runs":[90]}])));
    let (_, mut cx) = open_window(cx);
    let cx = &mut cx;
    shown(cx, &["opt-baseline-noisy", "opt-baseline-line"]);
    hidden(cx, &["opt-metric", "opt-baseline-missing"]);
    let noisy = aria(cx, "opt-baseline-noisy")["label"].clone();
    let noisy = noisy.as_str().unwrap();
    assert!(noisy.contains("scan") && !noisy.contains("join"), "{noisy}");
    let line = aria(cx, "opt-baseline-line")["label"].clone();
    let line = line.as_str().unwrap();
    assert!(line.contains("join") && line.contains("412 ms"), "{line}");

    // A unit with no number, then no baseline at all.
    service.borrow_mut().run = edit(
        measured_as(json!([{"name":"sort","median":null,"noisePct":null,"runs":[]}])),
        |run| run["seq"] = json!(7),
    );
    settle(cx);
    let missing = aria(cx, "opt-baseline-missing")["label"].clone();
    assert!(missing.as_str().unwrap().contains("sort"), "{missing}");
    hidden(cx, &["opt-baseline-noisy"]);
    service.borrow_mut().run = edit(measured_as(json!([])), |run| run["seq"] = json!(8));
    settle(cx);
    shown(cx, &["opt-baseline-missing"]);
    hidden(cx, &["opt-baseline-line"]);
    // A clean baseline warns of nothing.
    service.borrow_mut().run = edit(measured("pick"), |run| run["seq"] = json!(9));
    settle(cx);
    shown(cx, &["opt-baseline-line"]);
    hidden(cx, &["opt-baseline-noisy", "opt-baseline-missing"]);
    assert!(sent(&service).is_empty());
}

#[gpui_kit::test]
fn a_finding_that_does_not_confirm_its_proposal_is_not_folded(cx: &mut TestAppContext) {
    let service = serve(edit(picking(), |run| {
        run["optimization"]["proposals"][0]["findings"]
            .as_array_mut()
            .unwrap()
            .push(json!({"citation":"src/a:9","verdict":"refuted","claim":"Parsed once"}));
    }));
    let (_, mut cx) = open_window(cx);
    let cx = &mut cx;
    shown(cx, &["opt-doubted-p1", "finding-doubt-p1-0"]);
    hidden(cx, &["finding-p1-0", "opt-doubted-p2"]);
    click(cx, "detail-evidence-p1");
    shown(cx, &["finding-p1-0"]);
    assert!(sent(&service).is_empty());
}

#[gpui_kit::test]
fn a_failed_reviewer_is_named_at_the_review_gate(cx: &mut TestAppContext) {
    let service = serve(edit(local_review("review"), |run| {
        run["run"]["template"]["nodes"]
            .as_array_mut()
            .unwrap()
            .insert(
                0,
                json!({"id":"reviewers","type":"fanout","next":{"success":"review"}}),
            );
        run["fanouts"] = json!({"reviewers":{"items":[
            {"name":"Tests","status":"failed","reason":"No answer"}]}});
    }));
    let (_, mut cx) = open_window(cx);
    let cx = &mut cx;
    shown(cx, &["workflow-failures"]);
    assert!(sent(&service).is_empty());
}
