//! Every text can be taken away. A screen gets it by drawing with these:
//! [`text`] is selected with the mouse and offers Copy on right-click;
//! [`Text::pressed`] is one inside something that is pressed, which only
//! offers it; [`hover`] adds the conversations' Copy button to a block.
//! Copying only writes the clipboard: it opens, runs and sends nothing.
use std::cell::Cell;
use std::rc::Rc;

use gentle_core::transcript::NoticeLevel;
use gentle_core::workflows::literal;
use gpui_kit::assets::IconName;
use gpui_kit::base::{SelectableText, StyledExt as _, TextSelection};
use gpui_kit::component::Icon;
use gpui_kit::component::menu::{ContextMenuExt as _, PopupMenu, PopupMenuItem};
use gpui_kit::{
    App, ClipboardItem, Context, Div, ElementId, Hsla, InteractiveElement as _, IntoElement,
    ParentElement, RenderOnce, SharedString, StyleRefinement, Styled, Window, div,
};

use crate::shared::{button::ActionButton, language, ui};

/// What a text or a block copies, read only when it is asked for.
pub type Source = Rc<dyn Fn(&App) -> SharedString>;

/// Copies `text`.
pub fn of(text: impl Into<SharedString>) -> Source {
    let text = text.into();
    Rc::new(move |_| text.clone())
}

/// Copies what `read` says when asked, for what is long or changes.
pub fn later<T: Into<SharedString>>(read: impl Fn(&App) -> T + 'static) -> Source {
    Rc::new(move |cx| read(cx).into())
}

/// Puts `text` on the clipboard with its own line breaks (of either kind) and
/// tabs, and no other control or bidi character: a patch stays one.
pub fn write(text: &str, cx: &mut App) {
    let lines: Vec<_> = text.split("\r\n").map(literal).collect();
    cx.write_to_clipboard(ClipboardItem::new_string(lines.join("\r\n")));
}

/// The entries of a text's menu: Copy takes the selection, or else `own`;
/// Copy all takes `all`, the block around it.
pub fn items(
    menu: PopupMenu,
    own: &Source,
    all: Option<&Source>,
    window: &mut Window,
    cx: &mut Context<PopupMenu>,
) -> PopupMenu {
    let selected = TextSelection::selected_text(window, cx);
    let selected = selected.trim().to_owned();
    let own = own.clone();
    let menu = menu.item(
        PopupMenuItem::new(language::text(cx, "session.view.copy")).on_click(move |_, _, cx| {
            let text = match selected.is_empty() {
                true => own(cx),
                false => selected.clone().into(),
            };
            write(&text, cx);
        }),
    );
    let Some(all) = all.cloned() else {
        return menu;
    };
    menu.item(
        PopupMenuItem::new(language::text(cx, "session.view.copy_all")).on_click(
            move |_, _, cx| {
                let text = all(cx);
                write(&text, cx);
            },
        ),
    )
}

/// A text as it is, never read as Markdown or a link, its control and bidi
/// characters replaced, so that a selection has none. It takes the style
/// around it. `id` is unique among the texts of its view.
pub fn text(id: impl Into<SharedString>, shown: impl Into<SharedString>) -> Text {
    Text {
        id: ElementId::from(id.into()),
        shown: literal(&shown.into()).into(),
        own: None,
        all: None,
        pressed: false,
        style: StyleRefinement::default(),
    }
}

#[derive(IntoElement)]
pub struct Text {
    id: ElementId,
    shown: SharedString,
    own: Option<Source>,
    all: Option<Source>,
    pressed: bool,
    style: StyleRefinement,
}

impl Text {
    /// What it copies, where that is not what is drawn.
    pub fn copies(mut self, own: Source) -> Self {
        self.own = Some(own);
        self
    }

    /// The block it is part of, which Copy all takes.
    pub fn all(mut self, all: Option<Source>) -> Self {
        self.all = all;
        self
    }

    /// Inside something that is pressed: nothing to select there.
    pub fn pressed(mut self) -> Self {
        self.pressed = true;
        self
    }
}

impl Styled for Text {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

thread_local! {
    /// The window being drawn and its texts drawn so far in this frame.
    static DRAWN: Cell<(u64, u64)> = const { Cell::new((0, 0)) };
}

/// A text's place among those drawn, the same while what is above it is: a
/// selection over several is made and copied in that order.
fn place(window: &Window, cx: &mut App) -> u64 {
    let drawn = window.window_handle().window_id().as_u64();
    let (of, mut at) = DRAWN.get();
    if of != drawn {
        at = 0;
        // The next frame counts from the start.
        cx.defer(|_| DRAWN.set((0, 0)));
    }
    DRAWN.set((drawn, at + 1));
    at
}

impl RenderOnce for Text {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let own = self.own.unwrap_or_else(|| of(self.shown.clone()));
        let element = div().id(self.id).max_w_full().refine_style(&self.style);
        let element = match self.pressed {
            true => element.child(self.shown.clone()),
            false => {
                let words = SelectableText::new("text", self.shown.clone());
                element.child(words.document_order(place(window, cx)))
            }
        };
        menu(element, of(self.shown), own, self.all)
    }
}

/// Marks what `element` draws for the tests.
#[allow(unused_variables, unused_mut)]
fn probed<E: ParentElement>(mut element: E, drawn: &Source, source: &Source) -> E {
    #[cfg(test)]
    element.extend([probe(drawn.clone(), source.clone()).into_any_element()]);
    element
}

/// `element` with a text's menu on right-click, for what is not a plain
/// [`text`]: a field, a document, an option. `drawn` says what it shows,
/// which only the tests ask.
pub fn menu<E>(
    element: E,
    drawn: Source,
    own: Source,
    all: Option<Source>,
) -> gpui_kit::component::menu::ContextMenu<E>
where
    E: gpui_kit::InteractiveElement + ParentElement + Styled,
{
    probed(element, &drawn, &own)
        .context_menu(move |menu, window, cx| items(menu, &own, all.as_ref(), window, cx))
}

/// `block` with a Copy button in its corner while the pointer is over it, as
/// a conversation's message has. The button takes no room.
pub fn hover(id: impl Into<SharedString>, block: Div, source: Source, cx: &App) -> Div {
    let id: SharedString = id.into();
    let button = SharedString::from(format!("{id}-copy"));
    let selector = button.to_string();
    let label = language::text(cx, "session.view.copy");
    div()
        .relative()
        .min_w_0()
        .group(id.clone())
        .child(block)
        .child(
            div()
                .absolute()
                .top_0()
                .right_0()
                .invisible()
                .group_hover(id, |style| style.visible())
                .child(
                    ActionButton::new(button)
                        .ghost()
                        .xsmall()
                        .text_color(ui::faint())
                        .bg(ui::surface())
                        .icon(Icon::new(IconName::Copy))
                        .tooltip(label)
                        .debug_selector(move || selector)
                        .on_click(move |_, _, cx| {
                            cx.stop_propagation();
                            let text = source(cx);
                            write(&text, cx);
                        }),
                ),
        )
}

/// Records, for tests, what is drawn over the element it is laid in.
#[cfg(test)]
fn probe(shown: Source, source: Source) -> impl IntoElement {
    use gpui_kit::{Styled as _, canvas};
    div().absolute().inset_0().child(
        canvas(
            move |bounds, window, cx| {
                let path =
                    window.with_global_id(ElementId::Name("copy".into()), |id, _| format!("{id}"));
                drawn::record(drawn::Text {
                    path,
                    bounds: bounds.intersect(&window.content_mask().bounds),
                    shown: shown(cx),
                    source: source(cx),
                });
            },
            |_, _, _, _| {},
        )
        .size_full(),
    )
}

/// An uppercase section label, copied as it is written.
pub fn label(id: impl Into<SharedString>, said: impl Into<SharedString>) -> Div {
    let said: SharedString = said.into();
    let shown = said.to_uppercase();
    ui::section_frame().child(text(id, shown).copies(of(said)))
}

/// A chip whose words can be taken.
pub fn chip(words: Text, color: Hsla) -> Div {
    ui::chip_frame(color).child(words)
}

/// A notice, with its Copy button. `id` names the button.
pub fn notice(id: impl Into<SharedString>, level: NoticeLevel, said: &str, cx: &App) -> Div {
    let id: SharedString = id.into();
    let said = SharedString::from(said.to_owned());
    let words = text(format!("{id}-text"), said.clone());
    hover(id, ui::notice_of(level, words), of(said), cx)
}

/// What the tests find on screen: every text this module drew, and what it
/// copies.
#[cfg(test)]
pub mod drawn {
    use gpui_kit::{Bounds, Pixels, SharedString};
    use std::cell::RefCell;

    pub struct Text {
        /// The element path it is drawn at, unique in a frame.
        pub path: String,
        /// Where it shows, clipped.
        pub bounds: Bounds<Pixels>,
        pub shown: SharedString,
        pub source: SharedString,
    }

    thread_local! {
        static ALL: RefCell<Vec<Text>> = const { RefCell::new(Vec::new()) };
    }

    /// The texts drawn since the last call.
    pub fn take() -> Vec<Text> {
        ALL.take()
    }

    pub(super) fn record(text: Text) {
        ALL.with_borrow_mut(|all| all.push(text));
    }
}
