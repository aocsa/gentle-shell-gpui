//! Gentle AI's review question inside a project (`docs/projects.md`,
//! "Code reviews"): the person may skip Gentle AI's code reviews in the whole project, from the
//! card of such a question or from the settings, and ask again from there
//! or from the Threads tab, where what was skipped is one quiet line. The
//! server answers each later question of the project's sessions on its home
//! with the provider's own skip; the chat holds such a question back a
//! moment so that it doesn't flash (`session/events.rs`).
//!
//! The question is recognised by core's rule
//! (`gentle_core::projects::reviews::skip_choice`), the same the server uses.

use std::time::Duration;

use gentle_core::projects::reviews::{Reviews, SkippedReview, skip_choice};
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use pi_rpc::remote::relay::projects::{ProjectEdit, ProjectView};
use pi_rpc::{UiMethod, UiRequest};

use super::panel::ProjectPanel;
use super::{Role as ProjectRole, now_ms};
use crate::shared::{button::ActionButton, language, ui};

/// How long a chat holds back a review question its server answers for the
/// person: one it didn't answer by then shows as any other.
pub(crate) const HOLD: Duration = Duration::from_secs(2);

/// The project whose review questions in `session` are decided on this
/// computer, and what the person decided: its orchestrator, or a thread on
/// the project's own machine. None while the project isn't known.
pub(crate) fn home_of(session: &str, cx: &App) -> Option<(String, Reviews)> {
    let projects = super::get(cx)?;
    let (project, role) = projects.of_session(session)?;
    let view = projects.view(project)?;
    let home = match role {
        ProjectRole::Orchestrator => view.session == session,
        ProjectRole::Thread => {
            (view.threads.iter()).any(|t| t.session == session && t.machine == view.machine)
        }
    };
    home.then(|| (project.to_string(), view.record.reviews))
}

/// The option of `title` and `options` that skips the review, when it is
/// the review question.
pub(crate) fn skip_of(title: &str, options: &[String]) -> Option<usize> {
    skip_choice(title, options)
}

/// Whether the chat of `session` holds `request` back: a review question
/// whose project the person skips reviews in.
pub(crate) fn holds(session: Option<&str>, request: &UiRequest, cx: &App) -> bool {
    let UiMethod::Select { title, options } = &request.method else {
        return false;
    };
    skip_of(title, options).is_some()
        && session
            .and_then(|session| home_of(session, cx))
            .is_some_and(|(_, reviews)| reviews == Reviews::Skip)
}

/// The person skips reviews in `project` from now on.
pub(crate) fn skip_project(project: &str, cx: &mut App) {
    super::client::edit(project, ProjectEdit::Reviews { skip: true }, cx);
}

/// Our control under the three choices of a review question: "Skip reviews
/// in this whole project", a box that counts only with the skipping choice.
pub(crate) fn control(id: SharedString, on: bool, active: bool, cx: &App) -> Stateful<Div> {
    let label = language::text(cx, "projects.reviews.skip_project");
    let selector = id.to_string();
    ui::tab_stop(
        h_flex()
            .id(id)
            .debug_selector(move || selector)
            .role(Role::CheckBox)
            .aria_label(label.clone())
            .aria_toggled(on.into())
            .gap_2()
            .px_1()
            .py_0p5()
            .rounded_md()
            .border_1()
            .border_color(transparent_black())
            .when(active, |this| {
                this.cursor_pointer().hover(|s| s.bg(ui::surface_hover()))
            })
            .when(!active, |this| this.opacity(0.5)),
    )
    .child(ui::checkbox_box(on))
    .child(
        div()
            .flex_1()
            .min_w_0()
            .text_size(rems(13. / 16.))
            .text_color(ui::fg())
            .whitespace_normal()
            .child(label),
    )
}

/// The settings' choice: "Code reviews by Gentle AI: Ask each time / Don't ask in this project".
pub(super) fn settings(view: &ProjectView, cx: &mut Context<ProjectPanel>) -> Div {
    let now = view.record.reviews;
    let mut rows = v_flex()
        .id("project-setting-reviews-choices")
        .gap_0p5()
        .role(Role::RadioGroup);
    for (reviews, key) in [
        (Reviews::Ask, "projects.reviews.ask"),
        (Reviews::Skip, "projects.reviews.skip"),
    ] {
        let chosen = now == reviews;
        let id = format!("project-setting-reviews-{}", reviews.as_str());
        let project = view.id.clone();
        let label = language::text(cx, key);
        rows = rows.child(
            ui::tab_stop(
                h_flex()
                    .id(SharedString::from(id.clone()))
                    .debug_selector(move || id)
                    .role(Role::RadioButton)
                    .aria_label(label.clone())
                    .aria_toggled(chosen.into())
                    .gap_2()
                    .px_1()
                    .py_0p5()
                    .rounded_md()
                    .border_1()
                    .border_color(transparent_black())
                    .cursor_pointer()
                    .hover(|s| s.bg(ui::surface_hover()))
                    .on_click(cx.listener(move |_, _, _, cx| {
                        if !chosen {
                            let skip = reviews == Reviews::Skip;
                            super::client::edit(&project, ProjectEdit::Reviews { skip }, cx);
                        }
                    })),
            )
            .child(super::asks::radio(chosen))
            .child(div().text_sm().text_color(ui::fg()).child(label)),
        );
    }
    v_flex()
        .debug_selector(|| "project-setting-reviews".into())
        .gap_1()
        .child(
            div()
                .text_sm()
                .text_color(ui::fg())
                .child(language::text(cx, "projects.reviews.title")),
        )
        .child(rows)
        .child(
            div()
                .text_xs()
                .text_color(ui::muted())
                .whitespace_normal()
                .child(language::text(cx, "projects.reviews.hint")),
        )
}

/// Who asked `one`: the thread by its name now, else as it was called.
fn asker(view: &ProjectView, one: &SkippedReview) -> String {
    if one.thread == view.session {
        return view.name.clone();
    }
    (view.threads.iter())
        .find(|t| t.session == one.thread)
        .map_or_else(|| one.name.clone(), |t| t.name.clone())
}

/// "3 code reviews skipped" in the Threads tab, opening the list of them (the
/// newest first) with "Ask again from now on" while the project skips.
/// None while nothing was skipped.
pub(super) fn skipped_line(
    view: &ProjectView,
    open: bool,
    cx: &mut Context<ProjectPanel>,
) -> Option<Div> {
    let skipped = &view.record.skipped;
    if skipped.is_empty() {
        return None;
    }
    let count = if skipped.len() == 1 {
        language::text(cx, "projects.reviews.skipped_one")
    } else {
        language::text(cx, "projects.reviews.skipped_many")
            .replace("{}", &skipped.len().to_string())
    };
    let line = ui::tab_stop(
        h_flex()
            .id("project-reviews-skipped")
            .debug_selector(|| "project-reviews-skipped".into())
            .role(Role::Button)
            .aria_label(count.clone())
            .aria_expanded(open)
            .gap_1()
            .px_1()
            .py_0p5()
            .rounded_md()
            .border_1()
            .border_color(transparent_black())
            .cursor_pointer()
            .text_xs()
            .text_color(ui::faint())
            .hover(|s| s.text_color(ui::muted()))
            .on_click(cx.listener(|panel, _, _, cx| {
                panel.reviews_open = !panel.reviews_open;
                cx.notify();
            })),
    )
    .child(count);
    let mut column = v_flex()
        .w_full()
        .px_1()
        .pb_2()
        .gap_1()
        .child(h_flex().child(line));
    if !open {
        return Some(column);
    }
    let now = now_ms();
    let mut list = v_flex()
        .id("project-reviews-skipped-list")
        .debug_selector(|| "project-reviews-skipped-list".into())
        .role(Role::List)
        .max_h(rems(10.))
        .overflow_y_scroll()
        .gap_1()
        .pl_2();
    for (n, one) in skipped.iter().rev().enumerate() {
        let who = asker(view, one);
        let when = super::threads::ago(now, one.at, cx);
        let said = format!("{who} · {when} · {}", one.risk);
        let id = format!("project-reviews-skipped-{n}");
        list = list.child(
            v_flex()
                .id(SharedString::from(id.clone()))
                .debug_selector(move || id)
                .role(Role::ListItem)
                .aria_label(said)
                .child(
                    h_flex()
                        .gap_1p5()
                        .text_xs()
                        .child(div().text_color(ui::fg()).truncate().child(who))
                        .child(div().flex_none().text_color(ui::faint()).child(when)),
                )
                .when(!one.risk.is_empty(), |this| {
                    this.child(
                        div()
                            .text_xs()
                            .text_color(ui::muted())
                            .whitespace_normal()
                            .child(one.risk.clone()),
                    )
                }),
        );
    }
    column = column.child(list);
    if view.record.reviews == Reviews::Skip {
        let project = view.id.clone();
        column = column.child(
            h_flex().child(ui::tab_stop(
                ActionButton::new("project-reviews-ask-again")
                    .ghost()
                    .xsmall()
                    .label(language::text(cx, "projects.reviews.ask_again"))
                    .debug_selector(|| "project-reviews-ask-again".into())
                    .on_click(cx.listener(move |_, _, _, cx| {
                        super::client::edit(&project, ProjectEdit::Reviews { skip: false }, cx)
                    })),
            )),
        );
    }
    Some(column)
}
