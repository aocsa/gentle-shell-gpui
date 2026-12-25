//! Agent-written prose in a session, rendered with the conversations' Markdown
//! view where it has Markdown's marks. Nothing an agent writes loads anything:
//! no image, and a link opens only on a click.
use super::super::view::fill;
use super::*;
use crate::features::browser::external;
use crate::shared::{button::ActionButton, language::text, ui};
use gentle_core::workflows::document::{head, is_markdown, markdown_literal};
use gentle_core::workflows::literal;
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::menu::{ContextMenuExt as _, PopupMenuItem};
use gpui_kit::component::text::{TextView, TextViewStyle};
use gpui_kit::component::v_flex;
use gpui_kit::prelude::FluentBuilder as _;
use std::cell::RefCell;
use std::collections::{BTreeSet, HashMap};
use std::rc::Rc;
use std::sync::Arc;

/// A place that shows prose: its kind, and which one of that kind.
type Place = (&'static str, String);

#[derive(Clone, Copy, PartialEq)]
pub(in crate::features::workflows) enum Look {
    /// A whole output, on its own raised surface.
    Document,
    /// Prose inside a card.
    Prose,
    /// Inside a row that is pressed to choose it: nothing to select there.
    Row,
}

struct Made {
    full: SharedString,
    /// What shows until all of it is asked for, and the lines that leaves.
    head: Option<(SharedString, usize)>,
}

/// The text a place was made from, and what it rendered to.
type Cached = (String, Option<Rc<Made>>);

#[derive(Default)]
pub(in crate::features::workflows) struct Reader {
    /// What each place was last made from; `None` keeps its plain form.
    made: RefCell<HashMap<Place, Cached>>,
    /// The long ones the person asked to see in full.
    all: BTreeSet<Place>,
}

fn no_image() -> ImageSource {
    ImageSource::Custom(Arc::new(|_, _| {
        Some(Err(ImageCacheError::Asset("not loaded".into())))
    }))
}

/// As a conversation opens one: a web page outside the app, anything else as
/// the system does.
fn open_link(url: &SharedString, event: &ClickEvent, _: &mut Window, cx: &mut App) {
    // In a row that is pressed, following a link presses nothing.
    cx.stop_propagation();
    if event.is_secondary() || !(event.standard_click() || event.is_middle_click()) {
        return;
    }
    if gentle_core::web_browsers::is_web_url(url) {
        external::open(url, cx);
    } else {
        cx.open_url(url);
    }
}

/// The conversations' prose, its headings kept under the thread's own.
fn style(cx: &App) -> TextViewStyle {
    let rem = cx.theme().font_size;
    ui::prose_style()
        .paragraph_gap(rems(0.75))
        .heading_font_size(move |level, _| {
            rem * match level {
                1 => 15. / 16.,
                2 => 14.5 / 16.,
                _ => 14. / 16.,
            }
        })
}

impl Reader {
    fn made(&self, place: &Place, name: &str, source: &str) -> Option<Rc<Made>> {
        if let Some((was, made)) = self.made.borrow().get(place)
            && was == source
        {
            return made.clone();
        }
        let made = is_markdown(name, source).then(|| {
            let full: SharedString = markdown_literal(source).into();
            let head = head(&full).map(|(head, left)| (head.to_owned().into(), left));
            Rc::new(Made { full, head })
        });
        self.made
            .borrow_mut()
            .insert(place.clone(), (source.to_owned(), made.clone()));
        made
    }

    /// `source` rendered, or `None` for what keeps its plain form. `name` is
    /// the output's or file's, empty for a field of the run.
    pub fn show(
        &self,
        place: Place,
        name: &str,
        source: &str,
        look: Look,
        cx: &Context<WorkflowsView>,
    ) -> Option<AnyElement> {
        let made = self.made(&place, name, source)?;
        let (kind, id) = (place.0, place.1.clone());
        let all = self.all.contains(&place);
        let shown = match &made.head {
            Some((head, _)) if !all => head.clone(),
            _ => made.full.clone(),
        };
        let view = TextView::markdown(SharedString::from(format!("workflow-{kind}-{id}")), shown)
            .selectable(look != Look::Row)
            .style(style(cx))
            .list_style(ui::prose_list_style())
            .image_source(|_| no_image())
            .on_link_click(open_link)
            .code_block_actions(move |block, _, cx| {
                let header = ui::native_code_header(block, cx);
                if look != Look::Row {
                    return header.into_any_element();
                }
                // Copying inside a row that is pressed to choose it presses nothing.
                div()
                    .id("code-actions")
                    .on_click(|_, _, cx| cx.stop_propagation())
                    .child(header)
                    .into_any_element()
            });
        let more = made.head.as_ref().map(|(_, left)| {
            let label = if all {
                text(cx, "workflows.session.showLess")
            } else if *left == 1 {
                text(cx, "workflows.session.showAllOne")
            } else {
                let n = [("{n}", left.to_string())];
                fill(cx, "workflows.session.showAll", &n)
            };
            let selector = format!("{kind}-more-{id}");
            let place = place.clone();
            div().child(
                ui::tab_stop(ActionButton::new(SharedString::from(selector.clone())))
                    .small()
                    .ghost()
                    .debug_selector(move || selector)
                    .label(label)
                    .on_click(cx.listener(move |view, _, _, cx| {
                        cx.stop_propagation();
                        if let Some(session) = &mut view.session
                            && !session.reader.all.remove(&place)
                        {
                            session.reader.all.insert(place.clone());
                        }
                        cx.notify();
                    })),
            )
        });
        let selector = format!("{kind}-doc-{id}");
        let block = v_flex()
            .id(SharedString::from(selector.clone()))
            .debug_selector(move || selector)
            .min_w_0()
            .gap_2()
            .when(look == Look::Document, |d| {
                d.px_6().py_5().rounded_xl().bg(ui::raised())
            })
            .child(view)
            .children(more);
        if look == Look::Row {
            return Some(block.into_any_element());
        }
        // Right-clicking a selection offers to copy it, as in a conversation.
        let menu = block.context_menu(move |menu, window, cx| {
            let selected = gpui_kit::base::TextSelection::selected_text(window, cx);
            let selected = selected.trim().to_owned();
            if selected.is_empty() {
                return menu;
            }
            menu.item(PopupMenuItem::new(text(cx, "session.view.copy")).on_click(
                move |_, _, cx| cx.write_to_clipboard(ClipboardItem::new_string(selected.clone())),
            ))
        });
        Some(menu.into_any_element())
    }
}

impl WorkflowsView {
    /// A session's reader; the Workflows screen keeps every text as sent.
    pub(in crate::features::workflows) fn reader(&self) -> Option<&Reader> {
        self.session.as_ref().map(|session| &session.reader)
    }

    /// The same, or the text as it is.
    pub(in crate::features::workflows) fn prose_or(
        &self,
        kind: &'static str,
        id: impl ToString,
        source: &str,
        cx: &Context<Self>,
    ) -> AnyElement {
        self.prose(kind, id, source, cx)
            .unwrap_or_else(|| literal(source).into_any_element())
    }

    /// A field of the run that reads as prose, rendered in a session.
    pub(in crate::features::workflows) fn prose(
        &self,
        kind: &'static str,
        id: impl ToString,
        source: &str,
        cx: &Context<Self>,
    ) -> Option<AnyElement> {
        self.reader()?
            .show((kind, id.to_string()), "", source, Look::Prose, cx)
    }
}
