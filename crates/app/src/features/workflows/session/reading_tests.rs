//! How a session reads: outputs as documents, one look for finished steps,
//! wording that matches the buttons, and no broken or clipped text.
use super::*;

#[path = "copy_tests.rs"]
mod copy;
#[path = "option_tests.rs"]
mod options;
#[path = "read_tests.rs"]
mod read;
#[path = "safety_tests.rs"]
mod safety;
use gpui_kit::{AppContext as _, MouseButton, WindowOptions, point};

/// A run whose output under review is `body`.
fn planned(body: &str) -> Value {
    edit(gate(), |run| run["artifacts"] = json!({"plan":body}))
}

fn long_plan(paragraphs: usize) -> String {
    format!(
        "# Retry once\n\n## Changes\n\n{}",
        "A change.\n\n".repeat(paragraphs)
    )
}

/// The accessible name of the element `id`.
pub(super) fn name(cx: &mut VisualTestContext, id: &str) -> Option<String> {
    cx.simulate_accessibility_activation();
    cx.update(|window, _| window.refresh());
    settle(cx);
    let tree: Value = cx
        .update(|window, _| window.debug_a11y_tree_json())
        .and_then(|json| serde_json::from_str(&json).ok())
        .expect("an accessibility tree");
    let element = format!("Name(\"{id}\")");
    let node = tree["nodes"]
        .as_object()?
        .values()
        .find(|node| node["element_id"] == *element)?;
    node["aria"]["label"].as_str().map(str::to_owned)
}

/// A session in a real window root, which selecting and copying need.
fn open_window(cx: &mut TestAppContext) -> (Entity<WorkflowsView>, VisualTestContext) {
    cx.update(gpui_kit::init);
    let built = Rc::new(RefCell::new(None));
    let slot = built.clone();
    let opening = cx.update(|cx| {
        gpui_kit::open_window(WindowOptions::default(), cx, move |window, cx| {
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
    cx.simulate_resize(size(px(1200.), px(1400.)));
    settle(&mut cx);
    (view, cx)
}

#[gpui_kit::test]
fn a_markdown_output_is_a_document_at_its_natural_height(cx: &mut TestAppContext) {
    let service = serve(edit(planned(&long_plan(40)), |run| {
        run["artifacts"]["draft"] = json!("{\"words\":\"with no mark\"}");
    }));
    let (_, cx) = open(cx);
    shown(cx, &["output-plan", "output-doc-plan"]);
    let current = cx.debug_bounds("session-current").unwrap();
    let document = cx.debug_bounds("output-doc-plan").unwrap();
    // Far past the 18 rem a box of text was cut at: the thread scrolls it.
    assert!(document.size.height > px(700.), "{document:?}");
    assert!(current.size.height >= document.size.height, "{current:?}");
    hidden(cx, &["workflow-artifact", "output-more-plan"]);
    // Data keeps its box.
    click(cx, "fold-before");
    click(cx, "fold-step-draft");
    shown(cx, &["output-draft", "workflow-artifact"]);
    hidden(cx, &["output-doc-draft"]);
    assert!(sent(&service).is_empty());
}

#[gpui_kit::test]
fn a_document_is_rendered_cleaned_and_can_be_copied(cx: &mut TestAppContext) {
    let service = serve(planned(
        "# Retry once\n\nKeep\u{202e} the &#x202E; order in `client.cpp`.",
    ));
    let (_, mut cx) = open_window(cx);
    let document = cx.debug_bounds("output-doc-plan").unwrap();
    // From the first letter of the heading to the end of the document.
    let start = point(document.left() + px(26.), document.top() + px(30.));
    let end = point(document.right() - px(8.), document.bottom() - px(4.));
    cx.simulate_mouse_down(start, MouseButton::Left, Modifiers::none());
    cx.simulate_mouse_move(end, Some(MouseButton::Left), Modifiers::none());
    cx.simulate_mouse_up(end, MouseButton::Left, Modifiers::none());
    cx.simulate_keystrokes(if cfg!(target_os = "macos") {
        "cmd-c"
    } else {
        "ctrl-c"
    });
    cx.run_until_parked();
    let copied = cx
        .update(|_, cx| cx.read_from_clipboard().and_then(|item| item.text()))
        .expect("a selection to copy");
    assert!(copied.contains("Retry once"), "{copied:?}");
    assert!(
        copied.contains("Keep� the � order in client.cpp."),
        "{copied:?}"
    );
    assert!(!copied.contains(['#', '`', '\u{202e}']), "{copied:?}");
    assert!(sent(&service).is_empty());
}

#[gpui_kit::test]
fn a_link_opens_only_on_a_click_and_no_remote_image_is_loaded(cx: &mut TestAppContext) {
    let service = serve(planned(
        "[docs](https://example.com/docs)\n\n![diagram](https://example.com/a.png)",
    ));
    let seen = std::sync::Arc::new(std::sync::Mutex::new(Vec::<String>::new()));
    let record = seen.clone();
    cx.update(|cx| {
        cx.set_http_client(gpui_kit::http_client::FakeHttpClient::create(
            move |request| {
                record.lock().unwrap().push(request.uri().to_string());
                async { Ok(Default::default()) }
            },
        ))
    });
    let (_, mut cx) = open_window(cx);
    let cx = &mut cx;
    assert_eq!(cx.opened_url(), None);
    let document = cx.debug_bounds("output-doc-plan").unwrap();
    cx.simulate_click(
        point(document.left() + px(34.), document.top() + px(31.)),
        Modifiers::none(),
    );
    settle(cx);
    assert_eq!(cx.opened_url(), None);
    cx.simulate_keystrokes("enter");
    settle(cx);
    assert_eq!(cx.opened_url().as_deref(), Some("https://example.com/docs"));
    assert!(
        seen.lock().unwrap().is_empty(),
        "{:?}",
        seen.lock().unwrap()
    );
    assert!(sent(&service).is_empty());
}

#[gpui_kit::test]
fn a_very_long_output_folds_until_all_of_it_is_asked_for(cx: &mut TestAppContext) {
    let service = serve(planned(&long_plan(400)));
    let (_, cx) = open(cx);
    shown(cx, &["output-doc-plan", "output-more-plan"]);
    let folded = cx.debug_bounds("output-doc-plan").unwrap().size.height;
    let body = cx.debug_bounds("workflows-body").unwrap();
    // The button is at the end of what shows.
    let scroll_to_more = |cx: &mut VisualTestContext| {
        for _ in 0..2 {
            let more = cx.debug_bounds("output-more-plan").unwrap();
            cx.simulate_event(gpui_kit::ScrollEvent {
                position: body.center(),
                delta: gpui_kit::ScrollDelta::Pixels(point(
                    px(0.),
                    body.center().y - more.center().y,
                )),
                ..Default::default()
            });
            settle(cx);
        }
    };
    scroll_to_more(cx);
    click(cx, "output-more-plan");
    let all = cx.debug_bounds("output-doc-plan").unwrap().size.height;
    assert!(all > folded * 1.5, "{folded:?} {all:?}");
    scroll_to_more(cx);
    click(cx, "output-more-plan");
    let again = cx.debug_bounds("output-doc-plan").unwrap().size.height;
    assert!(again < all, "{again:?} {all:?}");
    assert!(sent(&service).is_empty());
}

#[gpui_kit::test]
fn a_proposal_section_is_a_document_too(cx: &mut TestAppContext) {
    let service = serve(planning(
        "approval",
        json!({"structured":{"proposal":{"sections":[
            {"title":"One","brief":"Overview","body":"## One\n\n- first"}]}}}),
    ));
    let (_, cx) = open(cx);
    shown(
        cx,
        &[
            "workflow-section-body",
            "output-doc-:section0",
            "workflow-save",
        ],
    );
    assert!(sent(&service).is_empty());
}

#[gpui_kit::test]
fn a_label_that_only_repeats_the_step_is_left_out(cx: &mut TestAppContext) {
    let service = serve(gate());
    let (_, cx) = open(cx);
    // The step is "Check": the output's name says something more.
    shown(cx, &["output-label-plan"]);
    service.borrow_mut().run = edit(gate(), |run| {
        run["seq"] = json!(4);
        run["run"]["template"]["nodes"][1]["label"] = json!("Review the plan");
    });
    settle(cx);
    shown(cx, &["output-plan"]);
    hidden(cx, &["output-label-plan"]);
}

#[gpui_kit::test]
fn finished_steps_share_one_row_and_the_goal_is_not_one(cx: &mut TestAppContext) {
    let service = serve(edit(gate(), |run| {
        run["attempts"] = json!({"outline":1,"draft":1});
        run["artifacts"] = json!({"draft":"Words","plan":"Draft text"});
        let nodes = run["run"]["template"]["nodes"].as_array_mut().unwrap();
        nodes.insert(
            0,
            json!({"id":"outline","label":"Outline","next":{"success":"draft"}}),
        );
    }));
    let (_, cx) = open(cx);
    click(cx, "fold-before");
    let at = |cx: &mut VisualTestContext, id: &'static str| {
        cx.debug_bounds(id)
            .unwrap_or_else(|| panic!("missing {id}"))
    };
    // With nothing to open and with something, the columns are the same.
    let (bare, full) = (at(cx, "fold-step-outline"), at(cx, "fold-step-draft"));
    assert_eq!(bare.size.height, full.size.height);
    assert_eq!(
        at(cx, "fold-step-outline-mark").left(),
        at(cx, "fold-step-draft-mark").left()
    );
    let text = at(cx, "fold-step-draft-name").left();
    assert_eq!(at(cx, "fold-step-outline-name").left(), text);
    assert_eq!(at(cx, "fold-goal-name").left(), text);
    shown(cx, &["fold-step-draft-chevron", "fold-goal-chevron"]);
    hidden(cx, &["fold-step-outline-chevron", "fold-goal-mark"]);
    // Opening moves no text.
    click(cx, "fold-step-draft");
    assert_eq!(at(cx, "fold-step-draft-name").left(), text);
    // Rows stand close, as one list.
    assert!(full.top() - bare.bottom() <= px(4.), "{bare:?} {full:?}");
    assert_eq!(name(cx, "fold-goal").as_deref(), Some("Your goal"));
    assert!(sent(&service).is_empty());
}

#[gpui_kit::test]
fn a_result_row_lines_up_with_the_sidebar_and_says_it_opens(cx: &mut TestAppContext) {
    let service = serve(gate());
    let (_, cx) = open(cx);
    let section = cx.debug_bounds("session-produced").unwrap();
    let label = cx.debug_bounds("session-open-0-text").unwrap();
    assert!(
        (label.left() - section.left()).abs() <= px(1.),
        "{label:?} {section:?}"
    );
    shown(cx, &["session-open-0-affordance"]);
    drop(service);
}

#[gpui_kit::test]
fn a_request_for_changes_is_asked_in_the_words_of_its_button(cx: &mut TestAppContext) {
    let service = serve(gate());
    let (view, cx) = open(cx);
    assert_eq!(
        name(cx, "session-changes").as_deref(),
        Some("Request changes")
    );
    decide(cx, "session-changes");
    assert_eq!(
        asked(&view, cx, gate()),
        (
            "What should change?".to_owned(),
            Some("Sending your note continues the run until it needs you.".to_owned())
        )
    );
    // One line of help over the field, and the other answers stay.
    let help = cx.debug_bounds("session-note-help").unwrap();
    assert!(help.size.height < px(28.), "{help:?}");
    shown(cx, &["workflow-note", "approved", "rejected"]);
    decide(cx, "session-back");
    assert_eq!(asked(&view, cx, gate()).0, "Do you approve this?");
    assert!(sent(&service).is_empty());
}

#[gpui_kit::test]
fn the_screen_still_asks_for_changes_in_its_own_words(cx: &mut TestAppContext) {
    let service = serve(gate());
    cx.update(gpui_kit::init);
    let (_, cx) = cx.add_window_view(|window, cx| WorkflowsView::new("/w".into(), window, cx));
    cx.simulate_resize(size(px(1200.), px(1800.)));
    settle(cx);
    assert_eq!(name(cx, "rework").as_deref(), Some("Ask for changes"));
    drop(service);
}

#[gpui_kit::test]
fn picking_nothing_says_to_tick_a_change_and_keeps_the_main_button_off(cx: &mut TestAppContext) {
    let picking = optimization("picking", "pick", json!({"list":"l"}));
    let service = serve(picking.clone());
    let (view, cx) = open(cx);
    shown(cx, &["opt-pick-disabled", "opt-pick-none"]);
    assert_eq!(
        asked(&view, cx, picking.clone()).1.as_deref(),
        Some("Select at least one change above.")
    );
    decide(cx, "opt-pick-disabled");
    assert!(sent(&service).is_empty());
    click(cx, "opt-proposal-p1");
    shown(cx, &["opt-pick"]);
    hidden(cx, &["opt-pick-disabled"]);
    assert_eq!(
        asked(&view, cx, picking).1.as_deref(),
        Some(
            "Each one is built and measured against the kept commit; only measured wins are kept."
        )
    );
    // With no change proposed there is nothing to tick.
    let empty = optimization("picking", "pick", json!({"list":"m","proposals":[]}));
    service.borrow_mut().run = edit(empty.clone(), |run| run["seq"] = json!(7));
    settle(cx);
    hidden(cx, &["opt-pick-disabled"]);
    assert_eq!(asked(&view, cx, empty).1, None);
}

#[gpui_kit::test]
fn the_thread_never_touches_the_dock(cx: &mut TestAppContext) {
    let service = serve(planned(&long_plan(60)));
    let (_, cx) = open(cx);
    for (rem, width) in [(16., 1200.), (16., 600.), (24., 520.)] {
        cx.update(|window, _| window.set_rem_size(px(rem)));
        cx.simulate_resize(size(px(width), px(900.)));
        settle(cx);
        if cx.debug_bounds("session-rail").is_none() {
            click(cx, "session-progress-toggle");
        }
        let body = cx.debug_bounds("workflows-body").unwrap();
        let dock = cx.debug_bounds("session-dock").unwrap();
        assert!(
            dock.top() - body.bottom() >= px(rem * 0.25),
            "{rem} {width}: {body:?} {dock:?}"
        );
    }
    drop(service);
}

#[gpui_kit::test]
fn a_session_shows_no_optimization_fact_it_was_not_told(cx: &mut TestAppContext) {
    // The run names no metric, noise, runs or place.
    let bare = optimization("running", "baseline", json!({}));
    let service = serve(bare.clone());
    let (_, cx) = open(cx);
    shown(cx, &["opt-card", "opt-stage", "opt-round"]);
    hidden(cx, &["opt-metric", "opt-target", "opt-measuring"]);
    service.borrow_mut().run = edit(bare, |run| {
        run["seq"] = json!(7);
        let o = &mut run["optimization"];
        o["target"] = json!("local");
        o["metric"] = json!({"unit":"ms","better":"lower"});
        o["runs"] = json!(3);
        o["maxNoisePct"] = json!(20);
    });
    settle(cx);
    shown(cx, &["opt-metric", "opt-target", "opt-measuring"]);
    let (_, cx) = cx.add_window_view(|window, cx| WorkflowsView::new("/w".into(), window, cx));
    cx.simulate_resize(size(px(1200.), px(1800.)));
    service.borrow_mut().run = optimization("running", "baseline", json!({}));
    settle(cx);
    // The Workflows screen is as before.
    shown(cx, &["opt-metric", "opt-target"]);
}

#[gpui_kit::test]
fn headings_inside_a_document_stay_below_the_steps(cx: &mut TestAppContext) {
    let service = serve(planned("# Title `x`"));
    let (_, cx) = open(cx);
    let heading = cx.debug_bounds("output-doc-plan").unwrap().size.height;
    service.borrow_mut().run = edit(planned("Title `x`"), |run| run["seq"] = json!(4));
    settle(cx);
    let words = cx.debug_bounds("output-doc-plan").unwrap().size.height;
    // The step's heading is 16 px; a document's largest is 15.
    assert!(heading <= words + px(3.), "{heading:?} {words:?}");
}

#[gpui_kit::test]
fn a_planning_file_is_a_document(cx: &mut TestAppContext) {
    let service = serve(planning(
        "approval",
        json!({"attempts":{"research":1},"fanouts":{"research":{"items":[
            {"name":"API","slug":"api","status":"done","artifact":"## Notes\n\n- one"}]}}}),
    ));
    let (_, cx) = open(cx);
    click(cx, "fold-before");
    click(cx, "fold-step-research");
    shown(cx, &["output-doc-research/api.md"]);
    assert!(sent(&service).is_empty());
}

#[gpui_kit::test]
fn a_proposals_phases_are_prose(cx: &mut TestAppContext) {
    let service = serve(planning(
        "approval",
        json!({"structured":{"proposal":{"sections":[],"phases":[
            {"id":"one","title":"Core","goal":"Keep the `order`.",
                "deliverables":["A **test**"]}]}}}),
    ));
    let (_, cx) = open(cx);
    shown(cx, &["phase-doc-0"]);
    assert!(sent(&service).is_empty());
}

#[gpui_kit::test]
fn questions_are_prose_marked_or_not(cx: &mut TestAppContext) {
    let service = serve(planning(
        "agent",
        json!({"questions":["Should `retry` be visible?","Why?"],
            "history":[{"question":"Is it **safe**?","answer":"Yes"}]}),
    ));
    let (_, cx) = open(cx);
    shown(cx, &["question-doc-0", "question-doc-1"]);
    hidden(cx, &["asked-doc-0"]);
    click(cx, "fold-goal");
    shown(cx, &["asked-doc-0"]);
    assert!(sent(&service).is_empty());
}

#[gpui_kit::test]
fn the_findings_of_a_step_are_a_document(cx: &mut TestAppContext) {
    let service = serve(edit(gate(), |run| {
        run["artifacts"] = json!({"review":"raw"});
        run["structured"] = json!({"review":{"findings":[
            {"severity":"blocking","where":"src/a_b.rs","problem":"Calls `drop` twice",
                "fix":"Call it once"}]}});
    }));
    let (_, cx) = open(cx);
    // No output is named by the gate, so the results start open.
    shown(cx, &["output-doc-review"]);
    assert!(sent(&service).is_empty());
}

#[gpui_kit::test]
fn an_implementations_problem_question_and_findings_are_prose(cx: &mut TestAppContext) {
    let service = serve(edit(implementation(), |run| {
        let i = &mut run["implementation"];
        i["status"] = json!("asking");
        i["question"] = json!({"id":"q","kind":"checks","reason":"Fails:\n\n- `make test`"});
        i["problem"] = json!("Task `a` and `b` overlap.");
        i["reviews"] = json!({"race":[{"severity":"note","where":"src/a",
            "problem":"A `race`","fix":"Add a lock"}]});
        i.as_object_mut().unwrap().remove("offer");
    }));
    let (_, cx) = open(cx);
    shown(
        cx,
        &[
            "impl-problem-doc-0",
            "impl-question-doc-0",
            "impl-finding-doc-race-0",
        ],
    );
    // The dock's bounded copy of the question reads the same.
    let dock = cx.debug_bounds("session-dock").unwrap();
    let asked = cx
        .debug_bounds("impl-asked-doc-0")
        .expect("the dock's copy");
    assert!(dock.contains(&asked.origin), "{dock:?} {asked:?}");
    assert!(sent(&service).is_empty());
}

#[gpui_kit::test]
fn a_benchmarks_proposals_are_prose_and_their_links_tick_nothing(cx: &mut TestAppContext) {
    let service = serve(optimization(
        "picking",
        "pick",
        json!({"list":"l","proposals":[{"id":"p1","title":"Cache","files":["src/a"],
            "mechanism":"[docs](https://example.com/m)",
            "findings":[{"citation":"src/a:1","claim":"Parsed `twice`"}],
            "killCriteria":{"text":"No **gain**"}}],
            "rejected":[{"title":"Rewrite","reason":"No `finding` confirms it"}]}),
    ));
    let (_, mut cx) = open_window(cx);
    let cx = &mut cx;
    shown(cx, &["opt-mechanism-doc-p1", "opt-fail-doc-p1"]);
    click(cx, "opt-not-offered");
    shown(cx, &["opt-rejected-doc-0"]);
    // The claims are under the card's evidence.
    click(cx, "detail-evidence-p1");
    shown(cx, &["claim-doc-p1-0"]);
    let link = cx.debug_bounds("opt-mechanism-doc-p1").unwrap();
    cx.simulate_click(
        point(link.left() + px(8.), link.top() + px(10.)),
        Modifiers::none(),
    );
    settle(cx);
    // Asked first, with the address.
    assert_eq!(cx.opened_url(), None);
    cx.simulate_keystrokes("enter");
    settle(cx);
    assert_eq!(cx.opened_url().as_deref(), Some("https://example.com/m"));
    // Following the link picks nothing.
    shown(cx, &["opt-pick-disabled"]);
    assert!(sent(&service).is_empty());
}

#[gpui_kit::test]
fn a_benchmarks_results_and_question_are_prose(cx: &mut TestAppContext) {
    let service = serve(optimization(
        "asking",
        "build",
        json!({"question":{"id":"q1","kind":"service","reason":"Stopped at `merge`."},
            "changes":[{"id":"p1","decision":"lost","checks":"passed","units":[],
                "reason":"Slower on `parse`.","findings":[{"reviewer":"race","where":"src/a",
                    "problem":"A `race`","fix":"Lock it"}]}]}),
    ));
    let (_, cx) = open(cx);
    shown(
        cx,
        &[
            "opt-reason-doc-opt-0",
            "opt-finding-doc-opt-0-0",
            "opt-question-doc-0",
            "opt-asked-doc-0",
        ],
    );
    assert!(sent(&service).is_empty());
}

#[gpui_kit::test]
fn a_review_comment_and_why_it_was_not_fixed_are_prose(cx: &mut TestAppContext) {
    let service = serve(edit(local_review("review"), |run| {
        run["fixes"] = json!([{"run":"f","status":"completed","comments":[
            {"id":1,"state":"not_addressed","text":"The `lock` is elsewhere."}]}]);
    }));
    service.borrow_mut().rows = json!([{"id":1,"revision":1,"state":"draft","severity":"major",
        "title":"Subtracts","body":"Uses `-` for **addition**.","roles":[],"history":[],
        "placement":{}}]);
    let (_, cx) = open(cx);
    shown(cx, &["comment-doc-1-0", "fix-reason-doc-1"]);
    assert!(sent(&service).is_empty());
}

/// What the person consents to publish stays exactly as written.
#[gpui_kit::test]
fn the_body_to_publish_keeps_its_source(cx: &mut TestAppContext) {
    let service = serve(edit(gate(), |run| {
        run["artifacts"] = json!({});
        run["run"]["node"] = json!("open-pr");
        run["run"]["template"] = json!({"entry":"open-pr","limits":{"maxAttemptsPerNode":3},
            "nodes":[{"id":"open-pr","type":"approval","next":{"publish":"publish",
                "rejected":"end"}},
                {"id":"publish","type":"publish","next":{"success":"end"}},{"id":"end"}]});
        run["publication"] = json!({"host":"github.com","repo":"a/b","remote":"origin",
            "branch":"topic","head":"abc","base":"main","title":"**Test**","draft":true,
            "commits":1,"review":"skip","bodySha256":"digest"});
        run["publicationHash"] = json!("shown");
        run["publicationBody"] = json!("# Body with `code`");
    }));
    let (view, cx) = open(cx);
    hidden(cx, &["output-doc-:body"]);
    // One click from the formatted view: the switch's second choice.
    let switch = cx.debug_bounds("publication-view").expect("the switch");
    cx.simulate_click(
        point(switch.right() - px(12.), switch.center().y),
        Modifiers::none(),
    );
    settle(cx);
    shown(cx, &["workflow-publication-body"]);
    hidden(cx, &["publication-body-doc-body"]);
    view.read_with(cx, |v, cx| {
        assert_eq!(
            v.artifacts[":body"].read(cx).value().as_ref(),
            "# Body with `code`"
        );
    });
    assert!(sent(&service).is_empty());
}

/// A run with a repository, attempts and a history.
fn detailed() -> Value {
    edit(gate(), |run| {
        run["seq"] = json!(3);
        run["attempts"] = json!({"draft":2});
        run["run"]["template"]["version"] = json!(1);
        run["run"]["repository"] = json!({"root":"/code/sirius","head":COMMIT,"branch":"main",
            "commonDir":"/primary/.git"});
    })
}

#[gpui_kit::test]
fn run_details_close_the_sidebar_and_word_each_fact(cx: &mut TestAppContext) {
    let service = serve(detailed());
    let events = json!([{"seq":1,"kind":"success"},{"seq":2,"kind":"rework"},
        {"seq":3,"kind":"warped"}]);
    service.borrow_mut().events = events.clone();
    let (view, mut cx) = open_window(cx);
    let cx = &mut cx;
    // Not in the thread, and closed until asked for.
    hidden(
        cx,
        &[
            "workflow-details",
            "workflow-events",
            "about-folder",
            "about-history",
        ],
    );
    let rail = cx.debug_bounds("session-rail").unwrap();
    let fold = cx.debug_bounds("about-fold").unwrap();
    assert!(rail.contains(&fold.center()));
    assert!(fold.top() >= cx.debug_bounds("session-produced").unwrap().bottom());
    click(cx, "about-fold");
    shown(
        cx,
        &[
            "about-folder",
            "about-started",
            "about-common",
            "about-workflow",
            "about-attempts",
            "about-history",
            "about-copy",
        ],
    );
    let snapshot: gentle_core::workflows::Snapshot = serde_json::from_value(detailed()).unwrap();
    let events: Vec<gentle_core::workflows::Event> = serde_json::from_value(events).unwrap();
    let facts: Vec<(&str, Vec<String>)> = view.read_with(cx, |v, cx| {
        v.about(&snapshot, &events, cx)
            .into_iter()
            .map(|fact| (fact.id, [vec![fact.label], fact.lines].concat()))
            .collect()
    });
    let said = |id, lines: &[&str]| (id, lines.iter().map(|l| l.to_string()).collect::<Vec<_>>());
    assert_eq!(
        facts,
        [
            said("about-folder", &["Folder", "/code/sirius"]),
            said("about-started", &["Started from", "main at 0123456789ab"]),
            said("about-common", &["Common Git directory", "/primary/.git"]),
            said("about-workflow", &["Workflow", "Text draft, version 1"]),
            said("about-run", &["Run", "a"]),
            said("about-attempts", &["Attempts", "Draft: 2"]),
            said(
                "about-history",
                &[
                    "History",
                    "Draft: finished",
                    "Check: changes requested",
                    "warped"
                ]
            ),
        ]
    );
    // What is copied is what the fold shows, with the commit in full.
    click(cx, "about-copy");
    let copied = cx
        .update(|_, cx| cx.read_from_clipboard().and_then(|item| item.text()))
        .unwrap();
    assert_eq!(
        copied,
        format!(
            "Folder: /code/sirius\nStarted from: main at {COMMIT}\n\
             Common Git directory: /primary/.git\nWorkflow: Text draft, version 1\n\
             Run: a\nAttempts: Draft: 2\nHistory:\n  Draft: finished\n  \
             Check: changes requested\n  warped"
        )
    );
    click(cx, "about-fold");
    hidden(cx, &["about-folder"]);
    // A narrow pane keeps it inside Progress.
    cx.simulate_resize(size(px(600.), px(1400.)));
    settle(cx);
    hidden(cx, &["about-fold"]);
    click(cx, "session-progress-toggle");
    shown(cx, &["about-fold"]);
    assert!(sent(&service).is_empty());
}

#[gpui_kit::test]
fn run_details_keep_the_tasks_and_their_reasons(cx: &mut TestAppContext) {
    let tasked = edit(detailed(), |run| {
        run["fanouts"] = json!({"draft":{"items":[
            {"name":"API","status":"failed","attempts":3,"reason":"timeout",
                "activity":[[{"name":"repo_read","path":"src/a.rs"}]]}]}});
    });
    let service = serve(tasked.clone());
    let (view, cx) = open(cx);
    // The warning to decide by stays outside the fold.
    shown(cx, &["workflow-failures"]);
    click(cx, "about-fold");
    shown(cx, &["about-jobs"]);
    let snapshot: gentle_core::workflows::Snapshot = serde_json::from_value(tasked).unwrap();
    view.read_with(cx, |v, cx| {
        let facts = v.about(&snapshot, &[], cx);
        let tasks = facts.iter().find(|fact| fact.id == "about-jobs").unwrap();
        assert_eq!(
            tasks.lines,
            [
                "API · Failed · Attempts: 3",
                "timeout",
                "Reading src/a.rs · 1 file read · 0 searches"
            ]
        );
    });
    assert!(sent(&service).is_empty());
}

fn finished_gate() -> Value {
    edit(gate(), |run| {
        run["artifacts"] = json!({"draft":"What the draft wrote","plan":"Draft text"});
    })
}

#[gpui_kit::test]
fn what_came_before_is_one_line_until_it_is_asked_for(cx: &mut TestAppContext) {
    let service = serve(finished_gate());
    let (_, cx) = open(cx);
    hidden(
        cx,
        &[
            "fold-goal",
            "fold-step-draft",
            "fold-before-body",
            "fold-before-hide",
        ],
    );
    shown(cx, &["fold-before", "fold-before-show", "output-plan"]);
    let before = cx.debug_bounds("fold-before").unwrap();
    assert!(before.bottom() <= cx.debug_bounds("session-current").unwrap().top());
    assert_eq!(
        name(cx, "fold-before").as_deref(),
        Some("Before this: your goal, 1 answer, 1 note and 1 output")
    );
    click(cx, "fold-before");
    shown(cx, &["fold-before-hide", "fold-goal", "fold-step-draft"]);
    // Each row inside still opens on its own.
    hidden(cx, &["session-input", "output-draft"]);
    click(cx, "fold-step-draft");
    shown(cx, &["output-draft"]);
    // Polls and a resize leave the choice.
    cx.simulate_resize(size(px(700.), px(1800.)));
    settle(cx);
    shown(cx, &["fold-goal", "output-draft"]);
    click(cx, "fold-before");
    hidden(cx, &["fold-goal", "output-draft"]);
    assert!(sent(&service).is_empty());
}

#[gpui_kit::test]
fn the_grouped_line_counts_only_what_the_run_holds(cx: &mut TestAppContext) {
    let bare = edit(gate(), |run| {
        run["history"] = json!([]);
        run["notes"] = json!([]);
        run["artifacts"] = json!({"plan":"Draft text"});
    });
    let service = serve(bare.clone());
    let (_, cx) = open(cx);
    // With nothing to count, the finished steps are named.
    assert_eq!(
        name(cx, "fold-before").as_deref(),
        Some("Before this: your goal and Draft")
    );
    service.borrow_mut().run = edit(planning("approval", json!({})), |run| {
        run["seq"] = json!(4);
        run["attempts"] = json!({"research":1});
        run["history"] = json!([{"question":"Why?","answer":"a"},{"question":"How?","answer":"b"}]);
        run["fanouts"] = json!({"research":{"items":[
            {"name":"API","slug":"api","status":"done","artifact":"One"}]}});
    });
    settle(cx);
    assert_eq!(
        name(cx, "fold-before").as_deref(),
        Some("Before this: your goal, 2 answers and 1 research note")
    );
    // At the first step there is only a one-line goal, which the title says.
    service.borrow_mut().run = edit(bare, |run| {
        run["seq"] = json!(5);
        run["attempts"] = json!({});
        run["run"]["node"] = json!("draft");
        run["run"]["status"] = json!("running");
    });
    settle(cx);
    hidden(cx, &["session-input", "fold-before", "fold-goal"]);
}

#[gpui_kit::test]
fn an_ended_run_leads_with_its_last_output(cx: &mut TestAppContext) {
    let service = serve(edit(gate(), |run| {
        run["run"]["status"] = json!("completed");
        run["run"]["node"] = json!("end");
        run["artifacts"] = json!({"draft":"What the draft wrote"});
    }));
    let (_, cx) = open(cx);
    let current = cx.debug_bounds("session-current").unwrap();
    let output = cx.debug_bounds("output-draft").expect("the final output");
    assert!(current.contains(&output.center()));
    assert!(cx.debug_bounds("fold-before").unwrap().bottom() <= output.top());
    hidden(cx, &["fold-goal"]);
    assert!(sent(&service).is_empty());
}

#[gpui_kit::test]
fn a_result_opens_the_group_and_its_row(cx: &mut TestAppContext) {
    let service = serve(finished_gate());
    let (_, cx) = open(cx);
    // At a gate, what no step made waits in the group with the rest.
    service.borrow_mut().run = edit(finished_gate(), |run| {
        run["seq"] = json!(4);
        run["artifacts"]["stray"] = json!("Nobody says who");
    });
    settle(cx);
    hidden(cx, &["fold-results", "fold-goal"]);
    // The results, then the answers.
    click(cx, "session-open-0");
    shown(cx, &["fold-goal", "output-draft"]);
    click(cx, "fold-before");
    click(cx, "session-open-3");
    shown(cx, &["session-answer"]);
    assert!(sent(&service).is_empty());
}

/// The text a press on the code block's Copy puts on the clipboard.
fn copy_code(cx: &mut VisualTestContext) -> Option<String> {
    cx.write_to_clipboard(gpui_kit::ClipboardItem::new_string("before".into()));
    let at = cx
        .debug_bounds("code-copy")
        .expect("its copy button")
        .center();
    cx.simulate_click(at, Modifiers::none());
    settle(cx);
    cx.update(|_, cx| cx.read_from_clipboard().and_then(|item| item.text()))
}

#[gpui_kit::test]
fn a_documents_code_block_is_copied_as_it_is_shown(cx: &mut TestAppContext) {
    let service = serve(planned("# Run\n\n```sh\ncargo te\u{202e}st\n```\n"));
    let (_, mut cx) = open_window(cx);
    shown(&mut cx, &["output-doc-plan"]);
    assert_eq!(copy_code(&mut cx).as_deref(), Some("cargo te\u{fffd}st"));
    assert!(sent(&service).is_empty());
}

#[gpui_kit::test]
fn copying_code_inside_a_choice_ticks_nothing(cx: &mut TestAppContext) {
    let service = serve(optimization(
        "picking",
        "pick",
        json!({"list":"l","proposals":[{"id":"p1","title":"Cache","files":["src/a"],
            "mechanism":"Run:\n\n```sh\nmake bench\n```"}]}),
    ));
    let (_, mut cx) = open_window(cx);
    assert_eq!(copy_code(&mut cx).as_deref(), Some("make bench"));
    hidden(&mut cx, &["opt-picked-p1"]);
    shown(&mut cx, &["opt-pick-disabled"]);
    assert!(sent(&service).is_empty());
}
