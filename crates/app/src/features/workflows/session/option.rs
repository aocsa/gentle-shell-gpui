//! The card of one option a step lets the person pick: a checkbox and title
//! that toggle it, what it does, the value to compare by, then labelled facts
//! and folds. Only the first part toggles, and nothing is sent from here.
use super::super::view::fill;
use super::document::Look;
use super::*;
use crate::shared::{button::ActionButton, language::text, ui};
use gentle_core::workflows::{field, list, literal};
use gpui_kit::assets::IconName;
use gpui_kit::base::A11yDisabledExt as _;
use gpui_kit::component::{Icon, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;

/// Where what is under the title starts: past the checkbox.
const INDENT: f32 = 2.75;

pub(in crate::features::workflows) struct Choice {
    /// The element id and test name of the part that toggles.
    pub id: String,
    /// The test name of the ticked box.
    pub mark: String,
    pub checked: bool,
    pub title: String,
    /// What a screen reader calls it, when more than the title.
    pub label: Option<String>,
    /// The title is a path.
    pub code: bool,
    /// Why it cannot be picked.
    pub blocked: Option<String>,
    /// One line of what it does.
    pub what: Option<AnyElement>,
    /// The value to compare options by, what it is, and its colour.
    pub value: Option<(String, String, Hsla)>,
    pub facts: Vec<(String, AnyElement)>,
    /// Folds and fields. Nothing here toggles the option.
    pub extra: Vec<AnyElement>,
}

impl Choice {
    pub fn new(id: String, mark: String, title: String, checked: bool) -> Self {
        Self {
            id,
            mark,
            checked,
            title,
            label: None,
            code: false,
            blocked: None,
            what: None,
            value: None,
            facts: vec![],
            extra: vec![],
        }
    }

    /// Adds a labelled fact, unless it has nothing to say.
    pub fn fact(&mut self, label: String, value: &str) {
        if !value.trim().is_empty() {
            self.facts.push((label, literal(value).into_any_element()));
        }
    }
}

/// Paths as code, each on its own chip.
pub(in crate::features::workflows) fn code<'a>(paths: impl IntoIterator<Item = &'a str>) -> Div {
    h_flex()
        .flex_wrap()
        .gap_1()
        .min_w_0()
        .children(paths.into_iter().map(|path| {
            div()
                .min_w_0()
                .px_1p5()
                .rounded_md()
                .bg(ui::surface_hover())
                .font_family(ui::mono())
                .text_size(ui::code_rems(12.))
                .child(literal(path))
        }))
}

/// The frame of an option: a ticked one has a heavier border as well as its
/// ticked box.
pub(in crate::features::workflows) fn frame(checked: bool) -> Div {
    v_flex()
        .min_w_0()
        .rounded_xl()
        .bg(ui::surface())
        .map(|card| {
            if checked {
                card.border_2().border_color(ui::accent())
            } else {
                card.border_1().border_color(ui::border()).p(px(1.))
            }
        })
}

/// A checkbox on its own, for an option whose title is a field: `name` is what
/// a screen reader calls it.
pub(in crate::features::workflows) fn tick(
    id: String,
    mark: String,
    name: String,
    checked: bool,
    toggle: impl Fn(&mut WorkflowsView, &mut Window, &mut Context<WorkflowsView>) + 'static,
    cx: &Context<WorkflowsView>,
) -> AnyElement {
    let selector = id.clone();
    ui::tab_stop(div().id(SharedString::from(id)))
        .debug_selector(move || selector)
        .role(Role::CheckBox)
        .aria_label(name)
        .aria_toggled(if checked {
            Toggled::True
        } else {
            Toggled::False
        })
        .flex_none()
        .p_1()
        .rounded_md()
        .border_1()
        .border_color(transparent_black())
        .cursor_pointer()
        .hover(|s| s.bg(ui::surface_hover()))
        .child(
            div()
                .when(checked, |d| d.debug_selector(move || mark))
                .child(ui::checkbox_box(checked)),
        )
        .on_click(cx.listener(move |view, event: &ClickEvent, window, cx| {
            if event.click_count() <= 1 {
                toggle(view, window, cx);
                cx.notify();
            }
        }))
        .test_support()
        .into_any_element()
}

/// The card. `toggle` runs when the checkbox or title is pressed.
pub(in crate::features::workflows) fn choice_card(
    choice: Choice,
    toggle: impl Fn(&mut WorkflowsView, &mut Window, &mut Context<WorkflowsView>) + 'static,
    cx: &Context<WorkflowsView>,
) -> Div {
    let Choice {
        id,
        mark,
        checked,
        title,
        label,
        code,
        blocked,
        what,
        value,
        facts,
        extra,
    } = choice;
    let part = |part: &str| {
        let selector = format!("{id}-{part}");
        move || selector
    };
    let value = value.map(|(value, said, color)| {
        v_flex()
            .debug_selector(part("value"))
            .flex_none()
            .max_w_full()
            .items_end()
            .child(
                div()
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(color)
                    .child(value),
            )
            .child(div().text_xs().text_color(ui::muted()).child(said))
    });
    let name = label.unwrap_or_else(|| title.clone());
    let body = v_flex()
        .flex_grow(1.)
        .flex_basis(rems(12.))
        .min_w_0()
        .gap_1()
        .child(
            div()
                .debug_selector(part("title"))
                .font_weight(FontWeight::SEMIBOLD)
                .when(code, |d| {
                    d.font_family(ui::mono()).text_size(ui::code_rems(12.))
                })
                .child(title),
        )
        .children(blocked.clone().map(|why| {
            div()
                .debug_selector(part("blocked"))
                .text_color(ui::muted())
                .child(why)
        }))
        .children(what);
    let selector = id.clone();
    let ticked = mark.clone();
    let head = h_flex()
        .id(SharedString::from(id.clone()))
        .debug_selector(move || selector)
        .role(Role::CheckBox)
        .aria_label(name)
        .aria_toggled(if checked {
            Toggled::True
        } else {
            Toggled::False
        })
        .w_full()
        .min_w_0()
        .items_start()
        .gap_3()
        .px_4()
        .py_2()
        .rounded_xl()
        .border_1()
        .border_color(transparent_black())
        .child(
            div()
                .flex_none()
                .pt(px(2.))
                .when(checked, |d| d.debug_selector(move || ticked))
                .child(ui::checkbox_box(checked)),
        )
        .child(
            h_flex()
                .flex_1()
                .min_w_0()
                .flex_wrap()
                .items_start()
                .gap_3()
                .child(body)
                .children(value),
        );
    let head = if blocked.is_some() {
        head.a11y_disabled(true).test_support().into_any_element()
    } else {
        ui::tab_stop(head)
            .cursor_pointer()
            .hover(|s| s.bg(ui::surface_hover()))
            .on_click(cx.listener(move |view, event: &ClickEvent, window, cx| {
                if event.click_count() <= 1 {
                    toggle(view, window, cx);
                    cx.notify();
                }
            }))
            .test_support()
            .into_any_element()
    };
    let facts: Vec<_> = facts
        .into_iter()
        .enumerate()
        .map(|(n, (label, value))| {
            // In a narrow pane the value goes under its label.
            h_flex()
                .flex_wrap()
                .items_start()
                .gap_x_3()
                .min_w_0()
                .child(
                    div()
                        .debug_selector(part(&format!("fact-{n}-label")))
                        .flex_none()
                        .w(rems(8.))
                        .text_color(ui::muted())
                        .child(label),
                )
                .child(
                    div()
                        .debug_selector(part(&format!("fact-{n}-value")))
                        .flex_grow(1.)
                        .flex_basis(rems(14.))
                        .min_w_0()
                        .child(value),
                )
        })
        .collect();
    let under = |children: Vec<AnyElement>| {
        v_flex()
            .min_w_0()
            .gap_1()
            .pl(rems(INDENT))
            .pr_4()
            .pb_3()
            .children(children)
    };
    frame(checked)
        .debug_selector(part("card"))
        .child(head)
        .when(!facts.is_empty(), |card| {
            card.child(
                under(
                    facts
                        .into_iter()
                        .map(IntoElement::into_any_element)
                        .collect(),
                )
                .debug_selector(part("facts")),
            )
        })
        .when(!extra.is_empty(), |card| card.child(under(extra)))
}

/// Ticks every option, or none once all are.
pub(in crate::features::workflows) fn choose_all(
    all: bool,
    toggle: impl Fn(&mut WorkflowsView, &mut Window, &mut Context<WorkflowsView>) + 'static,
    cx: &Context<WorkflowsView>,
) -> ActionButton {
    let key = if all {
        "workflows.session.clear"
    } else {
        "workflows.session.selectAll"
    };
    ui::tab_stop(ActionButton::new("choose-all"))
        .small()
        .ghost()
        .debug_selector(|| "choose-all".into())
        .label(text(cx, key))
        .on_click(cx.listener(move |view, event: &ClickEvent, window, cx| {
            if event.click_count() <= 1 {
                toggle(view, window, cx);
                cx.notify();
            }
        }))
}

impl WorkflowsView {
    /// The line that opens and closes a part of the session: `key` is what
    /// the thread remembers it by.
    pub(super) fn fold_line(
        &self,
        selector: String,
        key: String,
        label: String,
        open: bool,
        cx: &Context<Self>,
    ) -> impl IntoElement + use<> {
        ui::tab_stop(h_flex().id(SharedString::from(selector.clone())))
            .debug_selector(move || selector)
            .role(Role::Button)
            .aria_label(label.clone())
            .aria_expanded(open)
            .gap_1()
            .rounded_md()
            .border_1()
            .border_color(transparent_black())
            .cursor_pointer()
            .text_color(ui::muted())
            .hover(|s| s.bg(ui::surface_hover()))
            .child(
                Icon::new(if open {
                    IconName::ChevronDown
                } else {
                    IconName::ChevronRight
                })
                .xsmall(),
            )
            .child(label)
            .on_click(cx.listener(move |view, _, _, cx| {
                if let Some(session) = &mut view.session {
                    session.thread.toggle(&key);
                    cx.notify();
                }
            }))
            .test_support()
    }

    /// A closed part of a card, or of the thread's group.
    pub(in crate::features::workflows) fn detail_fold(
        &self,
        id: String,
        label: String,
        body: impl FnOnce() -> Div,
        cx: &Context<Self>,
    ) -> Div {
        let open = self
            .session
            .as_ref()
            .is_some_and(|s| s.thread.open(&id, false));
        let selector = format!("detail-{}", id.replace(':', "-"));
        let inside = format!("{selector}-body");
        let line = self.fold_line(selector, id, label, open, cx);
        v_flex()
            .min_w_0()
            .items_start()
            .child(line)
            .when(open, |f| {
                f.child(body().debug_selector(move || inside).w_full().pl_4().py_1())
            })
    }

    /// Findings, each with what it claims, its verdict and where it says so.
    pub(in crate::features::workflows) fn findings_list(
        &self,
        id: &str,
        findings: &[&Value],
        cx: &Context<Self>,
    ) -> Div {
        let each = findings.iter().enumerate().map(|(n, finding)| {
            let claim = field(finding, "claim");
            let place = format!("{id}-{n}");
            let claim = (!claim.is_empty()).then(|| {
                self.reader()
                    .and_then(|r| r.show(("claim", place.clone()), "", claim, Look::Prose, cx))
                    .unwrap_or_else(|| literal(claim).into_any_element())
            });
            let verdict = field(finding, "verdict");
            let citation = field(finding, "citation");
            let said = [("{verdict}", literal(verdict))];
            v_flex()
                .debug_selector(move || format!("finding-{place}"))
                .min_w_0()
                .children(claim)
                .child(
                    h_flex()
                        .flex_wrap()
                        .gap_2()
                        .min_w_0()
                        .text_color(ui::muted())
                        .children(
                            (!verdict.is_empty())
                                .then(|| div().child(fill(cx, "workflows.session.verdict", &said))),
                        )
                        .children((!citation.is_empty()).then(|| code([citation]))),
                )
        });
        v_flex().min_w_0().gap_2().children(each)
    }
}

/// The findings the proposals of a benchmark run cite, each one once.
pub(super) fn cited(s: &Snapshot) -> Vec<&Value> {
    let mut seen: Vec<&Value> = vec![];
    let all = list(&s.optimization["proposals"])
        .iter()
        .flat_map(|proposal| list(&proposal["findings"]));
    for finding in all {
        let same = |other: &&Value| {
            other["claim"] == finding["claim"] && other["citation"] == finding["citation"]
        };
        if !seen.iter().any(same) {
            seen.push(finding);
        }
    }
    seen
}
