//! The small sheet the + of the sidebar's Projects opens: a name, and the
//! folder its orchestrator works in, picked with the explorer or among the
//! recent ones. Tab and Shift-Tab move between its fields, Esc closes, ↵ in
//! the name or ⌘↵ (Ctrl+↵) anywhere makes the project, which then opens.

use gentle_core::list_nav;
use gentle_core::remote_machines::THIS_MACHINE;
use gpui_kit::assets::IconName;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::{Sizable as _, h_flex, v_flex};
use gpui_kit::*;

use crate::shared::{button::ActionButton, language, ui};

/// The sheet's width, in px at 100 %.
const SHEET_WIDTH: f32 = 320.;

/// How many recent folders it offers.
const RECENT: usize = 5;

pub(crate) enum NewProjectEvent {
    /// Pick the folder with the explorer, from the one chosen so far.
    Browse(Option<String>),
    /// Made: the project and its orchestrator's session.
    Created {
        project: String,
        session: String,
    },
    Close,
}

impl EventEmitter<NewProjectEvent> for NewProjectSheet {}

pub(crate) struct NewProjectSheet {
    name: Entity<InputState>,
    folder: Option<String>,
    recent: Vec<String>,
    folder_focus: FocusHandle,
    recent_focus: Vec<FocusHandle>,
    create_focus: FocusHandle,
    saving: bool,
    error: Option<String>,
    _subscriptions: Vec<Subscription>,
}

impl NewProjectSheet {
    pub(crate) fn new(
        folder: Option<String>,
        mut recent: Vec<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        recent.truncate(RECENT);
        let name = cx.new(|cx| {
            InputState::new(window, cx).placeholder(language::text(cx, "projects.new.name"))
        });
        name.update(cx, |input, cx| input.focus(window, cx));
        let subscriptions = vec![cx.subscribe_in(
            &name,
            window,
            |this, input, event: &InputEvent, window, cx| match event {
                InputEvent::Change => {
                    super::hold_to(input, super::NAME_LIMIT, window, cx);
                    cx.notify()
                }
                InputEvent::PressEnter { .. } => this.create(cx),
                _ => {}
            },
        )];
        Self {
            recent_focus: recent.iter().map(|_| cx.focus_handle()).collect(),
            name,
            folder,
            recent,
            folder_focus: cx.focus_handle(),
            create_focus: cx.focus_handle(),
            saving: false,
            error: None,
            _subscriptions: subscriptions,
        }
    }

    /// The folder the explorer picked.
    pub(crate) fn set_folder(&mut self, folder: String, cx: &mut Context<Self>) {
        self.folder = Some(folder);
        cx.notify();
    }

    fn stops(&self, cx: &App) -> Vec<FocusHandle> {
        let mut stops = vec![
            self.name.read(cx).focus_handle(cx),
            self.folder_focus.clone(),
        ];
        stops.extend(self.recent_focus.iter().cloned());
        stops.push(self.create_focus.clone());
        stops
    }

    fn step(&mut self, forward: bool, window: &mut Window, cx: &mut Context<Self>) {
        let stops = self.stops(cx);
        let at = stops
            .iter()
            .position(|stop| stop.contains_focused(window, cx))
            .unwrap_or(0);
        let next = list_nav::cycle(at, stops.len(), forward);
        if next == 0 {
            self.name.update(cx, |input, cx| input.focus(window, cx));
        } else {
            stops[next].focus(window, cx);
        }
        cx.notify();
    }

    fn ready(&self, cx: &App) -> bool {
        !self.saving && !self.name.read(cx).value().trim().is_empty()
    }

    fn create(&mut self, cx: &mut Context<Self>) {
        if !self.ready(cx) {
            return;
        }
        let name = self.name.read(cx).value().to_string();
        let folder = self.folder.clone().unwrap_or_else(|| "~".into());
        match super::client::create(THIS_MACHINE, &name, &folder, cx) {
            Err(why) => self.error = Some(why),
            Ok(answer) => {
                self.error = None;
                self.saving = true;
                cx.spawn(async move |sheet, cx| {
                    let outcome = answer.recv().await.unwrap_or_else(|_| Err(String::new()));
                    let _ = sheet.update(cx, |this, cx| {
                        this.saving = false;
                        match outcome {
                            Ok((project, session)) => {
                                cx.emit(NewProjectEvent::Created { project, session })
                            }
                            Err(why) if why.is_empty() => {
                                this.error = Some(language::text(cx, "projects.unconfirmed"))
                            }
                            Err(why) => this.error = Some(why),
                        }
                        cx.notify();
                    });
                })
                .detach();
            }
        }
        cx.notify();
    }

    fn on_key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let keystroke = &event.keystroke;
        let secondary = if cfg!(target_os = "macos") {
            keystroke.modifiers.platform
        } else {
            keystroke.modifiers.control
        };
        let press = matches!(keystroke.key.as_str(), "enter" | "space");
        match keystroke.key.as_str() {
            "escape" => cx.emit(NewProjectEvent::Close),
            "tab" => self.step(!keystroke.modifiers.shift, window, cx),
            "enter" if secondary => self.create(cx),
            _ if press && self.folder_focus.is_focused(window) => {
                cx.emit(NewProjectEvent::Browse(self.folder.clone()))
            }
            _ if press && self.create_focus.is_focused(window) => self.create(cx),
            _ if press => {
                let Some(at) = (self.recent_focus.iter()).position(|f| f.is_focused(window)) else {
                    return;
                };
                let folder = self.recent[at].clone();
                self.set_folder(folder, cx);
            }
            _ => return,
        }
        cx.stop_propagation();
    }
}

fn caption(text: String) -> Div {
    div().pt_1().text_xs().text_color(ui::muted()).child(text)
}

impl Render for NewProjectSheet {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let ready = self.ready(cx);
        let chosen = self.folder.is_some();
        let folder: SharedString = self
            .folder
            .clone()
            .unwrap_or_else(|| language::text(cx, "projects.new.home"))
            .into();
        let tip = folder.clone();
        let mut recent = v_flex().gap_px();
        for (i, path) in self.recent.iter().enumerate() {
            let picked = self.folder.as_deref() == Some(path.as_str());
            let (path, tip) = (path.clone(), SharedString::from(path.clone()));
            recent = recent.child(
                ui::picker_row(
                    ("new-project-recent", i),
                    false,
                    picked,
                    Some(IconName::Folder),
                    div()
                        .flex_1()
                        .min_w_0()
                        .overflow_hidden()
                        .whitespace_nowrap()
                        .text_ellipsis_start()
                        .font_family(ui::mono())
                        .text_size(ui::code_rems(12.))
                        .child(path.clone()),
                )
                .role(Role::ListBoxOption)
                .aria_label(tip.clone())
                .aria_selected(picked)
                .debug_selector(move || format!("new-project-recent-{i}"))
                .track_focus(&self.recent_focus[i])
                .border_1()
                .border_color(transparent_black())
                .focus_visible(|s| s.border_color(ui::petal()))
                .tooltip(move |window, cx| ui::tooltip(tip.clone()).build(window, cx))
                .on_click(cx.listener(move |this, _, _, cx| this.set_folder(path.clone(), cx)))
                .test_support(),
            );
        }
        let error = self.error.clone().map(|why| {
            div()
                .text_xs()
                .text_color(ui::warning())
                .whitespace_normal()
                .debug_selector(|| "new-project-error".into())
                .child(why)
        });
        let sheet = ui::island(cx)
            .debug_selector(|| "new-project-sheet".into())
            .occlude()
            .w(rems(SHEET_WIDTH / 16.))
            .max_w(window.viewport_size().width - px(16.))
            .p_3()
            .gap_1()
            .text_size(rems(13. / 16.))
            .on_key_down(cx.listener(Self::on_key))
            .on_mouse_down_out(cx.listener(|_, _, _, cx| cx.emit(NewProjectEvent::Close)))
            .child(
                div()
                    .text_sm()
                    .font_weight(FontWeight::MEDIUM)
                    .child(language::text(cx, "projects.new")),
            )
            .child(caption(language::text(cx, "projects.new.name")))
            .child(
                ui::field()
                    .debug_selector(|| "new-project-name".into())
                    .child(Input::new(&self.name).appearance(false).small()),
            )
            .child(caption(language::text(cx, "projects.new.folder")))
            .child(
                h_flex()
                    .min_w_0()
                    .gap_1p5()
                    .child(
                        div()
                            .id("new-project-folder")
                            .role(Role::Button)
                            .aria_label(folder.clone())
                            .debug_selector(|| "new-project-folder".into())
                            .track_focus(&self.folder_focus)
                            .flex_1()
                            .min_w_0()
                            .h(rems(30. / 16.))
                            .flex()
                            .items_center()
                            .px_2()
                            .rounded_lg()
                            .bg(ui::well())
                            .border_1()
                            .border_color(ui::input())
                            .focus_visible(|s| s.border_color(ui::petal()))
                            .cursor_pointer()
                            .tooltip(move |window, cx| ui::tooltip(tip.clone()).build(window, cx))
                            .on_click(cx.listener(|this, _, _, cx| {
                                cx.emit(NewProjectEvent::Browse(this.folder.clone()))
                            }))
                            .child(
                                div()
                                    .min_w_0()
                                    .overflow_hidden()
                                    .whitespace_nowrap()
                                    .text_ellipsis_start()
                                    .font_family(ui::mono())
                                    .text_size(ui::code_rems(12.))
                                    .text_color(if chosen { ui::fg() } else { ui::faint() })
                                    .child(folder),
                            )
                            .test_support(),
                    )
                    .child(
                        ActionButton::new("new-project-browse")
                            .secondary()
                            .small()
                            .flex_none()
                            .label(language::text(cx, "bots.new.browse"))
                            .debug_selector(|| "new-project-browse".into())
                            .on_click(cx.listener(|this, _, _, cx| {
                                cx.emit(NewProjectEvent::Browse(this.folder.clone()))
                            })),
                    ),
            )
            .child(recent)
            .children(error)
            .child(
                h_flex()
                    .pt_2()
                    .gap_2()
                    .child(
                        ActionButton::new("new-project-cancel")
                            .ghost()
                            .small()
                            .flex_none()
                            .label(language::text(cx, "bots.new.cancel"))
                            .on_click(cx.listener(|_, _, _, cx| cx.emit(NewProjectEvent::Close))),
                    )
                    .child(div().flex_1())
                    .child(
                        div()
                            .flex_none()
                            .track_focus(&self.create_focus)
                            .rounded_lg()
                            .border_1()
                            .border_color(transparent_black())
                            .focus_visible(|s| s.border_color(ui::petal()))
                            .child(
                                ActionButton::new("new-project-create")
                                    .primary()
                                    .small()
                                    .label(language::text(cx, "projects.create"))
                                    .loading(self.saving)
                                    .disabled(!ready)
                                    .debug_selector(|| "new-project-create".into())
                                    .on_click(cx.listener(|this, _, _, cx| this.create(cx))),
                            ),
                    ),
            );
        if cx.reduce_motion() {
            sheet.into_any_element()
        } else {
            ui::popover_in("new-project-in", sheet).into_any_element()
        }
    }
}
