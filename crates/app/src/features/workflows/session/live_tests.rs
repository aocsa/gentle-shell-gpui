//! What a run on a real machine showed: a pick that looked ignored, a state
//! that claimed work, options lost in a sentence and a thread left mid-page.
use super::reading::name;
use super::*;
use gpui_kit::{MouseButton, MouseDownEvent, MouseUpEvent, PlatformInput, point};

fn long(lines: usize) -> String {
    (0..lines)
        .map(|n| format!("- Line {n} of the text.\n\n"))
        .collect()
}

/// A workflow at `node`, showing `notes` as that step's output.
fn stepped(seq: u64, node: &str, status: &str, notes: &str) -> Value {
    // The gate reviews what "draft" is named after; a step shows its own.
    let output = if node == "gate" { "draft" } else { node };
    json!({"id":"a","seq":seq,"attempts":{"draft":1},"artifacts":{output:notes},
        "attempt":(status == "running").then_some("x"),
        "history":[{"question":"Why?","answer":"Because"}],
        "run":{"goal":"Goal a","status":status,"node":node,"template":{
            "name":"Text draft","entry":"draft","limits":{"maxAttemptsPerNode":3},"nodes":[
            {"id":"draft","type":"agent","label":"Draft","next":{"success":"check-the-notes"}},
            {"id":"check-the-notes","type":"agent","next":{"success":"gate"}},
            {"id":"gate","type":"approval","label":"Check","input":"draft",
                "next":{"approved":"end","rejected":"end"}},
            {"id":"end","type":"terminal"}]}}})
}

/// How far under the top of the thread the step's heading is.
fn under_top(cx: &mut VisualTestContext) -> f32 {
    let body = cx.debug_bounds("workflows-body").unwrap();
    let heading = cx.debug_bounds("session-step-heading").unwrap();
    f32::from(heading.top() - body.top())
}

fn scrolled(view: &Entity<WorkflowsView>, cx: &mut VisualTestContext) -> f32 {
    view.read_with(cx, |v, _| f32::from(v.body_scroll.offset().y))
}

fn scroll_to(view: &Entity<WorkflowsView>, cx: &mut VisualTestContext, y: f32) {
    view.update(cx, |v, cx| {
        v.body_scroll.set_offset(point(px(0.), px(y)));
        cx.notify();
    });
    settle(cx);
}

#[gpui_kit::test]
fn a_new_step_starts_at_its_top_and_a_poll_leaves_the_thread_alone(cx: &mut TestAppContext) {
    let service = serve(stepped(3, "draft", "running", &long(60)));
    let (view, cx) = open(cx);
    cx.simulate_resize(size(px(1200.), px(700.)));
    settle(cx);
    scroll_to(&view, cx, -600.);
    assert_eq!(scrolled(&view, cx), -600.);
    // The same step, with more to say.
    service.borrow_mut().run = stepped(4, "draft", "running", &long(80));
    settle(cx);
    assert_eq!(scrolled(&view, cx), -600.);

    // The next step, still working: from its top, though it has little to show.
    service.borrow_mut().run = stepped(5, "check-the-notes", "running", "Short.");
    settle(cx);
    assert!((0. ..=16.).contains(&under_top(cx)), "{}", under_top(cx));

    scroll_to(&view, cx, 0.);
    // Its gate, with a long document that is parsed away from the window.
    service.borrow_mut().run = stepped(6, "gate", "waiting_approval", &long(400));
    settle(cx);
    assert!((0. ..=16.).contains(&under_top(cx)), "{}", under_top(cx));

    scroll_to(&view, cx, -900.);
    service.borrow_mut().run = stepped(7, "gate", "waiting_approval", &long(400));
    settle(cx);
    assert_eq!(scrolled(&view, cx), -900.);
    assert!(sent(&service).is_empty());
}

#[gpui_kit::test]
fn a_long_document_that_arrives_at_the_gate_starts_at_the_top(cx: &mut TestAppContext) {
    let service = serve(stepped(3, "draft", "running", &long(60)));
    let (view, cx) = open(cx);
    cx.simulate_resize(size(px(1200.), px(700.)));
    settle(cx);
    scroll_to(&view, cx, -500.);
    service.borrow_mut().run = stepped(4, "gate", "waiting_approval", &long(400));
    settle(cx);
    assert!((0. ..=16.).contains(&under_top(cx)), "{}", under_top(cx));
    assert!(sent(&service).is_empty());
}

#[gpui_kit::test]
fn the_state_says_when_the_run_waits_to_be_told_to_go_on(cx: &mut TestAppContext) {
    let idle = planning("agent", json!({"nextTurns":1}));
    let idle = edit(idle, |run| run["run"]["status"] = json!("running"));
    let service = serve(idle.clone());
    let (_, cx) = open(cx);
    shown(cx, &["run-state-ready", "runs.step"]);
    hidden(cx, &["run-state-running"]);
    service.borrow_mut().run = edit(idle, |run| {
        run["attempt"] = json!("x");
        run["seq"] = json!(4);
    });
    settle(cx);
    shown(cx, &["run-state-running"]);
    hidden(cx, &["run-state-ready"]);
    assert!(sent(&service).is_empty());
}

const ASKED: &str = "How should old files be read? (a) Read both formats for one release \
    (recommended); (b) migrate them on start; (c) ignore them.";

fn answer(view: &Entity<WorkflowsView>, cx: &mut VisualTestContext, n: usize) -> String {
    view.read_with(cx, |v, cx| {
        v.planning.fields[n].0.read(cx).value().to_string()
    })
}

#[gpui_kit::test]
fn a_question_with_options_offers_them_and_sends_only_what_the_person_does(
    cx: &mut TestAppContext,
) {
    let plain = "Should we take (a) or (b)?";
    let service = serve(planning("agent", json!({"questions":[ASKED, plain]})));
    let (view, cx) = open(cx);
    shown(
        cx,
        &[
            "ask-0-question",
            "ask-0-option-0-card",
            "ask-0-option-0-letter",
            "ask-0-option-1-card",
            "ask-0-option-2-card",
            "ask-0-option-0-recommended",
            "detail-ask-0",
        ],
    );
    hidden(
        cx,
        &[
            "ask-0-option-1-recommended",
            "ask-0-option-0-picked",
            "detail-ask-0-body",
            "ask-1-option-0-card",
            "detail-ask-1",
        ],
    );
    click(cx, "ask-0-option-1");
    assert_eq!(answer(&view, cx, 0), "migrate them on start");
    assert_eq!(answer(&view, cx, 1), "");
    shown(cx, &["ask-0-option-1-picked"]);
    click(cx, "ask-0-option-0");
    assert_eq!(answer(&view, cx, 0), "Read both formats for one release");
    hidden(cx, &["ask-0-option-1-picked"]);
    // Pressing it again keeps it.
    click(cx, "ask-0-option-0");
    assert_eq!(answer(&view, cx, 0), "Read both formats for one release");
    // What was picked is kept like anything typed, if the pane is closed.
    {
        let (other, window) = cx.add_window_view(|window, cx| {
            let host = crate::features::workflows::Host::local();
            WorkflowsView::session(host, "/w".into(), Some("a".into()), false, window, cx)
        });
        settle(window);
        assert_eq!(
            answer(&other, window, 0),
            "Read both formats for one release"
        );
    }
    // The whole question is still there to read.
    click(cx, "detail-ask-0");
    shown(cx, &["detail-ask-0-body"]);
    assert!(sent(&service).is_empty());

    // The field stays the answer: what is in it is what is sent.
    write(&view, cx, "planning", "Read both, then drop the old one");
    hidden(cx, &["ask-0-option-0-picked"]);
    cx.update(|window, cx| {
        view.update(cx, |v, cx| {
            let second = v.planning.fields[1].0.clone();
            second.update(cx, |s, cx| s.set_value("a".to_owned(), window, cx));
            cx.notify();
        })
    });
    settle(cx);
    decide(cx, "answers.submit");
    assert_eq!(
        sent(&service),
        one(
            "answers.submit",
            json!({"id":"a","seq":3,"answers":["Read both, then drop the old one","a"]})
        )
    );
}

/// A service with two templates, for a session that has no run yet.
fn templates() {
    fake::set(move |method, params| {
        let template = |step: &str| {
            json!({"entry":step,"limits":{"maxAttemptsPerNode":3},"nodes":[
                {"id":step,"type":"agent","next":{"success":"end"}},{"id":"end"}]})
        };
        Ok(match method {
            "templates.catalog" => json!([{"slug":"first","version":1,"builtin":false},
                {"slug":"second","version":1,"builtin":false}]),
            "templates.get" => template(params["slug"].as_str().unwrap_or("first")),
            "runs.list" => json!([]),
            _ => return Err(Error::Invalid),
        })
    });
}

/// A press that lets nothing answer it yet.
fn press_unanswered(cx: &mut VisualTestContext, id: &'static str) {
    let position = cx.debug_bounds(id).unwrap().center();
    cx.update(|window, cx| {
        let button = MouseButton::Left;
        window.dispatch_event(
            PlatformInput::MouseDown(MouseDownEvent {
                button,
                position,
                click_count: 1,
                ..Default::default()
            }),
            cx,
        );
        window.dispatch_event(
            PlatformInput::MouseUp(MouseUpEvent {
                button,
                position,
                click_count: 1,
                ..Default::default()
            }),
            cx,
        );
    });
    cx.update(|window, cx| {
        _ = window.draw(cx);
    });
}

#[gpui_kit::test]
fn a_picked_template_shows_at_once_and_says_it_is_loading(cx: &mut TestAppContext) {
    templates();
    cx.update(gpui_kit::init);
    let (_, cx) = cx.add_window_view(|window, cx| {
        let host = crate::features::workflows::Host::local();
        WorkflowsView::session(host, "/w".into(), None, false, window, cx)
    });
    cx.simulate_resize(size(px(1200.), px(1800.)));
    settle(cx);
    shown(cx, &["template-picked-first"]);
    press_unanswered(cx, "template-second");
    shown(
        cx,
        &[
            "template-picked-second",
            "template-loading",
            "start-disabled",
        ],
    );
    hidden(cx, &["template-picked-first"]);
    settle(cx);
    shown(cx, &["template-picked-second"]);
    hidden(cx, &["template-loading"]);
}

/// A Planning run of the imported template's shape, at its last gate, with
/// made-up content.
fn proposed() -> Value {
    let agent = |id: &str, next: &str| json!({"id":id,"type":"agent","next":{"success":next}});
    let nodes = json!([
        agent("clarify", "topics-confirm"),
        {"id":"topics-confirm","type":"items","label":"Topics","input":"draft",
            "next":{"confirmed":"research","rejected":"cancelled"}},
        {"id":"research","type":"fanout","input":"topics","next":{"success":"architect"}},
        agent("architect", "design"),
        {"id":"design","type":"fanout","next":{"success":"diagram-second-pass"}},
        agent("diagram-second-pass", "proposal"),
        agent("proposal", "accept"),
        {"id":"accept","type":"approval","input":"proposal",
            "next":{"approved":"done","rework":"proposal","cancel":"cancelled"}},
        {"id":"done","type":"terminal"},{"id":"cancelled","type":"terminal"}]);
    let sections: Vec<_> = ["summary", "problem", "design", "api"]
        .iter()
        .enumerate()
        .map(|(n, id)| {
            json!({"path":format!("p/0{n}-{id}.md"),"id":id,"seq":n + 1,"diagrams":[],
                "title":format!("Part {id}"),"brief":"What it covers",
                "body":format!("## Part {id}\n\n- Do **this**.")})
        })
        .collect();
    let files: Value = sections
        .iter()
        .map(|s| {
            let path = s["path"].as_str().unwrap();
            let path = format!(".ai-helper/planning/proposal/sections/{path}");
            (path, s["body"].clone())
        })
        .collect::<serde_json::Map<_, _>>()
        .into();
    let topics = r#"[{"name":"Rename a field","complexity":"simple"}]"#;
    json!({"id":"a","seq":40,"nextTurns":0,
        "attempts":{"clarify":1,"research":1,"architect":1,"design":1,
            "diagram-second-pass":1,"proposal":1},
        "artifacts":{"draft":topics,"topics":topics,"research":topics,
            "architecture":"# Architecture\n\nOne module.","api":"# API\n\nOne call.",
            "diagrams":"{}","additional":"{}","proposal":"summary, problem, design, api"},
        "history":[{"node":"clarify","question":"Why?","answer":"Because"},
            {"node":"clarify","question":"When?","answer":"Now"}],
        "structured":{"proposal":{"files":files,"sections":sections,"phases":[]}},
        "fanouts":{
            "research":{"items":[{"status":"failed","slug":"old","role":"researcher_simple"},
                {"status":"done","slug":"rename-it","role":"researcher_simple",
                    "artifact":"# Notes\n\nFound."}]},
            "design":{"items":[
                {"status":"done","slug":"api","role":"api_designer","artifact":"# API\n\nOne call."},
                {"status":"done","slug":"diagrams","role":"diagram","artifact":"{}"}]}},
        "run":{"goal":"Rename a field","status":"waiting_approval","node":"accept",
            "template":{"name":"Planning","planning":true,"entry":"clarify",
                "limits":{"maxAttemptsPerNode":3},"nodes":nodes}}})
}

/// The sidebar's results, and whether each opens.
fn results(view: &Entity<WorkflowsView>, cx: &mut VisualTestContext, run: &Value) -> Vec<String> {
    let snapshot = serde_json::from_value(run.clone()).unwrap();
    view.read_with(cx, |v, cx| {
        let sections = v.sidebar_sections(&snapshot, &[], cx);
        let produced = sections.iter().find(|s| s.id == "session-produced");
        produced.map_or_else(Vec::new, |s| {
            s.rows.iter().map(|row| row.text.clone()).collect()
        })
    })
}

/// The heading comes right under the line of what came before, and the
/// sections right under it.
fn leads(cx: &mut VisualTestContext) {
    let before = cx.debug_bounds("fold-before").expect("the earlier line");
    let heading = cx.debug_bounds("session-step-heading").expect("a heading");
    let body = cx.debug_bounds("workflow-section-body").expect("a section");
    assert!(
        heading.top() - before.bottom() <= px(40.),
        "{before:?} {heading:?}"
    );
    assert!(body.top() > heading.bottom(), "{heading:?} {body:?}");
    let pane = cx.debug_bounds("workflows-body").unwrap();
    assert!(body.top() < pane.bottom(), "{body:?} {pane:?}");
}

#[gpui_kit::test]
fn a_planning_gate_shows_the_proposal_and_folds_everything_else(cx: &mut TestAppContext) {
    let service = serve(proposed());
    let (view, cx) = open(cx);
    cx.simulate_resize(size(px(1200.), px(900.)));
    settle(cx);
    leads(cx);
    hidden(
        cx,
        &[
            "fold-results",
            "fold-before-body",
            "output-architecture.md",
            "output-draft",
            "output-additional",
        ],
    );
    assert_eq!(
        name(cx, "fold-before").as_deref(),
        Some("Before this: your goal, 2 answers, 1 research note and 4 outputs")
    );
    // Everything is still there, folded.
    click(cx, "fold-before");
    shown(cx, &["fold-before-results"]);
    hidden(cx, &["output-architecture.md"]);
    click(cx, "fold-before-results");
    shown(
        cx,
        &["output-architecture.md", "output-draft", "output-topics"],
    );
    hidden(cx, &["output-additional", "output-diagrams"]);
    click(cx, "fold-before");
    let listed = results(&view, cx, &proposed());
    assert_eq!(
        listed,
        [
            "Design",
            "Architecture",
            "Draft",
            "Research",
            "Topics",
            "Proposal sections: 4",
            "Your answers: 2"
        ]
    );
    // And the sidebar opens it where it is folded.
    let snapshot = serde_json::from_value(proposed()).unwrap();
    let target = view.read_with(cx, |v, _| v.output_target(&snapshot, &[], "topics"));
    view.update(cx, |v, cx| {
        v.show_result(&target.unwrap());
        cx.notify();
    });
    settle(cx);
    shown(cx, &["output-topics"]);
    assert!(sent(&service).is_empty());
}

#[gpui_kit::test]
fn an_ended_planning_run_shows_its_proposal_first(cx: &mut TestAppContext) {
    let service = serve(edit(proposed(), |run| {
        run["run"]["status"] = json!("completed");
        run["run"]["node"] = json!("done");
    }));
    let (_, cx) = open(cx);
    shown(cx, &["fold-before", "workflow-section-body"]);
    hidden(
        cx,
        &["fold-results", "output-architecture.md", "output-draft"],
    );
    let before = cx.debug_bounds("fold-before").unwrap();
    let body = cx.debug_bounds("workflow-section-body").unwrap();
    assert!(
        body.top() - before.bottom() <= px(300.),
        "{before:?} {body:?}"
    );
    click(cx, "fold-before");
    shown(cx, &["fold-before-results"]);
    assert!(sent(&service).is_empty());
}

#[gpui_kit::test]
fn a_gate_with_one_output_is_as_it_was(cx: &mut TestAppContext) {
    let service = serve(gate());
    let (view, cx) = open(cx);
    shown(cx, &["fold-before", "session-step-heading", "output-plan"]);
    hidden(cx, &["fold-results"]);
    assert_eq!(
        name(cx, "fold-before").as_deref(),
        Some("Before this: your goal, 1 answer and 1 note")
    );
    click(cx, "fold-before");
    hidden(cx, &["fold-before-results"]);
    assert_eq!(results(&view, cx, &gate())[0], "Plan");
    assert!(sent(&service).is_empty());
}

#[gpui_kit::test]
fn an_output_with_nothing_in_it_is_listed_nowhere(cx: &mut TestAppContext) {
    let empty = edit(gate(), |run| {
        run["artifacts"] = json!({"plan":"Draft text","object":"{}","list":" [ ] ",
            "none":"null","blank":" \n","files":"{\"files\":{}}"});
    });
    let service = serve(empty.clone());
    let (view, cx) = open(cx);
    hidden(
        cx,
        &[
            "fold-results",
            "output-object",
            "output-list",
            "output-none",
            "output-blank",
            "output-files",
        ],
    );
    assert_eq!(view.read_with(cx, |v, _| v.artifacts.len()), 1);
    assert_eq!(results(&view, cx, &empty), ["Plan", "Your answers: 1"]);
    assert!(sent(&service).is_empty());
}

/// A Planning document is its gate's input by its file's name.
#[gpui_kit::test]
fn a_planning_gate_leads_with_the_document_it_names(cx: &mut TestAppContext) {
    let service = serve(edit(proposed(), |run| {
        run["run"]["template"]["nodes"][7]["input"] = json!("architecture");
        run["structured"] = json!({});
    }));
    let (_, cx) = open(cx);
    shown(cx, &["output-architecture.md", "fold-before"]);
    hidden(cx, &["fold-results", "output-draft"]);
    assert!(sent(&service).is_empty());
}
