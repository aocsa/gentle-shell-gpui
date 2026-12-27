//! A row's model picker, the app's model menu (`shared/model_menu.rs`) with
//! the inherit choice: what it is opened on and what a pick sets.

use std::rc::Rc;

use crate::shared::button::ActionButton;
use gentle_core::profiles::{Shared, normalize_model_id};
use gpui_kit::component::popover::Popover;
use gpui_kit::*;

use crate::features::profiles::ProfilesView;
use crate::shared::language;
use crate::shared::model_menu::{self, Key, List, Pick, Row};

impl ProfilesView {
    /// The list for the current search, the inherit choice included.
    fn model_rows(&self, cx: &App) -> Vec<Row> {
        let query = self.model_search.read(cx).value().to_string();
        model_menu::rows(&self.models, &query, true)
    }

    /// Open the picker on route `key` (closing any other), or close it.
    pub(super) fn set_model_menu(
        &mut self,
        key: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.model_menu == key {
            return;
        }
        self.model_menu = key.clone();
        if let Some(key) = key {
            self.model_search.update(cx, |state, cx| {
                state.set_value("", window, cx);
                state.focus(window, cx);
            });
            // Start on the row's own model, so Enter keeps it.
            let current = self.row_model(&key);
            let rows = self.model_rows(cx);
            let picks = model_menu::picks(&rows);
            self.model_cursor = picks
                .iter()
                .position(|pick| match (pick, &current) {
                    (Pick::Inherit, Shared::Same(None)) => true,
                    (Pick::Model(i), Shared::Same(Some(id))) => self.models[*i].route_id() == *id,
                    _ => false,
                })
                .unwrap_or(0);
            self.scroll_to_cursor(&rows);
        }
        cx.notify();
    }

    fn scroll_to_cursor(&self, rows: &[Row]) {
        model_menu::scroll_to(rows, self.model_cursor, &self.model_scroll);
    }

    /// ↑/↓/Enter/Esc while the model picker is open; Esc for the effort menu.
    pub(in crate::features::profiles) fn model_menu_key(
        &mut self,
        keystroke: &Keystroke,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.effort_menu.is_some() && keystroke.key == "escape" {
            self.effort_menu = None;
            cx.notify();
            return true;
        }
        let Some(key) = self.model_menu.clone() else {
            return false;
        };
        let rows = self.model_rows(cx);
        let picks = model_menu::picks(&rows);
        match model_menu::key(keystroke, self.model_cursor, picks.len()) {
            Some(Key::Move(cursor)) => {
                self.model_cursor = cursor;
                self.scroll_to_cursor(&rows);
            }
            Some(Key::Choose(cursor)) => {
                if let Some(pick) = picks.get(cursor) {
                    self.choose(&key, *pick, window, cx);
                }
            }
            Some(Key::Close) => self.set_model_menu(None, window, cx),
            None => return false,
        }
        cx.notify();
        true
    }

    fn choose(&mut self, key: &str, pick: Pick, window: &mut Window, cx: &mut Context<Self>) {
        self.set_model_menu(None, window, cx);
        match pick {
            Pick::Inherit => self.set_model(key, None, cx),
            Pick::Model(i) => {
                let id = normalize_model_id(&self.models[i].route_id());
                // An agent of the row may still have another.
                let set = self
                    .target_keys(key)
                    .iter()
                    .all(|key| self.draft.get(key).and_then(|e| e.model.as_ref()) == id.as_ref());
                if id.is_some() && !set {
                    self.set_model(key, id, cx);
                }
            }
            Pick::Custom => self.open_custom(key, window, cx),
        }
    }

    /// The picker for route `key`, opened from `trigger`.
    pub(super) fn render_model_menu(
        &self,
        key: &str,
        trigger: ActionButton,
        inherit: String,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let weak = cx.entity().downgrade();
        let open = self.model_menu.as_deref() == Some(key);
        // `None` when the agents differ: then no row is the chosen one.
        let current = match self.row_model(key) {
            Shared::Same(model) => Some(model),
            Shared::Mixed => None,
        };
        // Only the open picker builds its rows.
        let rows = if open {
            self.model_rows(cx)
        } else {
            Vec::new()
        };
        let pick = {
            let (weak, key) = (weak.clone(), key.to_string());
            Rc::new(move |pick: Pick, window: &mut Window, cx: &mut App| {
                let _ = weak.update(cx, |this, cx| this.choose(&key, pick, window, cx));
            })
        };
        let list = List {
            id: "model-menu",
            models: self.models.clone(),
            rows,
            cursor: self.model_cursor,
            search: self.model_search.clone(),
            scroll: self.model_scroll.clone(),
            current,
            inherit: inherit.into(),
            custom: language::text(cx, "profiles.menu.custom_id").into(),
            no_match: language::text(cx, "profiles.menu.no_match_custom").into(),
            note: None,
            pick,
        };
        let toggle_key = key.to_string();
        let toggle = weak;

        Popover::new(SharedString::from(format!("model-menu-{key}")))
            .anchor(Anchor::TopLeft)
            .trigger(trigger)
            .open(open)
            .track_focus(&self.model_search.focus_handle(cx))
            .on_open_change(move |open, window, cx| {
                let key = open.then(|| toggle_key.clone());
                let _ = toggle.update(cx, |this, cx| this.set_model_menu(key, window, cx));
            })
            .w(rems(420. / 16.))
            .appearance(false)
            .content(move |_, _, cx| list.island(cx).w_full().into_any_element())
    }
}
