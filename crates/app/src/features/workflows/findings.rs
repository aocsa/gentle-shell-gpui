//! The card of one thing a reviewer says, a comment of a review or a finding of
//! a run: how much it matters, where it is, who says it and what to change.
use super::WorkflowsView;
use super::diff::mono;
use super::session::Reader;
use super::view::line;
use crate::shared::{copy, language::text, ui};
use gentle_core::workflows::read::{finding_markdown, must_fix, plain_title, reviewer_key};
use gentle_core::workflows::{field, literal};
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::*;
use serde_json::Value;

/// The surface of one card.
pub(super) fn card() -> Div {
    v_flex().gap_1().min_w_0().bg(ui::well()).p_2()
}

/// Its first line, which wraps: the chip, then what the caller adds.
pub(super) fn head(chip: impl IntoElement) -> Div {
    h_flex().gap_2().flex_wrap().min_w_0().child(chip)
}

/// Where it is, in mono.
pub(super) fn place(words: impl IntoElement) -> Div {
    mono().font_weight(FontWeight::SEMIBOLD).child(words)
}

/// Who says it.
pub(super) fn by(words: impl IntoElement) -> Div {
    div().min_w_0().text_color(ui::muted()).child(words)
}

/// A change put forward, set apart under its name.
pub(super) fn suggested(title: impl IntoElement, body: impl IntoElement) -> Div {
    v_flex()
        .gap_1()
        .min_w_0()
        .rounded_md()
        .bg(ui::surface())
        .p_2()
        .child(title)
        .child(body)
}

/// A reviewer as a person reads it.
pub(super) fn reviewer(cx: &App, sent: &str) -> String {
    reviewer_key(sent).map_or_else(|| literal(sent), |key| text(cx, key))
}

/// The card of a finding `{severity, where, problem, fix, title?}` of
/// `reviewer`. Its selectors are `{kind}-{id}` and, for each part,
/// `{kind}-<part>-{id}`; its documents are those of `place` in `problem_of` and
/// `fix_of`.
pub(super) fn finding(
    (problem_of, fix_of): (&'static str, &'static str),
    place_id: &str,
    (kind, id): (&str, &str),
    reviewer_sent: &str,
    finding: &Value,
    reader: Option<&Reader>,
    cx: &Context<WorkflowsView>,
) -> Div {
    let key = format!("{kind}-{id}");
    let blocking = must_fix(finding);
    let severity = match field(finding, "severity") {
        "" => String::new(),
        _ if blocking => text(cx, "workflows.read.mustFix"),
        "note" => text(cx, "workflows.read.note"),
        other => literal(other),
    };
    let title = literal(&plain_title(field(finding, "title")));
    let at = literal(field(finding, "where"));
    let who = reviewer(cx, reviewer_sent);
    let (problem, fix) = (field(finding, "problem"), field(finding, "fix"));
    let fix_label = text(cx, "workflows.fix");
    // Copy takes all of it, as it was written.
    let whole = copy::of(finding_markdown(
        &severity,
        &literal(field(finding, "title")),
        &at,
        &who,
        &literal(problem),
        &fix_label,
        &literal(fix),
    ));
    let words = |part: &str, shown: String| {
        let selector = format!("{kind}-{part}-{id}");
        let inside = selector.clone();
        div()
            .min_w_0()
            .debug_selector(move || inside)
            .child(copy::text(selector, shown).all(Some(whole.clone())))
    };
    let body = |of: &'static str, part: &str, source: &str| {
        let shown = reader.and_then(|reader| {
            let place = (of, place_id.to_owned());
            reader.show_within(place, source, whole.clone(), cx)
        });
        shown.unwrap_or_else(|| words(part, literal(source)).into_any_element())
    };
    let chip = (!severity.is_empty()).then(|| {
        let color = if blocking { ui::danger() } else { ui::muted() };
        let selector = format!("{kind}-chip-{id}");
        let inside = selector.clone();
        let words = copy::text(selector, severity).all(Some(whole.clone()));
        div()
            .debug_selector(move || inside)
            .child(copy::chip(words, color))
    });
    let mut block = card()
        .gap_2()
        .child(
            head(div().children(chip))
                .children((!at.is_empty()).then(|| place(words("place", at))))
                .child(by(words("by", who))),
        )
        .children(
            (!title.is_empty()).then(|| words("title", title).font_weight(FontWeight::SEMIBOLD)),
        )
        .child(body(problem_of, "problem", problem));
    if !fix.is_empty() {
        let label = words("fix-label", fix_label)
            .text_xs()
            .text_color(ui::muted());
        block = block.child(suggested(label, body(fix_of, "fix", fix)));
    }
    let selector = key.clone();
    div().min_w_0().child(copy::hover(
        key,
        block.debug_selector(move || selector),
        whole,
        cx,
    ))
}

/// A muted line under the findings.
pub(super) fn said(selector: &'static str, words: String) -> Div {
    line(selector, words).text_color(ui::muted())
}
