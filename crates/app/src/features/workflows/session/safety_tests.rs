//! What an agent writes cannot open anything unseen or take the app down, and
//! what a person must see or press before deciding is never out of reach.
use super::*;
use gentle_core::workflows::nesting::MAX_NESTING;
use gpui_kit::component::WindowExt as _;

fn dialog(cx: &mut VisualTestContext) -> bool {
    cx.update(|window, cx| window.has_active_dialog(cx))
}

/// Presses the link that starts the output.
fn press_link(cx: &mut VisualTestContext) {
    let document = cx.debug_bounds("output-doc-plan").unwrap();
    cx.simulate_click(
        point(document.left() + px(34.), document.top() + px(31.)),
        Modifiers::none(),
    );
    settle(cx);
}

#[gpui_kit::test]
fn only_web_and_email_links_can_be_opened(cx: &mut TestAppContext) {
    let service = serve(planned("[docs](https://example.com/docs)"));
    let (_, mut cx) = open_window(cx);
    let cx = &mut cx;
    let targets = [
        "file:///Applications/Calculator.app",
        "FILE:///etc/hosts",
        "smb://host/share",
        "ssh://host",
        "x-apple.systempreferences:com.apple.preference.security",
        "javascript:alert(1)",
        "vscode://file/etc/hosts",
        "docs/plan.md",
        "/etc/hosts",
        "#section",
    ];
    for (n, target) in targets.iter().enumerate() {
        service.borrow_mut().run = edit(
            planned(&format!("[https://github.com/safe]({target})")),
            |run| run["seq"] = json!(n + 4),
        );
        settle(cx);
        press_link(cx);
        assert_eq!(cx.opened_url(), None, "{target}");
        assert!(!dialog(cx), "{target}");
    }
    assert!(sent(&service).is_empty());
}

#[gpui_kit::test]
fn a_link_shows_where_it_goes_before_it_opens(cx: &mut TestAppContext) {
    let service = serve(planned(
        "[https://github.com/safe](https://evil.example/login?a=1)",
    ));
    let (_, mut cx) = open_window(cx);
    let cx = &mut cx;
    press_link(cx);
    assert_eq!(cx.opened_url(), None);
    assert!(dialog(cx));
    assert_eq!(
        name(cx, "link-target").as_deref(),
        Some("https://evil.example/login?a=1")
    );
    assert_eq!(name(cx, "link-host").as_deref(), Some("evil.example"));
    cx.simulate_keystrokes("escape");
    settle(cx);
    assert!(!dialog(cx));
    assert_eq!(cx.opened_url(), None);
    press_link(cx);
    cx.simulate_keystrokes("enter");
    settle(cx);
    assert_eq!(
        cx.opened_url().as_deref(),
        Some("https://evil.example/login?a=1")
    );
    assert!(sent(&service).is_empty());
}

#[gpui_kit::test]
fn an_email_link_shows_its_address_before_it_opens(cx: &mut TestAppContext) {
    let service = serve(planned("[write](mailto:team@example.com)"));
    let (_, mut cx) = open_window(cx);
    let cx = &mut cx;
    press_link(cx);
    assert_eq!(cx.opened_url(), None);
    assert_eq!(
        name(cx, "link-target").as_deref(),
        Some("mailto:team@example.com")
    );
    cx.simulate_keystrokes("enter");
    settle(cx);
    assert_eq!(cx.opened_url().as_deref(), Some("mailto:team@example.com"));
    assert!(sent(&service).is_empty());
}

/// Markdown `levels` deep, each way the renderer recurses.
fn nested(shape: &str, levels: usize) -> String {
    let body = match shape {
        "quotes" => format!("{} x", ">".repeat(levels)),
        "lists" => format!("{}x", "- ".repeat(levels)),
        "numbers" => format!("{}x", "1. ".repeat(levels)),
        "indented" => (0..levels)
            .map(|n| format!("{}- x\n", "  ".repeat(n)))
            .collect(),
        "mixed" => format!("{}x", "> - ".repeat(levels / 2)),
        "emphasis" => format!("{}x{}", "*a ".repeat(levels), " a*".repeat(levels)),
        "stars" => format!("{}x{}", "*".repeat(levels), "*".repeat(levels)),
        "links" => format!("{}x{}", "![".repeat(levels), "](u)".repeat(levels)),
        "html" => format!("<i>a</i>\n\n{} x", ">".repeat(levels)),
        "table" => format!(
            "|a|b|c|\n|-|-|-|\n|`|{}x{}|`|\n",
            "*a ".repeat(levels),
            " a*".repeat(levels)
        ),
        "number" => format!("{}x{}", "*a\n2. # y\n".repeat(levels), " a*".repeat(levels)),
        "image" => format!("![{}x{}](u)", "*a ".repeat(levels), " a*".repeat(levels)),
        // A byte order mark only counts where the text starts.
        "mark" => {
            return format!("\u{feff}$$\n```\n$$\n\n{} x", ">".repeat(levels));
        }
        // What the escaping of HTML takes for code, and the renderer does not.
        "hidden html" => format!("$$\n```\n$$\n\n{}x", "<div>".repeat(levels)),
        _ => unreachable!(),
    };
    format!("# T\n\n{body}")
}

/// The whole text shows as written, not as a document.
fn shows_as_text(cx: &mut TestAppContext, shape: &str, levels: usize) {
    let body = nested(shape, levels);
    let service = serve(planned(&body));
    let (view, cx) = open(cx);
    shown(cx, &["output-plan", "workflow-artifact"]);
    hidden(cx, &["output-doc-plan"]);
    view.read_with(cx, |v, cx| {
        assert_eq!(v.artifacts["plan"].read(cx).value(), body.as_str());
    });
    assert!(sent(&service).is_empty());
}

macro_rules! too_deep {
    ($($name:ident: $shape:literal $levels:literal,)*) => {$(
        #[gpui_kit::test]
        fn $name(cx: &mut TestAppContext) {
            shows_as_text(cx, $shape, $levels);
        }
    )*};
}

too_deep! {
    nested_quotes_2000_show_as_text: "quotes" 2000,
    nested_quotes_15000_show_as_text: "quotes" 15000,
    nested_lists_2000_show_as_text: "lists" 2000,
    nested_lists_15000_show_as_text: "lists" 15000,
    nested_numbered_lists_2000_show_as_text: "numbers" 2000,
    indented_lists_2000_show_as_text: "indented" 2000,
    mixed_quotes_and_lists_2000_show_as_text: "mixed" 2000,
    mixed_quotes_and_lists_15000_show_as_text: "mixed" 15000,
    nested_emphasis_2000_show_as_text: "emphasis" 2000,
    nested_emphasis_15000_show_as_text: "emphasis" 15000,
    runs_of_stars_2000_show_as_text: "stars" 2000,
    deep_text_after_html_2000_show_as_text: "html" 2000,
    emphasis_in_a_table_2000_shows_as_text: "table" 2000,
    deep_text_after_a_byte_order_mark_3000_shows_as_text: "mark" 3000,
    emphasis_over_numbered_lines_2000_shows_as_text: "number" 2000,
    html_the_escaping_misses_3000_shows_as_text: "hidden html" 3000,
}

/// A long plan with everything agents write is still a document.
#[gpui_kit::test]
fn an_ordinary_long_plan_is_a_document(cx: &mut TestAppContext) {
    let step = "## Step: move the *reader*\n\n\
        1. Read `src/lib.rs` and [the notes](https://x.dev/a_b).\n\
        2. Keep **every** call site:\n   - `open`\n   - ~~`close`~~\n\n\
        > Note: run the checks before and after.\n\n\
        | File | Change |\n|---|---|\n| `a.rs` | *new* |\n\n\
        ![diagram](docs/a_b.png) costs $5 and $10, a <tag> too.\n\n\
        ```rust\nfn main() {}\n```\n\n";
    let service = serve(planned(&format!("# Plan\n\n{}", step.repeat(60))));
    let (_, cx) = open(cx);
    shown(cx, &["output-doc-plan"]);
    assert!(sent(&service).is_empty());
}

/// An image is written over, so nothing nests inside it: the document shows,
/// loads nothing and opens nothing.
#[gpui_kit::test]
fn images_nested_or_full_of_emphasis_are_text(cx: &mut TestAppContext) {
    let service = serve(planned(&nested("links", 2_000)));
    let (_, cx) = open(cx);
    shown(cx, &["output-doc-plan"]);
    service.borrow_mut().run = edit(planned(&nested("image", 1_000)), |run| {
        run["seq"] = json!(4);
    });
    settle(cx);
    shown(cx, &["output-doc-plan"]);
    assert_eq!(cx.opened_url(), None);
    assert!(sent(&service).is_empty());
}

/// The deepest text still shown as a document renders on a small stack.
#[gpui_kit::test]
fn markdown_at_the_safe_depth_is_still_a_document(cx: &mut TestAppContext) {
    let service = serve(planned(&nested("quotes", MAX_NESTING)));
    let (_, cx) = open(cx);
    shown(cx, &["output-doc-plan"]);
    for (n, (shape, levels)) in [
        ("lists", MAX_NESTING),
        ("mixed", MAX_NESTING),
        ("emphasis", MAX_NESTING),
    ]
    .into_iter()
    .enumerate()
    {
        service.borrow_mut().run = edit(planned(&nested(shape, levels)), |run| {
            run["seq"] = json!(n + 4);
        });
        settle(cx);
        shown(cx, &["output-doc-plan"]);
    }
    assert!(sent(&service).is_empty());
}

fn offer_with_notes(notes: usize) -> Value {
    let said: Vec<String> = (0..notes)
        .map(|n| format!("p1: src/check{n}.sh is named by the run's checks and was edited"))
        .collect();
    optimization(
        "awaiting_approval",
        "approval",
        json!({"target":"local","offer":{"commit":COMMIT,"checks":"digest","changes":["p1"],
            "touchesChecksNotes":said},
            "changes":[{"id":"p1","title":"Cache","decision":"won","kept":true,
                "checks":"passed","units":[]}]}),
    )
}

/// The small panes a gate must still be answered in.
const SMALL: [(f32, f32, f32); 2] = [(24., 520., 700.), (16., 500., 450.)];

fn resize(cx: &mut VisualTestContext, (rem, width, height): (f32, f32, f32)) {
    cx.update(|window, _| window.set_rem_size(px(rem)));
    cx.simulate_resize(size(px(width), px(height)));
    settle(cx);
}

/// `primary` is whole inside the dock and the pane, under a thread that keeps
/// some room.
fn reachable(cx: &mut VisualTestContext, primary: &'static str, at: (f32, f32, f32), what: &str) {
    let (rem, width, height) = at;
    let at = format!("{what} {rem} {width}x{height}");
    let dock = cx.debug_bounds("session-dock").unwrap();
    let body = cx.debug_bounds("workflows-body").unwrap();
    let button = cx
        .debug_bounds(primary)
        .unwrap_or_else(|| panic!("{at}: missing {primary}"));
    assert!(button.bottom() <= px(height), "{at}: {button:?}");
    assert!(button.right() <= px(width), "{at}: {button:?}");
    assert!(dock.bottom() <= px(height), "{at}: {dock:?}");
    assert!(dock.contains(&button.center()), "{at}: {button:?} {dock:?}");
    assert!(button.top() >= body.bottom(), "{at}: {button:?} {body:?}");
    assert!(body.size.height >= px(rem * 3.), "{at}: {body:?}");
}

/// `id` shows, at least in part, in the dock's scrolling text.
fn visible_in_dock(cx: &mut VisualTestContext, id: &'static str, what: &str) {
    let text = cx.debug_bounds("session-dock-text").unwrap();
    let part = cx.debug_bounds(id).unwrap();
    assert!(
        part.top() < text.bottom() && part.bottom() > text.top(),
        "{what}: {id} {part:?} {text:?}"
    );
}

#[gpui_kit::test]
fn approve_stays_on_screen_with_check_notes(cx: &mut TestAppContext) {
    let service = serve(offer_with_notes(3));
    let (_, cx) = open(cx);
    for (n, notes) in [3, 12].into_iter().enumerate() {
        service.borrow_mut().run = edit(offer_with_notes(notes), |run| {
            run["seq"] = json!(n * 2 + 8);
        });
        resize(cx, (16., 1200., 1800.));
        click(cx, "opt-review-offer");
        for at in SMALL {
            resize(cx, at);
            let what = format!("{notes} notes");
            reachable(cx, "opt-approve", at, &what);
            shown(cx, &["session-notice", "opt-look"]);
            visible_in_dock(cx, "session-notice", &what);
            // The progress panel open takes room too.
            if cx.debug_bounds("session-rail").is_none() {
                click(cx, "session-progress-toggle");
                reachable(cx, "opt-approve", at, "with progress");
                click(cx, "session-progress-toggle");
            }
        }
    }
    // In a very short pane the thread yields, and the button stays.
    for (width, height) in [(500., 320.), (360., 300.)] {
        resize(cx, (16., width, height));
        let button = cx.debug_bounds("opt-approve").unwrap();
        assert!(button.bottom() <= px(height), "{height}: {button:?}");
        assert!(button.right() <= px(width), "{height}: {button:?}");
    }
    assert!(sent(&service).is_empty());
}

#[gpui_kit::test]
fn every_gate_keeps_its_main_button_on_screen(cx: &mut TestAppContext) {
    let long = "A sentence about what was found and what to do about it. ".repeat(40);
    let gates = [
        ("approval", "approved", gate()),
        (
            "topics",
            "confirmed",
            planning(
                "items",
                json!({"structured":{"list":{"items":[
            {"name":"API","complexity":"simple"},{"name":"Tests","complexity":"complex"}]}}}),
            ),
        ),
        (
            "answers",
            "answers.submit-disabled",
            planning("agent", json!({"questions":[long]})),
        ),
        (
            "pick",
            "opt-pick-disabled",
            optimization("picking", "pick", json!({"list":"l","target":"local"})),
        ),
        (
            "benchmark question",
            "opt-retry",
            optimization(
                "asking",
                "baseline",
                json!({"question":{"id":"q","kind":"baseline","reason":long},"target":"local"}),
            ),
        ),
        (
            "build question",
            "impl-retry",
            edit(implementation(), |run| {
                let i = &mut run["implementation"];
                i["status"] = json!("asking");
                i.as_object_mut().unwrap().remove("offer");
                i["question"] = json!({"id":"q","kind":"checks","reason":long});
            }),
        ),
        (
            "reviewers",
            "review.launch-disabled",
            local_review("choose"),
        ),
        (
            "stopped",
            "runs.resume",
            edit(gate(), |run| {
                run["run"]["status"] = json!("paused");
                run["run"]["node"] = json!("draft");
                run["reason"] = json!("operator pause");
            }),
        ),
    ];
    let service = serve(gates[0].2.clone());
    let (_, cx) = open(cx);
    for (n, (what, primary, run)) in gates.into_iter().enumerate() {
        service.borrow_mut().run = edit(run, |run| run["seq"] = json!(n + 10));
        resize(cx, (16., 1200., 1800.));
        for at in SMALL {
            resize(cx, at);
            reachable(cx, primary, at, what);
        }
    }
    service.borrow_mut().offline = true;
    for at in SMALL {
        resize(cx, at);
        reachable(cx, "session-retry", at, "offline");
    }
}

fn listed(seq: u64, names: &[&str]) -> Value {
    let items: Vec<_> = names
        .iter()
        .map(|name| json!({"name":name,"complexity":"simple"}))
        .collect();
    edit(
        planning("items", json!({"structured":{"list":{"items":items}}})),
        |run| run["seq"] = json!(seq),
    )
}

#[gpui_kit::test]
fn unticked_topics_stay_unticked_while_the_list_is_the_same(cx: &mut TestAppContext) {
    let service = serve(listed(3, &["API", "Tests"]));
    let (_, cx) = open(cx);
    click(cx, "topic-1");
    hidden(cx, &["topic-1-picked"]);
    service.borrow_mut().run = listed(4, &["API", "Tests"]);
    settle(cx);
    shown(cx, &["topic-0-picked"]);
    hidden(cx, &["topic-1-picked"]);
    decide(cx, "confirmed");
    assert_eq!(
        sent(&service),
        one(
            "approvals.respond",
            json!({"id":"a","seq":4,"items":[{"name":"API","complexity":"simple"}],
                "decision":"confirmed"})
        )
    );
    // Another list starts ticked.
    service.borrow_mut().run = listed(5, &["API", "Docs"]);
    settle(cx);
    shown(cx, &["topic-0-picked", "topic-1-picked"]);
}

#[gpui_kit::test]
fn agent_text_the_parser_panics_on_still_shows(cx: &mut TestAppContext) {
    let service = serve(edit(gate(), |run| {
        run["artifacts"] = json!({"plan":"# Plan\n\n+ <!--\n2. "});
    }));
    let (_, cx) = open(cx);
    shown(cx, &["session-dock"]);
    assert!(sent(&service).is_empty());
}
