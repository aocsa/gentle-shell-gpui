//! A searchable list of models grouped by provider, in an island like the
//! composer's picker, with ↑/↓/Enter/Esc: the model picker of a Profiles row
//! and of a review's reviewers. The screen that opens it holds its state and
//! makes the popover; this draws the list and says what a key does.

use std::rc::Rc;

use gentle_core::profiles::{ModelChoice, normalize_model_id};
use gpui_kit::assets::IconName;
use gpui_kit::component::input::InputState;
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::{ActiveTheme as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use super::ui;

/// What a row of the picker sets.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pick {
    /// No model of its own (leave untouched / inherit).
    Inherit,
    /// `models[i]`.
    Model(usize),
    /// Type a model id.
    Custom,
}

/// A line of the list: a provider heading or something to pick.
#[derive(Clone, Copy)]
pub enum Row {
    Provider(usize),
    Pick(Pick),
}

/// What a key does to the open list.
pub enum Key {
    /// Move the cursor to this pick.
    Move(usize),
    /// Choose the pick at this place.
    Choose(usize),
    Close,
}

/// The list for `query`: the inherit choice (where there is one, and only
/// while not searching), the matching models under their provider, then the
/// custom id.
pub fn rows(models: &[ModelChoice], query: &str, inherit: bool) -> Vec<Row> {
    let mut rows = Vec::new();
    if inherit && query.trim().is_empty() {
        rows.push(Row::Pick(Pick::Inherit));
    }
    let mut provider: Option<&str> = None;
    for (i, model) in models.iter().enumerate() {
        if !model.matches(query) || normalize_model_id(&model.route_id()).is_none() {
            continue;
        }
        if provider != Some(model.provider.as_str()) {
            provider = Some(&model.provider);
            rows.push(Row::Provider(i));
        }
        rows.push(Row::Pick(Pick::Model(i)));
    }
    rows.push(Row::Pick(Pick::Custom));
    rows
}

pub fn picks(rows: &[Row]) -> Vec<Pick> {
    rows.iter()
        .filter_map(|row| match row {
            Row::Pick(pick) => Some(*pick),
            Row::Provider(_) => None,
        })
        .collect()
}

/// Brings the pick at `cursor` into sight.
pub fn scroll_to(rows: &[Row], cursor: usize, scroll: &ScrollHandle) {
    let mut seen = 0;
    for (index, row) in rows.iter().enumerate() {
        if let Row::Pick(_) = row {
            if seen == cursor {
                scroll.scroll_to_item(index);
                return;
            }
            seen += 1;
        }
    }
}

/// What `keystroke` does with the cursor at `cursor` of `picks` choices;
/// `None` when the list leaves the key alone.
pub fn key(keystroke: &Keystroke, cursor: usize, picks: usize) -> Option<Key> {
    let m = &keystroke.modifiers;
    if m.platform || m.control || m.alt {
        return None;
    }
    let cursor = cursor.min(picks.saturating_sub(1));
    Some(match keystroke.key.as_str() {
        "up" => Key::Move((cursor + picks - 1) % picks),
        "down" => Key::Move((cursor + 1) % picks),
        "enter" => Key::Choose(cursor),
        "escape" => Key::Close,
        _ => return None,
    })
}

/// What a click on a row does.
pub type OnPick = Rc<dyn Fn(Pick, &mut Window, &mut App)>;

/// What one draw of the open list shows.
pub struct List {
    /// Starts the ids and test names of its parts.
    pub id: &'static str,
    pub models: Rc<Vec<ModelChoice>>,
    pub rows: Vec<Row>,
    pub cursor: usize,
    pub search: Entity<InputState>,
    pub scroll: ScrollHandle,
    /// The chosen model: `Some(None)` for inherit, `None` when no one row is.
    pub current: Option<Option<String>>,
    pub inherit: SharedString,
    /// The custom row's words, with and without a model that matches.
    pub custom: SharedString,
    pub no_match: SharedString,
    /// A line over the rows, such as that the models are loading.
    pub note: Option<SharedString>,
    pub pick: OnPick,
}

impl List {
    /// The island; the caller sets its width.
    pub fn island(&self, cx: &App) -> Div {
        let prefix = self.id;
        let models = &self.models;
        let mut list = v_flex()
            .id(SharedString::from(format!("{prefix}-list")))
            .max_h(rems(360. / 16.))
            .overflow_y_scroll()
            .track_scroll(&self.scroll)
            .px(rems(6. / 16.))
            .pb(rems(6. / 16.));
        let mut index = 0;
        let matched = self
            .rows
            .iter()
            .any(|r| matches!(r, Row::Pick(Pick::Model(_))));
        for row in &self.rows {
            let pick = match row {
                Row::Provider(i) => {
                    let provider = models[*i].provider.clone();
                    list = list.child(
                        h_flex()
                            .gap_1p5()
                            .px_2()
                            .pt_2()
                            .pb_1()
                            .child(
                                div()
                                    .size(rems(6. / 16.))
                                    .rounded_full()
                                    .bg(ui::provider_color(&provider)),
                            )
                            .child(ui::section_label(provider)),
                    );
                    continue;
                }
                Row::Pick(pick) => *pick,
            };
            let highlighted = index == self.cursor;
            index += 1;
            let current = &self.current;
            let (title, detail, icon, chosen): (SharedString, Option<SharedString>, _, _) =
                match pick {
                    Pick::Inherit => (self.inherit.clone(), None, None, *current == Some(None)),
                    Pick::Model(i) => {
                        let model = &models[i];
                        (
                            model.name.clone().into(),
                            Some(model.id.clone().into()),
                            None,
                            current.as_ref().and_then(Option::as_deref)
                                == Some(model.route_id().as_str()),
                        )
                    }
                    Pick::Custom => (
                        if matched {
                            self.custom.clone()
                        } else {
                            self.no_match.clone()
                        },
                        None,
                        Some(IconName::Plus),
                        false,
                    ),
                };
            let selector = match pick {
                Pick::Inherit => format!("{prefix}-row-inherit"),
                Pick::Model(i) => format!("{prefix}-row-{}", models[i].route_id()),
                Pick::Custom => format!("{prefix}-row-custom"),
            };
            let name = title.clone();
            let choose = self.pick.clone();
            list = list.child(
                ui::picker_row(
                    ElementId::NamedInteger(format!("{prefix}-row").into(), index as u64),
                    highlighted,
                    chosen,
                    icon,
                    v_flex()
                        .flex_1()
                        .min_w_0()
                        .child(
                            div()
                                .truncate()
                                .text_size(rems(13. / 16.))
                                .text_color(match pick {
                                    _ if chosen => ui::accent(),
                                    Pick::Model(_) => ui::fg(),
                                    _ => ui::muted(),
                                })
                                .child(title),
                        )
                        .children(detail.map(|id| {
                            div()
                                .truncate()
                                .font_family(ui::mono())
                                .text_size(ui::code_rems(11.))
                                .text_color(ui::faint())
                                .child(id)
                        })),
                )
                .debug_selector(move || selector)
                .role(Role::ListBoxOption)
                .aria_label(name)
                .aria_selected(chosen)
                .when(pick == Pick::Custom, |d| d.mt_1())
                .on_click(move |_, window, cx| choose(pick, window, cx))
                .test_support(),
            );
        }
        let note = self.note.clone().map(|note| {
            let selector = format!("{prefix}-loading");
            div()
                .debug_selector(move || selector)
                .px_4()
                .py_1()
                .text_size(rems(12. / 16.))
                .text_color(ui::muted())
                .child(note)
        });
        let content = v_flex()
            .w_full()
            .font_family(cx.theme().font_family.clone())
            .text_color(ui::fg())
            .child(ui::search_well(&self.search))
            .children(note)
            .child(
                div()
                    .relative()
                    .child(list)
                    .vertical_scrollbar(&self.scroll),
            );
        ui::island(cx).child(ui::popover_in(
            ElementId::Name(format!("{prefix}-in").into()),
            content,
        ))
    }
}
