//! Every text of a workflow can be taken away: selected, copied from its menu
//! or from the button over its block, as written, and nothing else happens.
use super::*;
use crate::shared::copy::drawn;
use gpui::{
    Bounds, DevicePixels, Font, FontId, FontMetrics, FontRun, GlyphId, LineLayout, NoopTextSystem,
    PlatformTextSystem, RenderGlyphParams, Size, TextRenderingMode,
};
use gpui_kit::{Pixels, Point};
use std::collections::BTreeSet;
use std::sync::{Arc, Mutex};

/// What no text of a test holds.
const NOTHING: &str = "nothing was copied";

fn clear(cx: &mut VisualTestContext) {
    cx.update(|_, cx| cx.write_to_clipboard(gpui_kit::ClipboardItem::new_string(NOTHING.into())));
}

pub(super) fn clipboard(cx: &mut VisualTestContext) -> String {
    cx.update(|_, cx| cx.read_from_clipboard().and_then(|item| item.text()))
        .unwrap_or_default()
}

fn frame(cx: &mut VisualTestContext) {
    cx.run_until_parked();
    cx.update(|window, cx| {
        _ = window.draw(cx);
    });
}

pub(super) fn bounds(cx: &mut VisualTestContext, id: &str) -> Bounds<Pixels> {
    let id: &'static str = String::leak(id.to_owned());
    cx.debug_bounds(id)
        .unwrap_or_else(|| panic!("missing {id}"))
}

fn drag(cx: &mut VisualTestContext, from: Point<Pixels>, to: Point<Pixels>) {
    cx.simulate_mouse_down(from, MouseButton::Left, Modifiers::none());
    // As a pointer does, over what lies between.
    for step in 1..=40 {
        let at = from + (to - from) * (step as f32 / 40.);
        cx.simulate_mouse_move(at, Some(MouseButton::Left), Modifiers::none());
    }
    cx.simulate_mouse_up(to, MouseButton::Left, Modifiers::none());
    frame(cx);
}

fn press_copy(cx: &mut VisualTestContext) -> String {
    clear(cx);
    cx.simulate_keystrokes(if cfg!(target_os = "macos") {
        "cmd-c"
    } else {
        "ctrl-c"
    });
    frame(cx);
    clipboard(cx)
}

/// Drag over all of `id`, then copy.
pub(super) fn selected(cx: &mut VisualTestContext, id: &str) -> String {
    let all = bounds(cx, id);
    drag(
        cx,
        all.origin + point(px(1.), px(1.)),
        all.bottom_right() - point(px(2.), px(2.)),
    );

    press_copy(cx)
}

/// Right-click at `at` and pick the `item`th entry of the menu.
pub(super) fn menu_at(cx: &mut VisualTestContext, at: Point<Pixels>, item: usize) -> String {
    clear(cx);
    cx.simulate_mouse_down(at, MouseButton::Right, Modifiers::none());
    cx.simulate_mouse_up(at, MouseButton::Right, Modifiers::none());
    frame(cx);
    for _ in 0..=item {
        cx.simulate_keystrokes("down");
    }
    cx.simulate_keystrokes("enter");
    frame(cx);
    clipboard(cx)
}

pub(super) const COPY: usize = 0;
pub(super) const COPY_ALL: usize = 1;

pub(super) fn menu(cx: &mut VisualTestContext, id: &str, item: usize) -> String {
    let at = bounds(cx, id).center();
    menu_at(cx, at, item)
}

/// The block `id` shows its Copy button under the pointer only; press it.
pub(super) fn hovered(cx: &mut VisualTestContext, id: &str) -> String {
    let button: &'static str = String::leak(format!("{id}-copy"));
    cx.simulate_mouse_move(point(px(1.), px(1.)), None, Modifiers::none());
    frame(cx);
    assert!(cx.debug_bounds(button).is_none(), "{button} without hover");
    let block = bounds(cx, id);
    cx.simulate_mouse_move(block.center(), None, Modifiers::none());
    frame(cx);
    let at = bounds(cx, button);
    assert_eq!(bounds(cx, id), block, "{id} moved");
    assert_eq!(name(cx, button).as_deref(), Some("Copy"), "{button}");
    cx.simulate_mouse_move(at.center(), None, Modifiers::none());
    frame(cx);
    clear(cx);
    cx.simulate_click(at.center(), Modifiers::none());
    frame(cx);
    clipboard(cx)
}

fn open_folds(cx: &mut VisualTestContext, folds: &[&str]) {
    for fold in folds {
        let at = bounds(cx, fold).center();
        cx.simulate_click(at, Modifiers::none());
        settle(cx);
    }
}

/// A benchmark run that asks which proposals to try.
fn picking() -> Value {
    optimization(
        "picking",
        "pick",
        json!({"list":"l1","proposals":[{"id":"p1","title":"Cache the parse",
            "mechanism":"Keep the tree","files":["src/a.rs"],
            "killCriteria":{"text":"Slower than before","minSpeedupPct":5},
            "findings":[{"claim":"Parsed twice","verdict":"confirmed","citation":"src/a.rs:4"}]}]}),
    )
}

#[gpui_kit::test]
fn a_text_that_does_nothing_is_selected_and_copied(cx: &mut TestAppContext) {
    let service = serve(edit(gate(), |run| {
        run["run"]["status"] = json!("paused");
        run["reason"] = json!("The disk is full");
    }));
    let (_, mut cx) = open_window(cx);
    let cx = &mut cx;
    open_folds(cx, &["fold-before", "fold-goal", "about-fold"]);
    for (id, said) in [
        ("session-input", "Goal a"),
        ("session-answer", "Because"),
        ("session-note", "Keep it small"),
        ("session-title", "Goal a"),
        ("session-context", "sirius"),
        ("session-ask", "paused"),
        ("workflow-stopped", "The disk is full"),
        ("about-started", "main"),
        ("output-label-plan", "PLAN"),
    ] {
        let copied = selected(cx, id);
        assert!(copied.contains(said), "{id}: {copied:?}");
    }
    // A document, from inside its margins.
    let document = bounds(cx, "output-doc-plan");
    let from = point(document.left() + px(24.), document.top() + px(22.));
    drag(cx, from, document.bottom_right() - point(px(2.), px(2.)));
    let copied = press_copy(cx);
    assert!(copied.contains("Draft text"), "{copied:?}");
    assert!(sent(&service).is_empty());
}

#[gpui_kit::test]
fn a_selection_over_several_texts_is_copied_as_it_reads(cx: &mut TestAppContext) {
    let service = serve(edit(gate(), |run| {
        run["notes"] = (1..=12)
            .map(|n| json!({"note": format!("Note {n}")}))
            .collect();
    }));
    let (_, mut cx) = open_window(cx);
    let cx = &mut cx;
    open_folds(cx, &["fold-before", "fold-goal"]);
    let copied = selected(cx, "fold-goal-body");
    let at: Vec<_> = (1..=12)
        .map(|n| {
            copied
                .find(&format!("Note {n}\n"))
                .or_else(|| copied.find(&format!("Note {n}")))
        })
        .collect();
    assert!(at.iter().all(Option::is_some), "{copied:?}");
    assert!(at.is_sorted(), "{copied:?}");
    assert!(copied.find("Because") < copied.find("Note 2"), "{copied:?}");
    assert!(sent(&service).is_empty());
}

#[gpui_kit::test]
fn a_fact_a_diff_and_an_output_are_selected_too(cx: &mut TestAppContext) {
    let service = serve(picking());
    let (_, mut cx) = open_window(cx);
    let cx = &mut cx;
    // What an agent wrote is its own document, selected within itself.
    let copied = selected(cx, "opt-fail-doc-p1");
    assert!(copied.contains("Slower than before"), "{copied:?}");
    // A path's chip, from its first letter to past its last.
    let chip = bounds(cx, "opt-files-p1-0");
    let line = chip.center().y;
    drag(
        cx,
        point(chip.left() + px(7.), line),
        point(chip.right() - px(1.), line),
    );
    let copied = press_copy(cx);
    assert_eq!(copied, "src/a.rs");
    service.borrow_mut().run = checked_implementation();
    settle(cx);
    let copied = selected(cx, "impl-diff");
    assert!(copied.contains("good"), "{copied:?}");
    assert!(!copied.contains('+'), "{copied:?}");
    click(cx, "impl-show-output-0");
    let copied = selected(cx, "impl-output-0");
    assert!(copied.contains("1 passed\n2 passed"), "{copied:?}");
    assert!(sent(&service).is_empty());
}

fn checked_implementation() -> Value {
    edit(implementation(), |run| {
        run["implementation"]["offer"]["results"] =
            json!([{"name":"check-1","code":0,"stopped":null,"output":"1 passed\n2 passed"}]);
    })
}

#[gpui_kit::test]
fn right_click_copies_a_row_without_pressing_it(cx: &mut TestAppContext) {
    let service = serve(gate());
    let (_, mut cx) = open_window(cx);
    let cx = &mut cx;
    open_folds(cx, &["fold-before"]);
    assert_eq!(menu(cx, "fold-step-draft-name", COPY), "Draft");
    hidden(cx, &["fold-step-draft-body"]);
    let before = menu(cx, "fold-before-name", COPY);
    assert!(before.starts_with("Before this"), "{before:?}");
    shown(cx, &["fold-before-body"]);
    assert_eq!(menu(cx, "session-step-0-done", COPY), "Draft");
    let result = menu(cx, "session-open-0-text", COPY);
    assert!(!result.is_empty() && result != NOTHING, "{result:?}");
    hidden(cx, &["fold-step-draft-body"]);
    let title = menu(cx, "output-label-plan", COPY);
    assert_eq!(title, "Plan");
    // A button is a text too, and only its click presses it.
    assert_eq!(menu(cx, "approved", COPY), "Approve");
    assert!(sent(&service).is_empty());
}

#[gpui_kit::test]
fn an_option_copies_its_title_or_all_of_it_and_stays_unpicked(cx: &mut TestAppContext) {
    let service = serve(picking());
    let (_, mut cx) = open_window(cx);
    let cx = &mut cx;
    assert_eq!(menu(cx, "opt-proposal-p1-title", COPY), "Cache the parse");
    let all = menu(cx, "opt-proposal-p1-title", COPY_ALL);
    for said in ["Cache the parse", "Keep the tree", "src/a.rs", "Slower"] {
        assert!(all.contains(said), "{said}: {all:?}");
    }
    hidden(cx, &["opt-picked-p1"]);
    // A drag across a card selects its text, never the option.
    let title = bounds(cx, "opt-proposal-p1-title");
    drag(
        cx,
        title.origin + point(px(1.), px(1.)),
        title.origin + point(px(60.), px(1.)),
    );
    hidden(cx, &["opt-picked-p1"]);
    let facts = bounds(cx, "opt-proposal-p1-facts");
    drag(
        cx,
        facts.bottom_right() - point(px(2.), px(2.)),
        title.center(),
    );
    hidden(cx, &["opt-picked-p1"]);
    click(cx, "opt-proposal-p1-title");
    shown(cx, &["opt-picked-p1"]);
    assert!(sent(&service).is_empty());
}

#[gpui_kit::test]
fn messages_documents_errors_and_code_have_a_copy_button_on_hover(cx: &mut TestAppContext) {
    let service = serve(edit(gate(), |run| {
        run["run"]["status"] = json!("paused");
        run["reason"] = json!("The disk is full");
        run["artifacts"] = json!({"plan":"# Plan\n\nRetry.","draft":"Words with no mark"});
    }));
    let (_, mut cx) = open_window(cx);
    let cx = &mut cx;
    open_folds(cx, &["fold-before", "fold-goal", "fold-step-draft"]);
    assert_eq!(hovered(cx, "session-input"), "Goal a");
    assert_eq!(hovered(cx, "session-answer"), "Because");
    assert_eq!(hovered(cx, "session-note"), "Keep it small");
    assert_eq!(hovered(cx, "output-doc-plan"), "# Plan\n\nRetry.");
    assert_eq!(hovered(cx, "output-doc-draft"), "Words with no mark");
    assert_eq!(hovered(cx, "workflow-stopped"), "Stopped: The disk is full");
    service.borrow_mut().run = checked_implementation();
    settle(cx);
    assert_eq!(hovered(cx, "impl-diff"), "+good\n");
    click(cx, "impl-show-output-0");
    assert_eq!(hovered(cx, "impl-output-0"), "1 passed\n2 passed");
    assert!(sent(&service).is_empty());
}

#[gpui_kit::test]
fn what_is_copied_is_the_source_as_written(cx: &mut TestAppContext) {
    let long = long_plan(400) + "- **last** `line`\u{202e}\n\tend";
    let service = serve(planned(&long));
    let (_, mut cx) = open_window(cx);
    let cx = &mut cx;
    open_folds(cx, &["about-fold"]);
    shown(cx, &["output-more-plan"]);
    // Folded, and copied whole, with its marks; what hides stays replaced.
    let whole = long.replace('\u{202e}', "\u{fffd}");
    let folded = bounds(cx, "output-doc-plan");
    let at = folded.origin + point(px(10.), px(10.));
    assert_eq!(menu_at(cx, at, COPY), whole);
    // The run's own facts: the whole commit and the id.
    let started = menu(cx, "about-started", COPY_ALL);
    assert!(started.contains(COMMIT), "{started:?}");
    click(cx, "about-copy");
    let details = clipboard(cx);
    assert!(details.contains(COMMIT), "{details:?}");
    assert!(details.contains("Run: a"), "{details:?}");
    service.borrow_mut().run = checked_implementation();
    settle(cx);
    let diff = bounds(cx, "impl-diff");
    let row = point(diff.center().x, diff.top() + px(14.));
    assert_eq!(menu_at(cx, row, COPY), "good");
    assert_eq!(menu_at(cx, row, COPY_ALL), "+good\n");
    assert!(sent(&service).is_empty());
}

#[gpui_kit::test]
fn a_selection_outlives_an_update_and_copying_does_nothing_else(cx: &mut TestAppContext) {
    let service = serve(edit(gate(), |run| {
        run["artifacts"] = json!({"plan":"[docs](https://example.com/docs) and words"});
    }));
    let (_, mut cx) = open_window(cx);
    let cx = &mut cx;
    open_folds(cx, &["fold-before", "fold-goal"]);
    let first = selected(cx, "session-answer");
    assert!(first.contains("Because"), "{first:?}");
    let next = edit(service.borrow().run.clone(), |run| {
        run["seq"] = json!(4);
        run["notes"] = json!([{"note":"Keep it small"},{"note":"And quick"}]);
    });
    service.borrow_mut().run = next;
    settle(cx);
    shown(cx, &["session-note"]);
    assert_eq!(press_copy(cx), first);
    // A press elsewhere lets the selection go.
    click(cx, "session-title");
    let document = menu(cx, "output-doc-plan", COPY);
    assert_eq!(document, "[docs](https://example.com/docs) and words");
    assert_eq!(cx.opened_url(), None);
    assert!(sent(&service).is_empty());
}

#[gpui_kit::test]
fn the_clipboard_keeps_line_breaks_and_tabs_and_no_other_control(cx: &mut TestAppContext) {
    cx.update(|cx| crate::shared::copy::write("a\r\nb\rc\u{202e}\n\td\u{1b}\r\n", cx));
    assert_eq!(
        cx.read_from_clipboard().and_then(|item| item.text()),
        Some("a\r\nb\u{fffd}c\u{fffd}\n\td\u{fffd}\r\n".into())
    );
}

#[test]
fn a_menu_looks_the_same_wherever_it_opens() {
    let (mut cx, _, looks) = recording();
    let service = serve(gate());
    let (_, mut window) = open_window(&mut cx);
    let window = &mut window;
    // A large bold title, then a small muted line.
    for id in ["session-title", "session-context"] {
        let at = bounds(window, id).center();
        window.simulate_mouse_down(at, MouseButton::Right, Modifiers::none());
        window.simulate_mouse_up(at, MouseButton::Right, Modifiers::none());
        frame(window);
        window.simulate_keystrokes("escape");
        frame(window);
    }
    let copy: Vec<_> = looks
        .lock()
        .unwrap()
        .iter()
        .filter(|(text, ..)| text == "Copy")
        .map(|(_, size, weight)| (*size, *weight))
        .collect();
    assert_eq!(copy.len(), 1, "one look for both: {copy:?}");
    assert_eq!(copy[0].1, 400, "{copy:?}");
    assert!(sent(&service).is_empty());
    cx.quit();
}

#[gpui_kit::test]
fn a_title_cut_with_an_ellipsis_is_selected_too(cx: &mut TestAppContext) {
    let goal = "Retry the upload once and then say what failed, without ever \
                sending the same file twice over a slow connection";
    let service = serve(edit(gate(), |run| run["run"]["goal"] = json!(goal)));
    let (_, mut cx) = open_window(cx);
    let cx = &mut cx;
    cx.simulate_resize(size(px(560.), px(900.)));
    settle(cx);
    let line = bounds(cx, "session-title");
    drag(
        cx,
        point(line.left() + px(1.), line.center().y),
        point(line.right() - px(1.), line.center().y),
    );
    // What shows is selected, without the ellipsis that stands for the rest.
    let copied = press_copy(cx);
    assert!(
        copied.len() >= 15 && goal.starts_with(&copied) && copied != goal,
        "{copied:?}"
    );
    // Copy takes it whole.
    click(cx, "session-context");
    assert_eq!(menu(cx, "session-title", COPY), goal);
    assert!(sent(&service).is_empty());
}

/// Records every line of text that is laid out, and how it looks.
struct Recording(Lines, Looks);

type Lines = Arc<Mutex<BTreeSet<String>>>;
/// Each line with its size in pixels and its weight.
type Looks = Arc<Mutex<BTreeSet<(String, u32, usize)>>>;

impl PlatformTextSystem for Recording {
    fn add_fonts(&self, fonts: Vec<std::borrow::Cow<'static, [u8]>>) -> gpui::Result<()> {
        NoopTextSystem.add_fonts(fonts)
    }
    fn all_font_names(&self) -> Vec<String> {
        NoopTextSystem.all_font_names()
    }
    fn font_id(&self, font: &Font) -> gpui::Result<FontId> {
        // Its weight, so that a line's look tells it.
        Ok(FontId(font.weight.0 as usize))
    }
    fn font_metrics(&self, font: FontId) -> FontMetrics {
        NoopTextSystem.font_metrics(font)
    }
    fn typographic_bounds(&self, font: FontId, glyph: GlyphId) -> gpui::Result<gpui::Bounds<f32>> {
        NoopTextSystem.typographic_bounds(font, glyph)
    }
    fn advance(&self, font: FontId, glyph: GlyphId) -> gpui::Result<Size<f32>> {
        NoopTextSystem.advance(font, glyph)
    }
    fn glyph_for_char(&self, font: FontId, ch: char) -> Option<GlyphId> {
        NoopTextSystem.glyph_for_char(font, ch)
    }
    fn glyph_raster_bounds(
        &self,
        params: &RenderGlyphParams,
    ) -> gpui::Result<Bounds<DevicePixels>> {
        NoopTextSystem.glyph_raster_bounds(params)
    }
    fn rasterize_glyph(
        &self,
        params: &RenderGlyphParams,
        bounds: Bounds<DevicePixels>,
    ) -> gpui::Result<(Size<DevicePixels>, Vec<u8>)> {
        NoopTextSystem.rasterize_glyph(params, bounds)
    }
    fn layout_line(&self, text: &str, size: Pixels, runs: &[FontRun]) -> LineLayout {
        self.0.lock().unwrap().insert(text.to_owned());
        if let Some(run) = runs.first() {
            let size = f32::from(size).round() as u32;
            let look = (text.to_owned(), size, run.font_id.0);
            self.1.lock().unwrap().insert(look);
        }
        NoopTextSystem.layout_line(text, size, runs)
    }
    fn recommended_rendering_mode(&self, font: FontId, size: Pixels) -> TextRenderingMode {
        NoopTextSystem.recommended_rendering_mode(font, size)
    }
}

/// Letters and digits only, so that marks, wrapping and case do not count.
fn letters(text: &str) -> String {
    text.chars()
        .filter(|c| c.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect()
}

#[derive(Clone, Copy, PartialEq)]
enum Shown {
    Session,
    /// A session with no run: the launcher.
    Unbound,
    /// Or the runs to resume.
    Resume,
    /// The Workflows screen.
    Overlay,
}

struct Screen {
    name: &'static str,
    run: Value,
    on: Shown,
    /// Pressed, in turn, to show the rest.
    opens: &'static [&'static str],
}

fn screens() -> Vec<Screen> {
    let screen = |name, run, opens| Screen {
        name,
        run,
        on: Shown::Session,
        opens,
    };
    let template = edit(gate(), |run| {
        run["run"]["status"] = json!("paused");
        run["reason"] = json!("The disk is full");
        run["retryReason"] = json!("It was not JSON");
        run["artifacts"] = json!({"plan":"# Plan\n\nRetry once.","draft":"Words with no mark"});
    });
    let questions = planning(
        "agent",
        json!({"questions":["Which store?\na) Files (recommended)\nb) A database",
            "When should it run?"],"progress":"Reading the code"}),
    );
    let sections = planning(
        "approval",
        json!({"structured":{"proposal":{"sections":[
            {"title":"Storage","brief":"Where it goes","body":"## Files\n\n- one","executed":false}],
            "phases":[{"id":"core","title":"Core work","goal":"Keep it","deliverables":["A file"],
                "depends_on":["setup"]}]}},
            "artifacts":{"research/api":"The API is small"}}),
    );
    let topics = planning(
        "items",
        json!({"structured":{"list":{"items":[{"name":"Parser","complexity":"simple"}]}}}),
    );
    let building = edit(checked_implementation(), |run| {
        let i = &mut run["implementation"];
        i["round"] = json!(1);
        i["roundLimit"] = json!(3);
        i["problem"] = json!("The branch moved");
        i["tasks"] = json!([{"id":"t1","title":"Add the sum"}]);
        i["feedback"] = json!(["Name it better"]);
        i["reviews"] = json!({"tests":[{"severity":"major","where":"a.rs:1",
            "problem":"No test","fix":"Add one"}]});
        i["approvals"] = json!([{"phase":"setup","commit":COMMIT}]);
        i["merges"] = json!([{"refused":{"task":"t1","path":"b.rs","reason":"Out of scope"}}]);
        i["offer"]["omits"] = json!(["0ddba11"]);
    });
    let delivered = edit(checked_implementation(), |run| {
        run["run"]["status"] = json!("completed");
        run["implementation"]["status"] = json!("completed");
        run["implementation"]["approved"] = json!(COMMIT);
        run["implementation"]["approvals"] = json!([{"phase":"core","commit":COMMIT}]);
        run["implementation"]["offer"] = Value::Null;
    });
    let asked = edit(implementation(), |run| {
        run["run"]["status"] = json!("waiting_approval");
        run["implementation"]["status"] = json!("waiting_input");
        run["implementation"]["offer"] = Value::Null;
        run["implementation"]["question"] =
            json!({"id":"q1","kind":"checks","reason":"The checks fail"});
    });
    let offered = optimization(
        "awaiting_approval",
        "approval",
        json!({"outcome":"","branch":"gw/o","metric":{"unit":"ms","better":"lower"},"runs":5,
            "maxNoisePct":3,"benchmark":{"command":"make bench"},
            "baseline":{"units":[{"name":"parse","median":12.5,"noisePct":1.0,"runs":[12,13]}]},
            "offer":{"commit":COMMIT,"changes":["p1"]},
            "changes":[{"id":"p1","title":"Cache","decision":"won","kept":true,"checks":"passed",
                "reason":"It is faster","changed":["src/a.rs"],"output":"identical",
                "units":[{"name":"parse","before":12.5,"after":9.0,"diffPct":28,"noisePct":1.0,
                    "decision":"won","control":[12],"candidate":[9]}]}],
            "rejected":[{"title":"Pool","reason":"Too risky"}],"feedback":["Try again"]}),
    );
    let local_choose = local_review("choose");
    let local_comments = edit(local_review("review"), |run| {
        run["localReview"]["commits"] = json!(2);
        run["localReview"]["files"] = json!(1);
        run["localReview"]["withheld"] = json!([{"path":"secret.env","reason":"Secrets"}]);
        run["fixes"] = json!([{"status":"completed","branch":"gw/f","commit":COMMIT,"run":"f"}]);
    });
    let pull = json!({"id":"a","seq":4,"attempts":{},"artifacts":{},
        "pullRequest":{"repo":"a/b","number":7,"title":"Add sums","author":"ann","state":"open",
            "draft":false,"files":1,"additions":2,"deletions":1,"url":"https://github.com/a/b/pull/7",
            "incomplete":["a diff was cut"],"mergeBase":"abc","ownPullRequest":false},
        "run":{"goal":"https://github.com/a/b/pull/7","node":"review","status":"waiting_approval",
            "template":{"review":true,"repository":"pull-request","entry":"review",
            "limits":{"maxAttemptsPerNode":3},"nodes":[
            {"id":"review","type":"review-gate","next":{"choose":"end","finish":"end"}},
            {"id":"end","type":"terminal"}]}}});
    let publish = json!({"id":"a","seq":3,"attempts":{},"artifacts":{"review":"Looks fine"},
        "publication":{"host":"github.com","repo":"a/b","remote":"origin","branch":"topic",
            "head":COMMIT,"base":"main","title":"Add sums","draft":true,"commits":1,
            "review":"skip","bodySha256":"digest"},
        "publicationHash":"shown","publicationBody":"# What changed",
        "run":{"goal":"Publish","node":"open-pr","status":"waiting_approval",
            "repository":{"root":"/code/sirius","head":COMMIT,"branch":"topic","base":"main"},
            "template":{"entry":"open-pr","limits":{"maxAttemptsPerNode":3},"nodes":[
            {"id":"open-pr","type":"approval","label":"Open it","next":{"publish":"publish",
                "rejected":"end"}},
            {"id":"publish","type":"publish","next":{"success":"end"}}]}}});
    let mut screens = vec![
        screen(
            "template",
            template.clone(),
            &["fold-before", "fold-goal", "fold-step-draft", "about-fold"][..],
        ),
        screen("planning questions", questions, &["detail-ask-0"][..]),
        screen("planning proposal", sections, &[][..]),
        screen("planning topics", topics, &[][..]),
        screen(
            "implementation",
            building,
            &["impl-show-output-0", "about-fold"][..],
        ),
        screen("implementation delivered", delivered, &[][..]),
        screen("implementation question", asked, &[][..]),
        screen("optimization pick", picking(), &["detail-evidence-p1"][..]),
        screen(
            "optimization offer",
            offered,
            &["opt-raw-toggle-0", "fold-before", "about-fold"][..],
        ),
        screen("local review choose", local_choose, &[][..]),
        screen(
            "local review comments",
            local_comments,
            &["pr-history-1"][..],
        ),
        screen("pull request review", pull, &["pr-incomplete"][..]),
        screen("publish", publish, &["about-fold"][..]),
    ];
    for (name, run, on, opens) in [
        (
            "Workflows screen",
            template.clone(),
            Shown::Overlay,
            &["workflow-new", "workflow-details"][..],
        ),
        (
            "Workflows screen, template editor",
            template.clone(),
            Shown::Overlay,
            &["workflow-new", "workflow-edit"][..],
        ),
        ("new session", template.clone(), Shown::Unbound, &[][..]),
        ("resume", template.clone(), Shown::Resume, &[][..]),
        // A catalog template of each kind shows that kind's launcher.
        (
            "implementation launcher",
            implementation(),
            Shown::Unbound,
            &[][..],
        ),
        (
            "benchmark launcher",
            picking(),
            Shown::Unbound,
            &["opt-remote"][..],
        ),
    ] {
        screens.push(Screen {
            name,
            run,
            on,
            opens,
        });
    }
    screens.push(screen(
        "fix round form",
        edit(local_review("review"), |run| {
            run["localReview"]["commits"] = json!(1);
        }),
        &["fix-open"][..],
    ));
    let posting = edit(screens[11].run.clone(), |run| {
        run["pullRequest"]["ownPullRequest"] = json!(true);
    });
    screens.push(screen(
        "review preview",
        posting,
        &["COMMENT", "review.payload"][..],
    ));
    screens
}

fn open_in(
    cx: &mut TestAppContext,
    view: impl FnOnce(&mut gpui_kit::Window, &mut gpui_kit::Context<WorkflowsView>) -> WorkflowsView
    + 'static,
) -> VisualTestContext {
    cx.update(gpui_kit::init);
    let opening = cx.update(|cx| {
        gpui_kit::open_window(WindowOptions::default(), cx, move |window, cx| {
            cx.new(|cx| view(window, cx))
        })
    });
    let (handle, _) = cx.foreground_executor().block_test(opening).unwrap();
    VisualTestContext::from_window(handle, cx)
}

/// A context that records what it lays out.
fn recording() -> (TestAppContext, Lines, Looks) {
    let (lines, looks) = (Lines::default(), Looks::default());
    let cx = TestAppContext::build_with_text_system(
        gpui::TestDispatcher::new(0),
        None,
        Arc::new(Recording(lines.clone(), looks.clone())),
    );
    (cx, lines, looks)
}

struct Field(Entity<gpui_kit::component::input::TextareaState>);

impl gpui_kit::Render for Field {
    fn render(
        &mut self,
        _: &mut gpui_kit::Window,
        _: &mut gpui_kit::Context<Self>,
    ) -> impl gpui_kit::IntoElement {
        gpui_kit::component::input::Textarea::new(&self.0)
    }
}

/// What the Kit lays out to measure its fields, which no one sees.
fn measured() -> BTreeSet<String> {
    let (cx, lines, _) = recording();
    cx.update(gpui_kit::init);
    let opening = cx.update(|cx| {
        gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
            cx.new(|cx| {
                Field(cx.new(|cx| gpui_kit::component::input::TextareaState::new(window, cx)))
            })
        })
    });
    let (handle, _) = cx.foreground_executor().block_test(opening).unwrap();
    let mut window = VisualTestContext::from_window(handle, &cx);
    settle(&mut window);
    cx.quit();
    std::mem::take(&mut *lines.lock().unwrap())
}

/// What a screen laid out that nothing copies, and what it drew whose menu
/// does not copy it.
fn walk(screen: Screen, measured: &BTreeSet<String>) -> Vec<String> {
    let (mut cx, lines, _) = recording();
    let service = serve(screen.run);
    drawn::take();
    service.borrow_mut().fixes = true;
    let mut window = match screen.on {
        Shown::Session => open_window(&mut cx).1,
        Shown::Unbound | Shown::Resume => {
            let resume = screen.on == Shown::Resume;
            open_in(&mut cx, move |window, cx| {
                let host = crate::features::workflows::Host::local();
                let folder = "/code/sirius".into();
                WorkflowsView::session(host, folder, None, resume, window, cx)
            })
        }
        Shown::Overlay => open_in(&mut cx, |window, cx| {
            WorkflowsView::new("/w".into(), window, cx)
        }),
    };
    let cx_ = &mut window;
    cx_.simulate_resize(size(px(1200.), px(6000.)));
    settle(cx_);
    open_folds(cx_, screen.opens);
    cx_.simulate_mouse_move(point(px(1.), px(1.)), None, Modifiers::none());
    settle(cx_);
    // Fields hold what they hold, and are copied as fields; an empty one
    // shows what goes in it.
    let holds = [
        "/code/sirius",
        "main",
        "Parser",
        "ms",
        "Ask about this step, or say what you want",
        "Ask or tell the run's chat what to do",
        "Say what you want done",
    ];
    let covered: Vec<String> = drawn::take()
        .iter()
        .flat_map(|text| [letters(&text.shown), letters(&text.source)])
        .chain(holds.iter().map(|held| letters(held)))
        .collect();
    let mut failures: Vec<String> = lines
        .lock()
        .unwrap()
        .iter()
        .filter(|line| !measured.contains(*line))
        .filter(|line| {
            let line = letters(line);
            !covered.iter().any(|text| text.contains(&line))
        })
        .map(|line| format!("{}: nothing copies {line:?}", screen.name))
        .collect();
    cx_.update(|window, _| window.refresh());
    drawn::take();
    frame(cx_);
    let texts = drawn::take();
    assert!(texts.len() > 5, "{}: {} texts", screen.name, texts.len());
    let mut paths = BTreeSet::new();
    for text in &texts {
        if !paths.insert(text.path.as_str()) {
            failures.push(format!("{}: two texts at {}", screen.name, text.path));
        }
    }
    for text in &texts {
        if text.bounds.size.width < px(1.) || text.bounds.size.height < px(1.) {
            continue;
        }
        let shown = letters(&text.shown);
        let at = text.bounds.center();
        let copied = menu_at(cx_, at, COPY);
        if copied == NOTHING || !(letters(&copied).contains(&shown)) {
            failures.push(format!(
                "{}: the menu of {:?} copies {copied:?}",
                screen.name, text.shown
            ));
            cx_.simulate_keystrokes("escape");
            frame(cx_);
        }
    }
    let asked = sent(&service);
    assert!(asked.is_empty(), "{}: {asked:?}", screen.name);
    cx.quit();
    failures
}

#[test]
fn every_text_of_every_workflow_can_be_copied() {
    let measured = measured();
    let failures: Vec<String> = screens()
        .into_iter()
        .flat_map(|screen| walk(screen, &measured))
        .collect();
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}
