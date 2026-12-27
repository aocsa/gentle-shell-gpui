//! The model of each reviewer: the app's model menu over the models of the
//! machine that runs the turns, asked once for each opened page and only when
//! one is needed. Where they cannot be read, the model is typed as before.

use super::*;
use crate::shared::model_menu::{self, Key, List, Pick};
use gentle_core::profiles::{ModelChoice, THINKING_LEVELS};
use gentle_core::workflows::read::model_name;
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::popover::Popover;
use std::rc::Rc;

/// The reviewers a choice is for: one, or every ticked one.
pub(super) type For = Option<String>;

/// The models of the run's machine, as far as they are known.
#[derive(Default)]
enum Listed {
    #[default]
    Unasked,
    /// Dropping it drops the answer.
    Asking {
        _task: Task<()>,
    },
    Known(Rc<Vec<ModelChoice>>),
    Failed(Error),
}

#[derive(Default)]
pub(super) struct Models {
    list: Listed,
    open: Option<For>,
    search: Option<Entity<InputState>>,
    cursor: usize,
    scroll: ScrollHandle,
    /// Reviewers whose model is typed: they offer every effort.
    typing: BTreeSet<String>,
    /// The field that types one model for every ticked reviewer, while open.
    all: Option<Entity<InputState>>,
    subscriptions: Vec<Subscription>,
}

impl Models {
    fn known(&self) -> Rc<Vec<ModelChoice>> {
        match &self.list {
            Listed::Known(models) => models.clone(),
            _ => Default::default(),
        }
    }

    fn listed(&self, route: &str) -> Option<ModelChoice> {
        self.known().iter().find(|m| m.route_id() == route).cloned()
    }

    /// The page was left: the next one asks again.
    pub(super) fn leave(&mut self) {
        self.list = Listed::Unasked;
        self.open = None;
        self.all = None;
        self.typing.clear();
    }
}

impl Review {
    /// Makes the menu's search field and keys, once.
    pub(super) fn models_ready(&mut self, w: &mut Window, cx: &mut Cx) {
        if self.models.search.is_some() {
            return;
        }
        let search =
            cx.new(|cx| InputState::new(w, cx).placeholder(text(cx, "profiles.search_models")));
        let view = cx.weak_entity();
        self.models.subscriptions = vec![
            cx.subscribe(&search, |v, _, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    v.pr.models.cursor = 0;
                    v.pr.models.scroll.scroll_to_item(0);
                    cx.notify();
                }
            }),
            // Before the search field and the workspace's Esc.
            cx.intercept_keystrokes(move |event, window, cx| {
                let taken = view
                    .update(cx, |v, cx| v.model_key(&event.keystroke, window, cx))
                    .unwrap_or(false);
                if taken {
                    cx.stop_propagation();
                }
            }),
        ];
        self.models.search = Some(search);
    }

    /// Asks for the list, unless it was asked for this page.
    fn ask_models(&mut self, cx: &mut Cx) {
        if !matches!(self.models.list, Listed::Unasked) {
            return;
        }
        let id = self.key.0.clone();
        let task = cx.spawn(async move |this, cx| {
            let target = super::place::target(&this, cx);
            let answer = cx
                .background_executor()
                .spawn(async move {
                    let answer: Value = call_on(&target?, "models.list", json!({}))?;
                    listed_models(&answer).ok_or(Error::Invalid)
                })
                .await;
            _ = this.update(cx, |v, cx| {
                if v.pr.key.0 != id {
                    return;
                }
                match answer {
                    Ok(models) => v.pr.models.list = Listed::Known(Rc::new(models)),
                    Err(error) => {
                        v.pr.models.list = Listed::Failed(error);
                        v.pr.models.open = None;
                        v.pr.models.all = None;
                    }
                }
                if let Some(target) = v.pr.models.open.clone() {
                    v.pr.cursor_on_current(&target, cx);
                }
                cx.notify();
            });
        });
        self.models.list = Listed::Asking { _task: task };
    }

    /// Asks when the page shows a model that needs its name.
    pub(super) fn ask_for_names(&mut self, cx: &mut Cx) {
        let named = |key: &String| !self.value(&format!("{key}-model"), cx).is_empty();
        if self.selected.iter().any(named) {
            self.ask_models(cx);
        }
    }

    fn ticked(&self) -> Vec<String> {
        list(&self.catalog["reviewers"])
            .iter()
            .map(|r| field(r, "key").to_owned())
            .filter(|key| self.selected.contains(key))
            .collect()
    }

    /// The model `target` has; `None` when its reviewers differ.
    fn current_model(&self, target: &For, cx: &App) -> Option<String> {
        let keys = match target {
            Some(key) => vec![key.clone()],
            None => self.ticked(),
        };
        let mut models = keys
            .iter()
            .map(|key| self.value(&format!("{key}-model"), cx));
        let first = models.next()?;
        models.all(|model| model == first).then_some(first)
    }

    fn model_rows(&self, cx: &App) -> Vec<model_menu::Row> {
        let query = self.models.search.as_ref();
        let query = query.map(|s| s.read(cx).value().to_string());
        model_menu::rows(&self.models.known(), &query.unwrap_or_default(), false)
    }

    /// The menu starts on the current model, so Enter keeps it.
    fn cursor_on_current(&mut self, target: &For, cx: &App) {
        let current = self.current_model(target, cx);
        let rows = self.model_rows(cx);
        let models = self.models.known();
        self.models.cursor = model_menu::picks(&rows)
            .iter()
            .position(
                |pick| matches!(pick, Pick::Model(i) if Some(models[*i].route_id()) == current),
            )
            .unwrap_or(0);
        model_menu::scroll_to(&rows, self.models.cursor, &self.models.scroll);
    }

    /// The efforts `key` offers: all of them for a typed or unknown model,
    /// else those it takes and the one it already has.
    pub(super) fn efforts(&self, key: &str, cx: &App) -> Vec<&'static str> {
        let model = self.value(&format!("{key}-model"), cx);
        let listed = self.models.listed(&model);
        match listed.filter(|_| !self.models.typing.contains(key)) {
            Some(listed) => {
                let chosen = self.value(&format!("{key}-effort"), cx);
                THINKING_LEVELS
                    .into_iter()
                    .filter(|level| listed.thinking_levels.contains(level) || *level == chosen)
                    .collect()
            }
            None => THINKING_LEVELS.to_vec(),
        }
    }

    /// The menu of `target`, opened from `trigger`.
    fn model_menu(&self, id: &str, target: For, trigger: ActionButton, cx: &Cx) -> AnyElement {
        let Some(search) = self.models.search.clone() else {
            return trigger.into_any_element();
        };
        let open = self.models.open.as_ref() == Some(&target);
        let loading = matches!(self.models.list, Listed::Asking { .. });
        let custom: SharedString = text(cx, "workflows.models.type").into();
        let view = cx.weak_entity();
        let pick = {
            let (view, target) = (view.clone(), target.clone());
            Rc::new(move |pick: Pick, window: &mut Window, cx: &mut App| {
                let _ = view.update(cx, |v, cx| v.pick_model(&target, pick, window, cx));
            })
        };
        let list = List {
            id: "pr-model",
            models: self.models.known(),
            rows: if open { self.model_rows(cx) } else { vec![] },
            cursor: self.models.cursor,
            search: search.clone(),
            scroll: self.models.scroll.clone(),
            current: self.current_model(&target, cx).map(Some),
            inherit: Default::default(),
            no_match: if loading {
                custom.clone()
            } else {
                text(cx, "workflows.models.noMatch").into()
            },
            custom,
            note: loading.then(|| text(cx, "workflows.models.loading").into()),
            pick,
        };
        Popover::new(SharedString::from(id.to_owned()))
            .anchor(Anchor::TopLeft)
            .trigger(trigger)
            .open(open)
            .track_focus(&search.focus_handle(cx))
            .on_open_change(move |open, window, cx| {
                let _ = view.update(cx, |v, cx| {
                    if *open {
                        v.open_models(target.clone(), window, cx);
                    } else if v.pr.models.open.as_ref() == Some(&target) {
                        v.pr.models.open = None;
                        cx.notify();
                    }
                });
            })
            .appearance(false)
            .content(move |_, window, cx| {
                // As wide as the Profiles one, inside a narrow window.
                let width = rems(420. / 16.).to_pixels(window.rem_size());
                let room = window.viewport_size().width - px(16.);
                list.island(cx).w(width.min(room)).into_any_element()
            })
            .into_any_element()
    }

    /// A ticked reviewer's model: a button with its name, and the field where
    /// it is typed.
    pub(super) fn model_control(&self, key: &str, cx: &Cx) -> Div {
        let name = format!("{key}-model");
        let typed = text(cx, "workflows.prModel");
        if matches!(self.models.list, Listed::Failed(_)) {
            return self.entry(&name, typed);
        }
        let value = self.value(&name, cx);
        let shown = match self.models.listed(&value) {
            Some(model) => model.name,
            None if value.is_empty() => text(cx, "workflows.models.choose"),
            None => literal(model_name(&value)),
        };
        let id = format!("pr-model-pick-{key}");
        let selector = id.clone();
        let trigger = ui::tab_stop(ActionButton::new(SharedString::from(id)).copyable())
            .small()
            .w_full()
            .dropdown_caret(true)
            .debug_selector(move || selector)
            .label(shown);
        let open = self.models.open == Some(Some(key.to_owned()));
        let trigger = if value.is_empty() || open {
            // Over its open list it would cover the search.
            trigger
        } else {
            // The provider too: two may serve the same model.
            trigger.tooltip(literal(&value))
        };
        let menu = self.model_menu(
            &format!("pr-model-menu-{key}"),
            Some(key.to_owned()),
            trigger,
            cx,
        );
        v_flex()
            .min_w_0()
            .gap_1()
            .child(copy::text(
                format!("pr-model-label-{key}"),
                text(cx, "workflows.session.model"),
            ))
            .child(v_flex().min_w_0().overflow_hidden().child(menu))
            .when(self.models.typing.contains(key), |d| {
                d.child(self.entry(&name, typed))
            })
    }

    /// "One model for all": nothing where the models cannot be listed.
    pub(super) fn model_for_all(&self, cx: &Cx) -> Option<AnyElement> {
        if matches!(self.models.list, Listed::Failed(_)) {
            return None;
        }
        let button = ui::tab_stop(ActionButton::new("pr-model-all").copyable())
            .small()
            .ghost()
            .label(text(cx, "workflows.models.all"));
        Some(if self.ticked().is_empty() {
            button
                .debug_selector(|| "pr-model-all-disabled".into())
                .disabled(true)
                .into_any_element()
        } else {
            let button = button.debug_selector(|| "pr-model-all".into());
            self.model_menu("pr-model-menu-all", None, button, cx)
        })
    }

    /// The field that types one model for every ticked reviewer.
    pub(super) fn typed_for_all(&self, cx: &Cx) -> Option<Div> {
        let field = self.models.all.as_ref()?;
        let label = text(cx, "workflows.prModel");
        let field = div()
            .id("pr-all-model")
            .debug_selector(|| "pr-all-model-field".into())
            .aria_label(label.clone())
            .flex_1()
            .min_w(rems(13.))
            .child(Input::new(field));
        let cancel = button(
            cx,
            "pr-all-model-cancel",
            text(cx, "workflows.models.cancel"),
            |v, _, _| v.pr.models.all = None,
        );
        let apply = button(
            cx,
            "pr-all-model-use",
            text(cx, "workflows.models.use"),
            |v, window, cx| v.type_for_all(window, cx),
        );
        Some(
            v_flex()
                .min_w_0()
                .gap_1()
                .child(copy::text("pr-all-model-label", label))
                .child(
                    h_flex()
                        .flex_wrap()
                        .items_center()
                        .gap_2()
                        .child(field)
                        .child(ui::tab_stop(cancel).ghost())
                        .child(ui::tab_stop(apply)),
                ),
        )
    }
}

impl WorkflowsView {
    /// Why the models are typed here, in one line.
    pub(super) fn models_failed(&self, cx: &App) -> Option<Div> {
        let Listed::Failed(error) = &self.pr.models.list else {
            return None;
        };
        let older = match error {
            #[cfg(unix)]
            Error::Service(message) => message == "unknown method",
            _ => false,
        };
        let said = if older {
            text(cx, "workflows.models.unsupported")
        } else {
            text(cx, "workflows.models.failed").replace("{error}", &self.say(error, cx))
        };
        Some(
            div()
                .debug_selector(|| "pr-models-failed".into())
                .min_w_0()
                .text_color(ui::muted())
                .child(copy::text("pr-models-failed-text", said)),
        )
    }

    pub(in crate::features::workflows) fn open_models(
        &mut self,
        target: For,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.may_choose() || self.pr.models.open.as_ref() == Some(&target) {
            return;
        }
        let Some(search) = self.pr.models.search.clone() else {
            return;
        };
        self.pr.models.open = Some(target.clone());
        search.update(cx, |state, cx| {
            state.set_value("", window, cx);
            state.focus(window, cx);
        });
        self.pr.ask_models(cx);
        self.pr.cursor_on_current(&target, cx);
        cx.notify();
    }

    /// ↑/↓/Enter/Esc while the model menu is open.
    fn model_key(
        &mut self,
        keystroke: &Keystroke,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(target) = self.pr.models.open.clone() else {
            return false;
        };
        // A menu that is out of sight leaves the keys to what has them.
        let search = self.pr.models.search.as_ref();
        if !search.is_some_and(|s| s.focus_handle(cx).is_focused(window)) {
            return false;
        }
        let rows = self.pr.model_rows(cx);
        let picks = model_menu::picks(&rows);
        match model_menu::key(keystroke, self.pr.models.cursor, picks.len()) {
            Some(Key::Move(cursor)) => {
                self.pr.models.cursor = cursor;
                model_menu::scroll_to(&rows, cursor, &self.pr.models.scroll);
            }
            Some(Key::Choose(cursor)) => {
                if let Some(pick) = picks.get(cursor) {
                    self.pick_model(&target, *pick, window, cx);
                }
            }
            Some(Key::Close) => self.pr.models.open = None,
            None => return false,
        }
        cx.notify();
        true
    }

    fn pick_model(
        &mut self,
        target: &For,
        pick: Pick,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.pr.models.open = None;
        cx.notify();
        if !self.may_choose() {
            return;
        }
        match pick {
            Pick::Model(i) => {
                if let Some(model) = self.pr.models.known().get(i) {
                    let keys = match target {
                        Some(key) => vec![key.clone()],
                        None => self.pr.ticked(),
                    };
                    self.set_models(&keys, &model.route_id(), window, cx);
                }
            }
            Pick::Custom => match target {
                Some(key) => {
                    self.pr.models.typing.insert(key.clone());
                    if let Some(field) = self.pr.fields.get(&format!("{key}-model")) {
                        field.update(cx, |field, cx| field.focus(window, cx));
                    }
                }
                None => self.open_typed_for_all(window, cx),
            },
            // Never offered here.
            Pick::Inherit => {}
        }
    }

    fn open_typed_for_all(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let field = cx.new(|cx| InputState::new(window, cx).placeholder("provider/model"));
        cx.subscribe_in(&field, window, |v, _, event: &InputEvent, window, cx| {
            if matches!(event, InputEvent::PressEnter { .. }) {
                v.type_for_all(window, cx);
                cx.notify();
            }
        })
        .detach();
        field.update(cx, |field, cx| field.focus(window, cx));
        self.pr.models.all = Some(field);
    }

    fn type_for_all(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(field) = &self.pr.models.all else {
            return;
        };
        let model = field.read(cx).value().trim().to_owned();
        if model.is_empty() || !self.may_choose() {
            return;
        }
        self.pr.models.all = None;
        self.set_models(&self.pr.ticked(), &model, window, cx);
    }

    /// Gives `keys` the model, and the nearest lower effort where a listed one
    /// does not take theirs.
    fn set_models(
        &mut self,
        keys: &[String],
        model: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let takes = self.pr.models.listed(model).map(|m| m.thinking_levels);
        for key in keys {
            self.pr.models.typing.remove(key);
            let effort = self.pr.value(&format!("{key}-effort"), cx);
            let lower = takes
                .as_deref()
                .map(|takes| effort_taken(&effort, takes).to_owned());
            for (name, value) in [("model", Some(model.to_owned())), ("effort", lower)] {
                let field = self.pr.fields.get(&format!("{key}-{name}"));
                if let (Some(field), Some(value)) = (field, value) {
                    field.update(cx, |field, cx| field.set_value(value, window, cx));
                }
            }
        }
        self.drop_post();
        self.pr.plan(cx);
    }
}
