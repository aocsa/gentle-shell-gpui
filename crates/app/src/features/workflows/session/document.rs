//! Agent-written prose in a session, rendered with the conversations' Markdown
//! view where it has Markdown's marks, unless it nests too deep to render.
//! Nothing an agent writes loads anything: no image, and a link opens only
//! after the person has seen where it goes.
use super::super::view::fill;
use super::*;
use crate::features::browser::external;
use crate::shared::{button::ActionButton, copy, language::text, ui};
use gentle_core::workflows::document::{head, is_prose, link, markdown_ready, without_header};
use gentle_core::workflows::literal;
use gentle_core::workflows::nesting::Ready;
use gpui_kit::base::ElementExt as _;
use gpui_kit::component::text::{TextView, TextViewStyle};
use gpui_kit::component::{ActiveTheme as _, WindowExt as _, v_flex};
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

/// The text a place was made from, which is what it copies, and what it
/// rendered to.
type Cached = (SharedString, Option<Rc<Made>>);

#[derive(Default)]
pub(in crate::features::workflows) struct Reader {
    /// What each place was last made from; `None` keeps its plain form.
    made: RefCell<HashMap<Place, Cached>>,
    /// The long ones the person asked to see in full.
    all: BTreeSet<Place>,
}

pub(super) fn no_image() -> ImageSource {
    ImageSource::Custom(Arc::new(|_, _| {
        Some(Err(ImageCacheError::Asset("not loaded".into())))
    }))
}

/// A web page or an email, asked first with its whole address: a link's words
/// can be another address than the one it goes to. Anything else does nothing.
fn open_link(url: &SharedString, event: &ClickEvent, window: &mut Window, cx: &mut App) {
    // In a row that is pressed, following a link presses nothing.
    cx.stop_propagation();
    if event.is_secondary() || !(event.standard_click() || event.is_middle_click()) {
        return;
    }
    let Some(link) = link(url) else {
        return;
    };
    window.open_alert_dialog(cx, move |alert, _, cx| {
        let (url, web) = (link.url.clone(), link.host.is_some());
        let title = match &link.host {
            Some(host) => fill(
                cx,
                "workflows.session.openLink",
                &[("{host}", literal(host))],
            ),
            None => text(cx, "workflows.session.openEmail"),
        };
        let host = link.host.clone().unwrap_or_default();
        alert
            .title(
                div()
                    .id("link-host")
                    .role(Role::Label)
                    .aria_label(literal(&host))
                    .child(copy::text("link-host-text", title)),
            )
            .child(
                div()
                    .id("link-target")
                    .role(Role::Label)
                    .debug_selector(|| "link-target".into())
                    .aria_label(literal(&url))
                    .min_w_0()
                    .font_family(ui::mono())
                    .text_size(ui::code_rems(12.))
                    .child(copy::text("link-target-text", literal(&url))),
            )
            .ok_text(text(cx, "workflows.session.openLinkOk"))
            .show_cancel(true)
            .on_ok(move |_, _, cx| {
                if web {
                    external::open(&url, cx);
                } else {
                    cx.open_url(&url);
                }
                true
            })
    });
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

/// `text` after blank lines that spell its length, which show nothing. The
/// view takes a longer text that starts with the one it shows as more of it,
/// and reads only the end, without what the start defines; nothing was measured
/// read that way. So no text here starts with another.
pub(super) fn whole(text: &str) -> SharedString {
    let length = text.len();
    let lines = (0..24).map(|bit| if length >> bit & 1 == 1 { " \n" } else { "\n" });
    lines.chain([text]).collect::<String>().into()
}

impl Reader {
    fn made(&self, place: &Place, name: &str, source: &str) -> Option<(SharedString, Rc<Made>)> {
        if let Some((was, made)) = self.made.borrow().get(place)
            && was.as_ref() == source
        {
            return made.clone().map(|made| (was.clone(), made));
        }
        // Ready only if it is safe to render, whole and folded.
        let ready = match is_prose(name, source) {
            true => markdown_ready(without_header(source)),
            false => Ready::AsWritten,
        };
        let made = match ready {
            Ready::Text(full) => {
                let head = head(&full).map(|(head, left)| (whole(head), left));
                let full = whole(&full);
                Some(Rc::new(Made { full, head }))
            }
            Ready::AsWritten => None,
            // Asked for again when the view is next drawn.
            Ready::NotYet => return None,
        };
        let written = SharedString::from(source.to_owned());
        self.made
            .borrow_mut()
            .insert(place.clone(), (written.clone(), made.clone()));
        made.map(|made| (written, made))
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
        self.draw(place, name, source, look, None, cx)
    }

    /// The prose of a card: its menu's Copy all takes the card, `whole`, whose
    /// own button stands for it.
    pub fn show_within(
        &self,
        place: Place,
        source: &str,
        whole: copy::Source,
        cx: &Context<WorkflowsView>,
    ) -> Option<AnyElement> {
        self.draw(place, "", source, Look::Prose, Some(whole), cx)
    }

    fn draw(
        &self,
        place: Place,
        name: &str,
        source: &str,
        look: Look,
        whole: Option<copy::Source>,
        cx: &Context<WorkflowsView>,
    ) -> Option<AnyElement> {
        let (written, made) = self.made(&place, name, source)?;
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
                ui::tab_stop(ActionButton::new(SharedString::from(selector.clone())).copyable())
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
        let inside = selector.clone();
        // A selection that starts in a document stays in it: the order of
        // its blocks is its own, not the one of the texts around.
        let view = div()
            .min_w_0()
            .child(view)
            .contain_text_selection(format!("{selector}-selection"));
        let block = v_flex()
            .id(SharedString::from(selector.clone()))
            .debug_selector(move || inside)
            .min_w_0()
            .gap_2()
            .when(look == Look::Document, |d| {
                d.px_6().py_5().rounded_xl().bg(ui::raised())
            })
            .child(view)
            .children(more);
        // All of it as written, however it shows.
        let source = copy::of(written.clone());
        let all = whole.clone().unwrap_or_else(|| source.clone());
        let menu = copy::menu(block, source.clone(), source.clone(), Some(all));
        if look == Look::Row {
            return Some(menu.into_any_element());
        }
        let framed = div().w_full().min_w_0().child(menu);
        if whole.is_some() {
            return Some(framed.into_any_element());
        }
        Some(copy::hover(selector, framed, source, cx).into_any_element())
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
        let id = id.to_string();
        self.prose(kind, id.clone(), source, cx).unwrap_or_else(|| {
            let shown = SharedString::from(literal(source));
            let id = format!("{kind}-said-{id}");
            let words = copy::text(format!("{id}-text"), shown.clone());
            copy::hover(id, div().child(words), copy::of(shown), cx).into_any_element()
        })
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
