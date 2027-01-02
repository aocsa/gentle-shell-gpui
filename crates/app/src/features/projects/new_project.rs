//! The small sheet the + of the sidebar's Projects opens: a name, the machine
//! it runs on ("Runs on", while the app has other machines), and the folder
//! there its orchestrator works in, picked with that machine's explorer or
//! among its recent ones. Tab and Shift-Tab move between its fields, Esc
//! closes, ↵ in the name or ⌘↵ (Ctrl+↵) anywhere makes the project, which
//! then opens. In the menu of "Runs on", ↑/↓ move, ↵ chooses and Esc closes
//! it; a machine that can't take a project now is listed with why.

use std::collections::{HashMap, HashSet};

use gentle_core::list_nav;
use gentle_core::remote_machines::THIS_MACHINE;
use gpui_kit::assets::IconName;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::{Icon, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use super::Support;
use crate::features::remote;
use crate::shared::{button::ActionButton, language, ui};

/// The sheet's width, in px at 100 %.
const SHEET_WIDTH: f32 = 320.;

/// How many recent folders it offers.
const RECENT: usize = 5;

pub(crate) enum NewProjectEvent {
    /// Pick the folder on `machine` with its explorer, from the one chosen
    /// so far.
    Browse {
        machine: String,
        start: Option<String>,
    },
    /// Made on `machine`: the project, its orchestrator's session and the
    /// name it was given.
    Created {
        machine: String,
        project: String,
        session: String,
        name: String,
    },
    Close,
}

impl EventEmitter<NewProjectEvent> for NewProjectSheet {}

/// Why a machine can't take a project now.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Why {
    /// It left the app's machines.
    Gone,
    /// Its server didn't say yet whether it runs projects.
    Connecting,
    Offline,
    /// Its server is too old for projects.
    Update,
    /// Its server refuses projects to this app (a paired device).
    Refuses,
}

impl Why {
    /// What its row in the menu says.
    fn short(self, cx: &App) -> String {
        let key = match self {
            Why::Gone | Why::Offline => "projects.new.offline",
            Why::Connecting => "projects.new.connecting",
            Why::Update => "projects.new.update",
            Why::Refuses => "projects.new.refuses",
        };
        language::text(cx, key)
    }

    /// What the sheet says while the machine called `name` is the chosen one.
    fn line(self, name: &str, cx: &App) -> String {
        let key = match self {
            Why::Gone => "projects.new.why.gone",
            Why::Connecting => "projects.new.why.connecting",
            Why::Offline => "workspace.machines.not_connected",
            Why::Update => "projects.new.why.update",
            Why::Refuses => "projects.new.why.refuses",
        };
        language::text(cx, key).replace("{}", name)
    }
}

/// This computer and every other machine of the app's list, as the app
/// names them: their key and name.
fn machines(cx: &App) -> Vec<(String, String)> {
    let here = language::text(cx, "settings.remote.this_machine");
    let mut all = vec![(THIS_MACHINE.to_string(), here)];
    if let Some(remote) = remote::get(cx) {
        let others = remote.other_machines();
        all.extend(others.map(|m| (m.saved.fingerprint.clone(), m.saved.name.clone())));
    }
    all
}

/// Why `machine` can't take a project now; none when it can.
fn why_not(machine: &str, cx: &App) -> Option<Why> {
    if !machines(cx).iter().any(|(key, _)| key == machine) {
        return Some(Why::Gone);
    }
    let projects = super::get(cx);
    let support = projects.map_or(Support::Unknown, |p| p.support_of(machine));
    match support {
        Support::Unknown => Some(Why::Connecting),
        _ if !projects.is_some_and(|p| p.connected(machine)) => Some(Why::Offline),
        Support::No => Some(Why::Update),
        Support::Refused => Some(Why::Refuses),
        Support::Yes => None,
    }
}

/// The folders of the sessions another machine listed, as the app has them.
fn recent_on(machine: &str, cx: &App) -> Vec<String> {
    let Some(found) = remote::get(cx)
        .and_then(|r| (r.machines().iter()).find(|m| m.saved.fingerprint == machine))
    else {
        return Vec::new();
    };
    let mut seen = HashSet::new();
    (found.sessions.iter())
        .filter_map(|session| session.cwd.clone())
        .filter(|folder| !folder.trim().is_empty() && seen.insert(folder.clone()))
        .collect()
}

pub(crate) struct NewProjectSheet {
    name: Entity<InputState>,
    /// The machine it is made on: its key and name.
    machine: (String, String),
    /// The folder picked for each machine, by its key.
    picked: HashMap<String, String>,
    /// This computer's default folder: the shown workspace's.
    here_folder: Option<String>,
    /// This computer's recent folders.
    here_recent: Vec<String>,
    /// The chosen machine's recent folders.
    recent: Vec<String>,
    /// The menu of "Runs on", when open: its highlighted row.
    menu: Option<usize>,
    runs_focus: FocusHandle,
    folder_focus: FocusHandle,
    recent_focus: Vec<FocusHandle>,
    create_focus: FocusHandle,
    saving: bool,
    error: Option<String>,
    _subscriptions: Vec<Subscription>,
}

impl NewProjectSheet {
    /// This computer's `folder` and `recent` folders; it runs on `wanted`
    /// when that machine can take a project now, else on this computer.
    pub(crate) fn new(
        folder: Option<String>,
        recent: Vec<String>,
        wanted: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let name = cx.new(|cx| {
            InputState::new(window, cx).placeholder(language::text(cx, "projects.new.name"))
        });
        name.update(cx, |input, cx| input.focus(window, cx));
        // "Runs on" is a Tab stop after the name; leaving it closes its menu.
        let runs_focus = cx.focus_handle().tab_stop(true);
        let closes = cx.on_blur(&runs_focus, window, |this, _, cx| {
            this.menu = None;
            cx.notify();
        });
        let subscriptions = vec![
            closes,
            cx.subscribe_in(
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
            ),
        ];
        let list = machines(cx);
        let machine = wanted
            .filter(|wanted| why_not(wanted, cx).is_none())
            .and_then(|wanted| list.into_iter().find(|(key, _)| *key == wanted))
            .unwrap_or_else(|| machines(cx).remove(0));
        let mut sheet = Self {
            name,
            machine,
            picked: HashMap::new(),
            here_folder: folder,
            here_recent: recent,
            recent: Vec::new(),
            menu: None,
            runs_focus,
            folder_focus: cx.focus_handle().tab_stop(true),
            recent_focus: Vec::new(),
            create_focus: cx.focus_handle().tab_stop(true),
            saving: false,
            error: None,
            _subscriptions: subscriptions,
        };
        sheet.load_recent(cx);
        sheet
    }

    /// The chosen machine's recent folders.
    fn load_recent(&mut self, cx: &mut Context<Self>) {
        let mut recent = if self.machine.0 == THIS_MACHINE {
            self.here_recent.clone()
        } else {
            recent_on(&self.machine.0, cx)
        };
        recent.truncate(RECENT);
        self.recent_focus = (recent.iter().map(|_| cx.focus_handle().tab_stop(true))).collect();
        self.recent = recent;
    }

    /// The folder picked on `machine`.
    pub(crate) fn set_folder(&mut self, machine: &str, folder: String, cx: &mut Context<Self>) {
        self.picked.insert(machine.to_string(), folder);
        cx.notify();
    }

    /// The folder for the chosen machine: the one picked for it, else its
    /// default (the shown workspace's here, the home folder elsewhere).
    fn folder(&self) -> Option<String> {
        let here = self.machine.0 == THIS_MACHINE;
        (self.picked.get(&self.machine.0).cloned())
            .or_else(|| self.here_folder.clone().filter(|_| here))
    }

    /// Whether "Runs on" shows: the app has another machine, or the chosen
    /// one is another.
    fn shows_machines(&self, cx: &App) -> bool {
        machines(cx).len() > 1 || self.machine.0 != THIS_MACHINE
    }

    /// Why the chosen machine can't take the project now, said only while
    /// "Runs on" shows.
    fn blocked(&self, cx: &App) -> Option<Why> {
        self.shows_machines(cx)
            .then(|| why_not(&self.machine.0, cx))
            .flatten()
    }

    /// Chooses the machine of row `at` of the menu, when it can take a
    /// project; the menu closes.
    fn choose(&mut self, at: usize, cx: &mut Context<Self>) {
        let Some(machine) = machines(cx).into_iter().nth(at) else {
            return;
        };
        if why_not(&machine.0, cx).is_some() {
            return;
        }
        self.menu = None;
        if machine.0 != self.machine.0 {
            self.machine = machine;
            self.error = None;
            self.load_recent(cx);
        }
        cx.notify();
    }

    /// Opens or closes the menu, highlighting the chosen machine.
    fn toggle_menu(&mut self, cx: &mut Context<Self>) {
        self.menu = match self.menu {
            Some(_) => None,
            None => Some(
                (machines(cx).iter())
                    .position(|(key, _)| *key == self.machine.0)
                    .unwrap_or(0),
            ),
        };
        cx.notify();
    }

    fn stops(&self, cx: &App) -> Vec<FocusHandle> {
        let mut stops = vec![self.name.read(cx).focus_handle(cx)];
        if self.shows_machines(cx) {
            stops.push(self.runs_focus.clone());
        }
        stops.push(self.folder_focus.clone());
        stops.extend(self.recent_focus.iter().cloned());
        stops.push(self.create_focus.clone());
        stops
    }

    fn step(&mut self, forward: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.menu = None;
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
        !self.saving && !self.name.read(cx).value().trim().is_empty() && self.blocked(cx).is_none()
    }

    fn create(&mut self, cx: &mut Context<Self>) {
        if !self.ready(cx) {
            return;
        }
        let name = self.name.read(cx).value().to_string();
        let folder = self.folder().unwrap_or_else(|| "~".into());
        let machine = self.machine.0.clone();
        match super::client::create(&machine, &name, &folder, cx) {
            Err(why) => self.error = Some(why),
            Ok(answer) => {
                self.error = None;
                self.saving = true;
                cx.spawn(async move |sheet, cx| {
                    let outcome = answer.recv().await.unwrap_or_else(|_| Err(String::new()));
                    let _ = sheet.update(cx, |this, cx| {
                        this.saving = false;
                        match outcome {
                            Ok((project, session)) => cx.emit(NewProjectEvent::Created {
                                machine,
                                project,
                                session,
                                name: name.trim().to_string(),
                            }),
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

    fn browse(&self, cx: &mut Context<Self>) {
        cx.emit(NewProjectEvent::Browse {
            machine: self.machine.0.clone(),
            start: self.folder(),
        })
    }

    /// The keys of the open menu, while "Runs on" has the keyboard: whether
    /// they were its.
    fn on_menu_key(&mut self, key: &str, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if !self.runs_focus.is_focused(window) {
            return false;
        }
        match (self.menu, key) {
            (None, "enter" | "space" | "down" | "up") => self.toggle_menu(cx),
            (Some(_), "escape") => self.toggle_menu(cx),
            (Some(at), "down" | "up") => {
                self.menu = Some(list_nav::cycle(at, machines(cx).len(), key == "down"));
                cx.notify();
            }
            (Some(at), "enter" | "space") => self.choose(at, cx),
            _ => return false,
        }
        true
    }

    fn on_key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let keystroke = &event.keystroke;
        let secondary = if cfg!(target_os = "macos") {
            keystroke.modifiers.platform
        } else {
            keystroke.modifiers.control
        };
        let press = matches!(keystroke.key.as_str(), "enter" | "space");
        if !secondary && self.on_menu_key(&keystroke.key, window, cx) {
            cx.stop_propagation();
            return;
        }
        match keystroke.key.as_str() {
            "escape" => cx.emit(NewProjectEvent::Close),
            "tab" => self.step(!keystroke.modifiers.shift, window, cx),
            "enter" if secondary => self.create(cx),
            _ if press && self.folder_focus.is_focused(window) => self.browse(cx),
            _ if press && self.create_focus.is_focused(window) => self.create(cx),
            _ if press => {
                let Some(at) = (self.recent_focus.iter()).position(|f| f.is_focused(window)) else {
                    return;
                };
                let (machine, folder) = (self.machine.0.clone(), self.recent[at].clone());
                self.set_folder(&machine, folder, cx);
            }
            _ => return,
        }
        cx.stop_propagation();
    }

    /// "Runs on": the field with the chosen machine, and its menu when open.
    fn runs_on(&self, cx: &mut Context<Self>) -> Div {
        let label = language::text(cx, "projects.new.runs_on");
        let open = self.menu.is_some();
        let icon = |key: &str| match key == THIS_MACHINE {
            true => IconName::Monitor,
            false => IconName::Server,
        };
        let field = h_flex()
            .id("new-project-runs")
            .role(Role::ComboBox)
            .aria_label(label.clone())
            .aria_value(self.machine.1.clone())
            .aria_expanded(open)
            .debug_selector(|| "new-project-runs".into())
            .track_focus(&self.runs_focus)
            .min_w_0()
            .h(rems(30. / 16.))
            .px_2()
            .gap_1p5()
            .rounded_lg()
            .bg(ui::well())
            .border_1()
            .border_color(ui::input())
            .focus_visible(|s| s.border_color(ui::petal()))
            .cursor_pointer()
            .on_click(cx.listener(|this, _, _, cx| this.toggle_menu(cx)))
            .child(
                Icon::new(icon(&self.machine.0))
                    .xsmall()
                    .text_color(ui::muted()),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .child(self.machine.1.clone()),
            )
            .child(
                Icon::new(IconName::ChevronDown)
                    .xsmall()
                    .text_color(ui::muted()),
            )
            .test_support();
        let menu = self.menu.map(|highlighted| {
            let mut rows = v_flex()
                .id("new-project-machines")
                .role(Role::ListBox)
                .aria_label(label.clone())
                .p_0p5()
                .gap_px()
                .rounded_lg()
                .bg(ui::well());
            for (i, (key, name)) in machines(cx).into_iter().enumerate() {
                let why = why_not(&key, cx);
                let chosen = key == self.machine.0;
                let (note, tone) = match why {
                    Some(why) => (why.short(cx), ui::warning()),
                    None => (language::text(cx, "projects.new.connected"), ui::success()),
                };
                let content = h_flex()
                    .flex_1()
                    .min_w_0()
                    .gap_2()
                    .text_color(if why.is_some() { ui::faint() } else { ui::fg() })
                    .child(div().flex_1().min_w_0().truncate().child(name.clone()))
                    .child(
                        div()
                            .flex_shrink_0()
                            .max_w(relative(0.5))
                            .min_w_0()
                            .truncate()
                            .text_xs()
                            .text_color(tone)
                            .child(note.clone()),
                    );
                let mut row = ui::picker_row(
                    ("new-project-machine", i),
                    i == highlighted,
                    chosen,
                    Some(icon(&key)),
                    content,
                )
                .aria_label(name)
                .debug_selector(move || format!("new-project-machine-{i}"))
                .on_click(cx.listener(move |this, _, _, cx| this.choose(i, cx)));
                if why.is_some() {
                    row = row.cursor_default().aria_description(note);
                }
                if i == highlighted {
                    row = row.aria_active_descendant();
                }
                rows = rows.child(row.test_support());
            }
            rows
        });
        v_flex()
            .gap_1()
            .child(caption(label))
            .child(field)
            .children(menu)
    }
}

fn caption(text: String) -> Div {
    div().pt_1().text_xs().text_color(ui::muted()).child(text)
}

impl Render for NewProjectSheet {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let ready = self.ready(cx);
        let shows = self.shows_machines(cx);
        let elsewhere = self.machine.0 != THIS_MACHINE;
        let place = self.machine.1.clone();
        let chosen = self.folder();
        let picked = chosen.is_some();
        let folder: SharedString = chosen
            .clone()
            .unwrap_or_else(|| language::text(cx, "projects.new.home"))
            .into();
        let tip = folder.clone();
        let mut recent = v_flex().gap_px();
        for (i, path) in self.recent.iter().enumerate() {
            let on = chosen.as_deref() == Some(path.as_str());
            let (path, tip) = (path.clone(), SharedString::from(path.clone()));
            recent = recent.child(
                ui::picker_row(
                    ("new-project-recent", i),
                    false,
                    on,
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
                .aria_selected(on)
                .debug_selector(move || format!("new-project-recent-{i}"))
                .track_focus(&self.recent_focus[i])
                .border_1()
                .border_color(transparent_black())
                .focus_visible(|s| s.border_color(ui::petal()))
                .tooltip(move |window, cx| ui::tooltip(tip.clone()).build(window, cx))
                .on_click(cx.listener(move |this, _, _, cx| {
                    let machine = this.machine.0.clone();
                    this.set_folder(&machine, path.clone(), cx)
                }))
                .test_support(),
            );
        }
        // A refusal, else why the chosen machine can't take it now.
        let blocked = self.blocked(cx).map(|why| why.line(&place, cx));
        let error = self.error.clone().map(|why| (why, "new-project-error"));
        let error = error.or(blocked.map(|why| (why, "new-project-why")));
        let error = error.map(|(why, selector)| {
            div()
                .text_xs()
                .text_color(ui::warning())
                .whitespace_normal()
                .debug_selector(move || selector.into())
                .child(why)
        });
        let (folder_caption, browse) = match (shows, elsewhere) {
            (false, _) => (
                language::text(cx, "projects.new.folder"),
                language::text(cx, "bots.new.browse"),
            ),
            (true, false) => (
                language::text(cx, "projects.new.folder_on").replace("{}", &place),
                language::text(cx, "bots.new.browse"),
            ),
            (true, true) => (
                language::text(cx, "projects.new.folder_on").replace("{}", &place),
                language::text(cx, "projects.new.browse_on").replace("{}", &place),
            ),
        };
        let stays = elsewhere.then(|| {
            div()
                .pt_1()
                .text_xs()
                .text_color(ui::muted())
                .whitespace_normal()
                .debug_selector(|| "new-project-stays".into())
                .child(language::text(cx, "projects.new.stays").replace("{}", &place))
        });
        let sheet = ui::island(cx)
            .id("new-project-sheet")
            .debug_selector(|| "new-project-sheet".into())
            .occlude()
            .w(rems(SHEET_WIDTH / 16.))
            .max_w(window.viewport_size().width - px(16.))
            .max_h(window.viewport_size().height - px(20.))
            .overflow_y_scroll()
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
            .when(shows, |sheet| sheet.child(self.runs_on(cx)))
            .child(caption(folder_caption))
            .child(
                h_flex()
                    .flex_wrap()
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
                            .min_w(rems(120. / 16.))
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
                            .on_click(cx.listener(|this, _, _, cx| this.browse(cx)))
                            .child(
                                div()
                                    .min_w_0()
                                    .overflow_hidden()
                                    .whitespace_nowrap()
                                    .text_ellipsis_start()
                                    .font_family(ui::mono())
                                    .text_size(ui::code_rems(12.))
                                    .text_color(if picked { ui::fg() } else { ui::faint() })
                                    .child(folder),
                            )
                            .test_support(),
                    )
                    .child(
                        ActionButton::new("new-project-browse")
                            .secondary()
                            .small()
                            .flex_none()
                            .label(browse)
                            .debug_selector(|| "new-project-browse".into())
                            .on_click(cx.listener(|this, _, _, cx| this.browse(cx))),
                    ),
            )
            .child(recent)
            .children(stays)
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
            ui::popover_in("new-project-in", div().child(sheet)).into_any_element()
        }
    }
}
