//! The Project panel, a tool of the right rail: the project of the shown
//! tab, when that is a project's orchestrator or one of its threads. Its
//! tabs are Threads, Context and Machines (only where the project uses
//! another machine), with the settings behind the gear; Threads lists what
//! the threads made and the threads by what they need (`row.rs`), with
//! their questions (`asks.rs`).
//!
//! Context, Machines, the settings and custom views are drawn in
//! `context.rs`, `machines.rs` and `views.rs`, from what the view says.

use std::collections::HashMap;
use std::path::PathBuf;
use std::time::Duration;

use gentle_core::projects::threads::{GROUPS, Group, is_new};
use gpui_kit::assets::IconName;
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::{Icon, Selectable as _, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use pi_rpc::remote::relay::projects::{ProjectView, ThreadAct, ThreadView};

use super::asks::{self, AskView, Place};
use super::own::Tab;
use super::row::{self, RowOf};
use super::{Projects, Support, now_ms, threads};
use crate::shared::{button::ActionButton, language, ui};

/// How often the panel reads the time while a thread works or was never
/// heard of: quiet times count in minutes.
const TICK: Duration = Duration::from_secs(10);

/// What the panel asks of the window.
#[derive(Clone)]
pub(crate) enum PanelEvent {
    Close,
    /// Open thread `session` as a tab, called `title`.
    OpenThread {
        session: String,
        title: String,
    },
    OpenFile(PathBuf),
    /// Turn the ordinary session `session` into a project.
    MakeProject(String),
    /// Pick a file of this computer for `project`, from `start`.
    PickFiles {
        project: String,
        start: String,
    },
    /// Pick the folder threads of `project` start in where `place` is.
    PickFolder {
        project: String,
        place: gentle_core::projects::model::Place,
    },
    /// Put `text` in the composer of session `session`'s chat, for the
    /// person to finish and send.
    Ask {
        session: String,
        text: String,
    },
}

impl EventEmitter<PanelEvent> for ProjectPanel {}

pub(crate) struct ProjectPanel {
    /// The shown tab's session of this computer's server, if it has one.
    session: Option<String>,
    /// The project shown: the shown tab's, else the last one.
    project: Option<String>,
    search: Entity<InputState>,
    /// Each thread's questions, by its session.
    asks: HashMap<String, Entity<AskView>>,
    /// Each project's Context tab.
    context: HashMap<String, Entity<super::context::ContextTab>>,
    /// What is kept of each custom view, by its id.
    pub(super) views: HashMap<String, super::views::ViewState>,
    /// The custom views a project had when + was pressed: the one that
    /// comes next is shown.
    pub(super) adding: Option<(String, Vec<String>)>,
    /// The tabs' room last frame, the first tab in sight, and the chosen
    /// tab it was kept in sight for.
    tab_room: std::rc::Rc<std::cell::Cell<f32>>,
    tab_first: std::cell::Cell<usize>,
    /// The tabs' strip, which keeps the keyboard while the arrows choose.
    tabs_focus: FocusHandle,
    /// How many arrows the tabs had last frame.
    tab_arrows: std::cell::Cell<usize>,
    /// Each tab's width as last drawn, by its key.
    tab_widths: std::rc::Rc<std::cell::RefCell<HashMap<String, f32>>>,
    /// The wheel's distance not yet turned into a tab.
    tab_wheel: std::cell::Cell<f32>,
    tab_chosen: std::cell::RefCell<Option<String>>,
    /// The custom view whose page this frame draws: a page of any other
    /// goes, since a native web view covers whatever is drawn under it.
    pub(super) page_shown: Option<String>,
    /// The thread being renamed, the field of its new name and what hears it.
    rename: Option<(String, Entity<InputState>, Subscription)>,
    /// Each thread row's keyboard handle, and the rows in the order drawn.
    focus: std::cell::RefCell<HashMap<String, FocusHandle>>,
    order: std::cell::RefCell<Vec<String>>,
    /// The thread whose row menu is open, and what gives its first item the
    /// keyboard.
    menu: Option<String>,
    /// Something of the window's covers the panel (a screen, a dialog, a
    /// popover): a running page hides, as the app's other web views do.
    covered: bool,
    /// The custom view whose ⋯ menu is open.
    pub(super) view_menu: Option<String>,
    pub(super) menu_focus: FocusHandle,
    /// The list of skipped reviews is open in the Threads tab.
    pub(super) reviews_open: bool,
    scroll: ScrollHandle,
    _subscriptions: Vec<Subscription>,
}

impl ProjectPanel {
    pub(crate) fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let search = cx.new(|cx| {
            InputState::new(window, cx).placeholder(language::text(cx, "projects.search"))
        });
        let subscriptions = vec![cx.subscribe(&search, |_, _, event: &InputEvent, cx| {
            if let InputEvent::Change = event {
                cx.notify();
            }
        })];
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(TICK).await;
                let ticks = this.update(cx, |this, cx| {
                    if this.ticks(cx) {
                        cx.notify();
                    }
                });
                if ticks.is_err() {
                    break;
                }
            }
        })
        .detach();
        Self {
            session: None,
            project: None,
            search,
            asks: HashMap::new(),
            context: HashMap::new(),
            views: HashMap::new(),
            adding: None,
            tab_room: Default::default(),
            tab_first: Default::default(),
            tab_wheel: Default::default(),
            tab_widths: Default::default(),
            tab_arrows: Default::default(),
            tabs_focus: cx.focus_handle(),
            tab_chosen: Default::default(),
            page_shown: None,
            rename: None,
            focus: Default::default(),
            order: Default::default(),
            menu: None,
            covered: false,
            view_menu: None,
            menu_focus: cx.focus_handle(),
            reviews_open: false,
            scroll: ScrollHandle::new(),
            _subscriptions: subscriptions,
        }
    }

    /// Follow the shown tab's session of this computer's server; `None`
    /// while the tab has none (the last project stays).
    pub(crate) fn follow(&mut self, session: Option<String>, cx: &mut Context<Self>) {
        let project = session
            .as_deref()
            .and_then(|session| super::of_session(session, cx))
            .map(|(project, _)| project);
        let changed = self.session != session || (project.is_some() && self.project != project);
        self.session = session;
        if project.is_some() {
            self.project = project;
        }
        if changed {
            cx.notify();
        }
    }

    /// Searches the threads for `text`, as typing in its field does.
    #[cfg(all(test, unix))]
    pub(crate) fn search_for(&mut self, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.search.update(cx, |input, cx| {
            input.set_value(text.to_string(), window, cx)
        });
        cx.notify();
    }

    /// The thread whose row has the keyboard.
    #[cfg(all(test, unix))]
    pub(crate) fn focused_thread(&self, window: &Window, cx: &App) -> Option<String> {
        let _ = cx;
        (self.focus.borrow().iter())
            .find(|(_, focus)| focus.is_focused(window))
            .map(|(session, _)| session.clone())
    }

    /// The keyboard handle of thread `session`'s row, made on first use.
    fn focus_of(&self, session: &str, cx: &App) -> FocusHandle {
        self.focus
            .borrow_mut()
            .entry(session.to_string())
            .or_insert_with(|| cx.focus_handle())
            .clone()
    }

    /// Gives the keyboard to thread `session`'s row.
    pub(crate) fn focus_thread(
        &mut self,
        session: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.focus_of(session, cx).focus(window, cx);
    }

    /// The arrows: the row `step` rows from `session`'s, as drawn, stopping
    /// at either end.
    pub(super) fn step_thread(
        &mut self,
        session: &str,
        step: isize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let next = {
            let order = self.order.borrow();
            let Some(at) = order.iter().position(|one| one == session) else {
                return;
            };
            let to = (at as isize + step).clamp(0, order.len() as isize - 1) as usize;
            order[to].clone()
        };
        self.focus_thread(&next, window, cx);
    }

    /// Whether the window said something covers the panel.
    pub(crate) fn is_covered(&self) -> bool {
        self.covered
    }

    /// Shows the tab `key` names: Threads, Context, Machines or a view.
    fn choose_tab(&mut self, key: &str, cx: &mut Context<Self>) {
        let tab = match key {
            "threads" => Tab::Threads,
            "context" => Tab::Context,
            "machines" => Tab::Machines,
            view => {
                if let Some(project) = self.project.clone() {
                    let view = view.to_string();
                    super::change_own(cx, |own| own.show_view(&project, &view));
                }
                cx.notify();
                return;
            }
        };
        self.set_tab(tab, cx);
    }

    /// The window says whether something covers the panel.
    pub(crate) fn set_covered(&mut self, covered: bool, cx: &mut Context<Self>) {
        if self.covered != covered {
            self.covered = covered;
            self.cover_pages(cx);
        }
    }

    /// A running page hides under what the window puts over it and under
    /// the panel's own menus, which a native view would cover.
    fn cover_pages(&mut self, cx: &mut Context<Self>) {
        let covered = self.covered || self.menu.is_some() || self.view_menu.is_some();
        for state in self.views.values() {
            if let Some(page) = state.running() {
                page.update(cx, |page, cx| page.set_covered(covered, cx));
            }
        }
    }

    /// The thread whose menu is open.
    pub(super) fn thread_menu(&self) -> Option<&str> {
        self.menu.as_deref()
    }

    pub(super) fn open_thread_menu(
        &mut self,
        session: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.menu = Some(session.to_string());
        // Once drawn, its first item takes the keyboard (a click gives it to
        // what was pressed first).
        let focus = self.menu_focus.clone();
        focus.focus(window, cx);
        window.defer(cx, move |window, cx| focus.focus(window, cx));
        cx.notify();
    }

    pub(super) fn close_thread_menu(&mut self, cx: &mut Context<Self>) {
        self.menu = None;
        cx.notify();
    }

    #[cfg(all(test, unix))]
    pub(crate) fn menu_has_keyboard(&self, window: &Window) -> bool {
        self.menu_focus.is_focused(window)
    }

    /// Whether Submit of thread `session`'s first question can be pressed.
    #[cfg(all(test, unix))]
    pub(crate) fn can_submit(&self, session: &str, cx: &App) -> bool {
        let Some(view) = self.asks.get(session) else {
            return false;
        };
        let view = view.read(cx);
        view.asks(cx).first().is_some_and(|ask| view.ready(ask, cx))
    }

    /// Scrolls the threads to their end.
    #[cfg(all(test, unix))]
    pub(crate) fn scroll_to_end(&self) {
        let end = self.scroll.max_offset();
        self.scroll.set_offset(point(px(0.), -end.y));
    }

    /// Whether a thread of the shown project works or was never heard of.
    fn ticks(&self, cx: &App) -> bool {
        let Some(view) = self.view(cx) else {
            return false;
        };
        (view.threads.iter()).any(|t| {
            !t.archived
                && (t.last_activity == 0 || t.run == pi_rpc::remote::relay::projects::RunView::Busy)
        })
    }

    fn view<'a>(&self, cx: &'a App) -> Option<&'a ProjectView> {
        super::get(cx)?.view(self.project.as_deref()?)
    }

    /// Whether the shown tab is an ordinary session, which could be one.
    fn not_project(&self, cx: &App) -> Option<String> {
        let session = self.session.clone()?;
        super::of_session(&session, cx).is_none().then_some(session)
    }

    pub(super) fn start_rename(
        &mut self,
        session: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some((project, name)) = super::get(cx).and_then(|p| {
            let (view, thread) = p.thread(session)?;
            Some((view.id.clone(), thread.name.clone()))
        }) else {
            return;
        };
        let input = cx.new(|cx| {
            let mut input = InputState::new(window, cx);
            input.set_value(name, window, cx);
            input
        });
        input.update(cx, |input, cx| input.focus(window, cx));
        let session_owned = session.to_string();
        let subscription = cx.subscribe_in(
            &input,
            window,
            move |this, input, event: &InputEvent, window, cx| match event {
                InputEvent::Change => super::hold_to(input, super::NAME_LIMIT, window, cx),
                InputEvent::PressEnter { .. } => {
                    let name = input.read(cx).value().trim().to_string();
                    if !name.is_empty() {
                        super::client::thread_act(
                            &project,
                            &session_owned,
                            ThreadAct::Rename { name },
                            cx,
                        );
                    }
                    this.rename = None;
                    cx.notify();
                }
                InputEvent::Blur => {
                    this.rename = None;
                    cx.notify();
                }
                _ => {}
            },
        );
        self.rename = Some((session.to_string(), input, subscription));
        cx.notify();
    }

    pub(super) fn set_tab(&mut self, tab: Tab, cx: &mut Context<Self>) {
        if let Some(project) = self.project.clone() {
            super::change_own(cx, |own| own.set_tab(&project, tab));
        }
        cx.notify();
    }

    fn header(&self, cx: &mut Context<Self>) -> Div {
        let name = self
            .project
            .as_deref()
            .and_then(|project| Some(super::get(cx)?.view(project)?.name.clone()))
            .unwrap_or_else(|| language::text(cx, "projects.panel"));
        // Its machine, when it isn't this computer: a long name is cut
        // before it.
        let machine = (self.project.as_deref())
            .and_then(|project| super::elsewhere(project, cx))
            .map(|(machine, offline)| {
                let said = match offline {
                    true => format!("{machine} · {}", language::text(cx, "projects.new.offline")),
                    false => machine,
                };
                h_flex()
                    .debug_selector(|| "project-panel-machine".into())
                    .flex_none()
                    .max_w(relative(0.6))
                    .gap_1()
                    .text_xs()
                    .text_color(ui::muted())
                    .child(Icon::new(IconName::Server).xsmall())
                    .child(div().min_w_0().truncate().child(said))
            });
        ui::screen_header()
            .px_3()
            .py_2()
            .gap_2()
            .child(
                Icon::new(IconName::FolderKanban)
                    .small()
                    .text_color(ui::muted()),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_base()
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(ui::fg())
                    .child(name),
            )
            .children(machine)
            .child(
                ActionButton::new("project-panel-close")
                    .ghost()
                    .xsmall()
                    .icon(Icon::new(IconName::X))
                    .tooltip(language::text(cx, "projects.panel.hide"))
                    .on_click(cx.listener(|_, _, _, cx| cx.emit(PanelEvent::Close))),
            )
    }

    /// Threads (with how many wait on the person), Context, Machines where
    /// the project has it; the gear's settings at the end. In a narrow panel the names yield first.
    fn tabs(&self, shown: Tab, needs: usize, window: &mut Window, cx: &mut Context<Self>) -> Div {
        // Each tab with its key and its width, measured from its name.
        let mut tabs: Vec<(String, f32, AnyElement)> = Vec::new();
        let rem = f32::from(window.rem_size()) / 16.;
        let measure = |text: &str, window: &mut Window| -> f32 {
            let style = window.text_style();
            let run = TextRun {
                len: text.len(),
                font: style.font(),
                color: black(),
                background_color: None,
                underline: None,
                strikethrough: None,
            };
            let width = window
                .text_system()
                .layout_line(text, px(12.5 * rem), &[run], None)
                .width;
            // Its padding and border.
            f32::from(width) + 14. * rem + 2.
        };
        // Machines only for a project that uses another machine too.
        let others = self.view(cx).is_some_and(super::machines::others);
        for tab in [Tab::Threads, Tab::Context, Tab::Machines] {
            if tab == Tab::Machines && !others {
                continue;
            }
            let label = language::text(
                cx,
                match tab {
                    Tab::Threads => "projects.tab.threads",
                    Tab::Context => "projects.tab.context",
                    _ => "projects.tab.machines",
                },
            );
            let on = shown == tab;
            let selector = format!("project-tab-{}", tab.name());
            let badge = (tab == Tab::Threads && needs > 0).then(|| {
                div()
                    .flex_none()
                    .min_w(rems(1.))
                    .h(rems(1.))
                    .px_1()
                    .rounded_full()
                    .bg(ui::warning())
                    .text_color(ui::panel())
                    .text_size(rems(10. / 16.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .flex()
                    .items_center()
                    .justify_center()
                    .id("project-needs-badge")
                    .debug_selector(|| "project-needs-badge".into())
                    .role(Role::Image)
                    .aria_label(threads::needs_words(needs, cx))
                    .child(needs.to_string())
            });
            let mut width = measure(&label, window);
            if badge.is_some() {
                width += (16. + 4. + 8.) * rem;
            }
            let element = ui::tab_stop(
                h_flex()
                    .id(SharedString::from(selector.clone()))
                    .debug_selector(move || selector)
                    .role(Role::Tab)
                    .aria_label(if tab == Tab::Threads && needs > 0 {
                        format!("{label}, {}", threads::needs_words(needs, cx))
                    } else {
                        label.clone()
                    })
                    .aria_selected(on)
                    .flex_none()
                    .gap_1()
                    .px_1p5()
                    .h(rems(26. / 16.))
                    .rounded_md()
                    .border_1()
                    .border_color(transparent_black())
                    .cursor_pointer()
                    .text_size(rems(12.5 / 16.))
                    .when(on, |d| d.bg(ui::raised()).text_color(ui::fg()))
                    .when(!on, |d| {
                        d.text_color(ui::muted())
                            .hover(|d| d.bg(ui::surface_hover()))
                    })
                    .on_click(cx.listener(move |this, _, _, cx| this.set_tab(tab, cx))),
            )
            .child(label)
            .children(badge)
            .into_any_element();
            tabs.push((tab.name().to_string(), width, element));
        }
        // The custom views, then + for another, which stays in sight as the
        // gear does.
        let mut add = None;
        let mut chosen = match shown {
            Tab::Threads | Tab::Settings => 0,
            Tab::Context => 1,
            Tab::Machines => 2,
            Tab::View => 0,
        };
        if let Some(view) = self.view(cx).cloned() {
            let custom = (shown == Tab::View)
                .then(|| super::get(cx).and_then(|p| p.own().view(&view.id).map(str::to_string)))
                .flatten();
            // A view's tab is at most 140 px wide, and never wider than the
            // room: a long name is cut there, read whole in its label.
            let room = self.tab_room.get();
            let widest = if room > 0. {
                (140. * rem).min(room - 2. * (22. * rem + 4. * rem))
            } else {
                140. * rem
            }
            .max(48. * rem);
            for (id, name, element) in super::views::tabs(&view, custom.as_deref(), px(widest), cx)
            {
                if custom.as_deref() == Some(id.as_str()) {
                    chosen = tabs.len();
                }
                let width = measure(&name, window).min(widest);
                tabs.push((id, width, element));
            }
            add = Some(super::views::add_button(&view, cx));
        }
        // Whole names only: the tabs that fit from the first in sight, which
        // moves to keep the chosen one in sight, and arrows to the others.
        // A tab drawn before is as wide as it was drawn; the measured width
        // is for one not drawn yet.
        let widths: Vec<f32> = {
            let drawn = self.tab_widths.borrow();
            tabs.iter()
                .map(|(key, width, _)| drawn.get(key).copied().unwrap_or(*width))
                .collect()
        };
        let gap = 2. * rem;
        let arrows = 2. * (22. * rem + 4. * rem);
        // The room measured last frame, with the arrows drawn then given
        // back: whether they are needed is decided again.
        let room = self.tab_room.get() + self.tab_arrows.get() as f32 * (26. * rem);
        let chosen_key = tabs.get(chosen).map(|(key, _, _)| key.clone());
        let moved = self.tab_chosen.borrow().as_ref() != chosen_key.as_ref();
        let (first, count) = if room <= 0. {
            (0, tabs.len())
        } else {
            tabs_in_sight(
                &widths,
                gap,
                room,
                arrows,
                self.tab_first.get(),
                moved.then_some(chosen),
            )
        };
        self.tab_first.set(first);
        // Kept in sight once there is a room to keep it in: before the first
        // measure every tab is drawn, and the chosen one still has to come
        // into sight.
        if room > 0. {
            *self.tab_chosen.borrow_mut() = chosen_key;
        }
        let total = tabs.len();
        // Where the arrows and the wheel take the strip: each step brings a
        // whole tab in.
        let (next_to, back_to) = if room > 0. {
            (
                step_tabs(&widths, gap, room, arrows, first, true),
                step_tabs(&widths, gap, room, arrows, first, false),
            )
        } else {
            (first, first)
        };
        let keys: Vec<String> = tabs.iter().map(|(key, _, _)| key.clone()).collect();
        let mut row = h_flex().gap_0p5().min_w_0();
        for (key, _, element) in tabs.into_iter().skip(first).take(count) {
            let widths = self.tab_widths.clone();
            let panel = cx.entity().downgrade();
            let measured = canvas(
                move |bounds, _, cx| {
                    let width = f32::from(bounds.size.width);
                    let old = widths.borrow_mut().insert(key.clone(), width);
                    if old.is_none_or(|old| (old - width).abs() > 0.5) {
                        let panel = panel.clone();
                        cx.defer(move |cx| {
                            let _ = panel.update(cx, |_, cx| cx.notify());
                        });
                    }
                },
                |_, _, _, _| {},
            )
            .absolute()
            .size_full();
            row = row.child(div().flex_none().relative().child(element).child(measured));
        }
        let room_cell = self.tab_room.clone();
        let panel = cx.entity().downgrade();
        let measured = canvas(
            move |bounds, _, cx| {
                let width = f32::from(bounds.size.width);
                if (room_cell.get() - width).abs() > 0.5 {
                    room_cell.set(width);
                    let panel = panel.clone();
                    cx.defer(move |cx| {
                        let _ = panel.update(cx, |_, cx| cx.notify());
                    });
                }
            },
            |_, _, _, _| {},
        )
        .absolute()
        .size_full();
        let step = |id: &'static str, icon: IconName, to: usize, cx: &mut Context<Self>| {
            ui::tab_stop(
                ActionButton::new(id)
                    .ghost()
                    .xsmall()
                    .icon(Icon::new(icon))
                    .tooltip(language::text(
                        cx,
                        if to < first {
                            "projects.tabs_back"
                        } else {
                            "projects.tabs_next"
                        },
                    ))
                    .debug_selector(move || id.into())
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.tab_first.set(to);
                        cx.notify();
                    })),
            )
        };
        self.tab_arrows
            .set(usize::from(first > 0) + usize::from(first + count < total));
        let back =
            (first > 0).then(|| step("project-tabs-back", IconName::ChevronLeft, back_to, cx));
        let next = (first + count < total)
            .then(|| step("project-tabs-next", IconName::ChevronRight, next_to, cx));
        let on = shown == Tab::Settings;
        h_flex()
            .w_full()
            .min_w_0()
            .px_2()
            .pt_1p5()
            .gap_1()
            .children(back)
            .child(
                h_flex()
                    .id("project-tabs")
                    .debug_selector(|| "project-tabs".into())
                    .role(Role::TabList)
                    .relative()
                    .flex_1()
                    .min_w_0()
                    .overflow_hidden()
                    // The wheel goes by whole tabs too.
                    .on_scroll(cx.listener(move |this, event: &ScrollEvent, window, cx| {
                        let delta = event.delta.pixel_delta(window.line_height());
                        let along = if delta.x.abs() > delta.y.abs() {
                            delta.x
                        } else {
                            delta.y
                        };
                        let wheel = this.tab_wheel.get() + f32::from(along);
                        let step = 40.;
                        if wheel.abs() < step {
                            this.tab_wheel.set(wheel);
                            return;
                        }
                        this.tab_wheel.set(0.);
                        let to = if wheel < 0. { next_to } else { back_to };
                        if to != this.tab_first.get() {
                            this.tab_first.set(to);
                            cx.notify();
                        }
                    }))
                    // On a tab, the arrows choose the one beside it, which
                    // comes into sight.
                    .track_focus(&self.tabs_focus)
                    .on_key_down(cx.listener(move |this, event: &KeyDownEvent, window, cx| {
                        let pressed = &event.keystroke;
                        let step: isize = match pressed.key.as_str() {
                            "right" => 1,
                            "left" => -1,
                            _ => return,
                        };
                        let chosen = this.tab_chosen.borrow().clone();
                        let Some(at) = keys.iter().position(|key| Some(key) == chosen.as_ref())
                        else {
                            return;
                        };
                        let Some(key) = usize::try_from(at as isize + step)
                            .ok()
                            .and_then(|to| keys.get(to))
                        else {
                            return;
                        };
                        this.choose_tab(key, cx);
                        // The strip keeps the keyboard: the tab that had it
                        // may go out of sight.
                        this.tabs_focus.focus(window, cx);
                        cx.stop_propagation();
                    }))
                    .child(measured)
                    .child(row),
            )
            .children(next)
            .children(add)
            .child(ui::tab_stop(
                ActionButton::new("project-tab-settings")
                    .ghost()
                    .xsmall()
                    .icon(Icon::new(IconName::Settings))
                    .tooltip(language::text(cx, "projects.settings"))
                    .selected(on)
                    .debug_selector(|| "project-tab-settings".into())
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.set_tab(if on { Tab::Threads } else { Tab::Settings }, cx)
                    })),
            ))
    }

    /// A quiet sentence in the middle of the panel.
    fn note(text: String, id: &'static str) -> Div {
        v_flex()
            .debug_selector(move || id.into())
            .pt_10()
            .px_4()
            .items_center()
            .gap_2()
            .child(
                div()
                    .text_sm()
                    .text_center()
                    .text_color(ui::muted())
                    .whitespace_normal()
                    .child(text),
            )
    }

    /// Before the first thread: what will show here, and one sentence.
    fn no_threads(cx: &App) -> Div {
        let tile = |icon: IconName, mark: IconName, color: Hsla| {
            div()
                .relative()
                .size(rems(36. / 16.))
                .rounded_lg()
                .border_1()
                .border_color(ui::border())
                .flex()
                .items_center()
                .justify_center()
                .child(Icon::new(icon).small().text_color(ui::muted()))
                .child(
                    div()
                        .absolute()
                        .right(rems(-4. / 16.))
                        .bottom(rems(-4. / 16.))
                        .child(Icon::new(mark).xsmall().text_color(color)),
                )
        };
        v_flex()
            .debug_selector(|| "project-no-threads".into())
            .pt_12()
            .px_4()
            .items_center()
            .gap_3()
            .child(
                h_flex()
                    .gap_3()
                    .child(tile(
                        IconName::MessageSquare,
                        IconName::Check,
                        ui::success(),
                    ))
                    .child(tile(IconName::User, IconName::Info, ui::warning()))
                    .child(tile(IconName::GitFork, IconName::Image, ui::info())),
            )
            .child(
                div()
                    .max_w(rems(260. / 16.))
                    .text_sm()
                    .text_center()
                    .text_color(ui::fg())
                    .whitespace_normal()
                    .child(language::text(cx, "projects.no_threads")),
            )
    }

    /// A group's heading: its name and count, which folds it.
    fn heading(
        &self,
        project: &str,
        group: Group,
        count: usize,
        folded: bool,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let name = threads::group_name(group);
        let selector = format!("project-group-{name}");
        let project = project.to_string();
        ui::tab_stop(
            h_flex()
                .id(SharedString::from(selector.clone()))
                .debug_selector(move || selector)
                .role(Role::Button)
                .aria_expanded(!folded)
                .aria_label(threads::heading(group, count, cx))
                .gap_1()
                .px_1()
                .pt_3()
                .pb_1()
                .rounded_md()
                .border_1()
                .border_color(transparent_black())
                .cursor_pointer()
                .text_xs()
                .text_color(ui::muted())
                .hover(|s| s.text_color(ui::fg()))
                .on_click(cx.listener(move |_, _, _, cx| {
                    super::change_own(cx, |own| {
                        own.toggle_fold(&project, name);
                        true
                    });
                })),
        )
        .child(threads::heading(group, count, cx))
        .child(
            Icon::new(if folded {
                IconName::ChevronRight
            } else {
                IconName::ChevronDown
            })
            .xsmall(),
        )
    }

    fn threads_tab(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let Some(projects) = super::get(cx) else {
            return div();
        };
        let Some(project) = self.project.clone() else {
            return div();
        };
        let Some(view) = projects.view(&project).cloned() else {
            return Self::note(language::text(cx, "projects.loading"), "project-loading");
        };
        let now = now_ms();
        let query = self.search.read(cx).value().to_string();
        let searching = !query.trim().is_empty();
        let groups = threads::groups(&view, projects, now, &query);
        let seen = projects.own().seen(&project);
        let folded: HashMap<&'static str, bool> = GROUPS
            .iter()
            .map(|group| {
                let name = threads::group_name(*group);
                (name, projects.own().folded(&project, name))
            })
            .chain([("artifacts", projects.own().folded(&project, "artifacts"))])
            .collect();
        let refused = projects.refused(&project).map(str::to_string);
        let places: HashMap<String, String> = view
            .places
            .iter()
            .map(|place| (place.machine.clone(), place.name.clone()))
            .collect();
        self.order.borrow_mut().clear();
        let mut list = v_flex()
            .id("project-threads")
            .debug_selector(|| "project-threads".into())
            .track_scroll(&self.scroll)
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .px_2()
            .pb_3();
        if let Some(why) = refused {
            list = list.child(
                div()
                    .px_1()
                    .py_1()
                    .text_xs()
                    .text_color(ui::danger())
                    .whitespace_normal()
                    .debug_selector(|| "project-refused".into())
                    .child(why),
            );
        }
        if !searching {
            list = list.children(super::views::strip(&view, folded["artifacts"], cx));
            list = list.children(super::reviews::skipped_line(&view, self.reviews_open, cx));
        }
        let mut any = false;
        for (group, members) in groups.iter() {
            if members.is_empty() {
                continue;
            }
            any = true;
            let name = threads::group_name(*group);
            let shut = folded[name] && !searching;
            // Sections stand apart by the design system's gap between them.
            let mut section = v_flex()
                .id(SharedString::from(format!("project-group-{name}-section")))
                .w_full()
                .pb_3()
                .role(Role::Group)
                .aria_label(threads::heading(*group, members.len(), cx))
                .child(self.heading(&project, *group, members.len(), shut, cx));
            if !shut {
                for thread in members {
                    let of = view
                        .threads
                        .iter()
                        .find(|t| t.session == thread.conversation);
                    let _ = of;
                    let asking = *group == Group::Needs
                        && !asks::questions_of(&view, &thread.conversation).is_empty();
                    let drawn = asking.then(|| {
                        let session = thread.conversation.clone();
                        let asks = self
                            .asks
                            .entry(session.clone())
                            .or_insert_with(|| {
                                cx.new(|_| AskView::new(&project, &session, Place::Row))
                            })
                            .clone();
                        asks.into_any_element()
                    });
                    let machine = thread
                        .machine
                        .as_ref()
                        .filter(|machine| **machine != view.machine)
                        .map(|machine| {
                            places
                                .get(machine)
                                .cloned()
                                .unwrap_or_else(|| machine.clone())
                        });
                    self.order.borrow_mut().push(thread.conversation.clone());
                    let focus = self.focus_of(&thread.conversation, cx);
                    let menu = (self.menu.as_deref() == Some(thread.conversation.as_str()))
                        .then(|| self.menu_focus.clone());
                    let renaming = self
                        .rename
                        .as_ref()
                        .filter(|(session, ..)| *session == thread.conversation)
                        .map(|(_, input, _)| input.clone());
                    let offline = of.and_then(|t| t.offline.clone());
                    section = section.child(row::render(
                        RowOf {
                            project: &project,
                            thread,
                            is_new: is_new(&seen, thread, of.map_or(0, ThreadView::news)),
                            machine,
                            offline,
                            now,
                            asks: drawn,
                            asking,
                            renaming,
                            focus,
                            menu,
                            busy: of.is_some_and(|t| {
                                matches!(t.run, pi_rpc::remote::relay::projects::RunView::Busy)
                            }),
                        },
                        window,
                        cx,
                    ));
                }
            }
            list = list.child(section.debug_selector(move || format!("project-group-{name}-list")));
        }
        if !any {
            list = list.child(if searching {
                Self::note(language::text(cx, "projects.no_match"), "project-no-match")
            } else {
                Self::no_threads(cx)
            });
        }
        v_flex()
            .size_full()
            .min_h_0()
            .child(ui::search_well(&self.search).debug_selector(|| "project-search".into()))
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .flex_col()
                    .child(list)
                    .vertical_scrollbar(&self.scroll),
            )
    }

    /// Context, Machines, the settings or a custom view.
    fn other_tab(&mut self, tab: Tab, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let Some(view) = self.view(cx).cloned() else {
            return Self::note(language::text(cx, "projects.loading"), "project-loading")
                .into_any_element();
        };
        match tab {
            Tab::Context => {
                let project = view.id.clone();
                let context = match self.context.get(&project) {
                    Some(context) => context.clone(),
                    None => {
                        let context =
                            cx.new(|cx| super::context::ContextTab::new(&project, window, cx));
                        cx.subscribe(&context, |_, _, event: &PanelEvent, cx| {
                            cx.emit(event.clone());
                        })
                        .detach();
                        self.context.insert(project, context.clone());
                        context
                    }
                };
                context.into_any_element()
            }
            Tab::Machines => super::machines::render(&view, cx).into_any_element(),
            Tab::View => {
                let shown = super::get(cx).and_then(|p| p.own().view(&view.id).map(str::to_string));
                match shown.filter(|id| view.views.iter().any(|v| v.id == *id)) {
                    Some(id) => self.custom_view(&view, &id, window, cx).into_any_element(),
                    // A view that was removed shows the threads.
                    None => self.threads_tab(window, cx).into_any_element(),
                }
            }
            _ => {
                let refused = super::get(cx).and_then(|p| p.refused(&view.id).map(str::to_string));
                super::machines::settings(&view, refused, cx).into_any_element()
            }
        }
    }
}

impl Render for ProjectPanel {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        crate::shared::diagnostics::render("ProjectPanel");
        let frame = v_flex()
            .id("project-panel")
            .debug_selector(|| "project-panel".into())
            .role(Role::Region)
            .aria_label(language::text(cx, "projects.panel"))
            .size_full()
            .min_h_0()
            // Before the window's bindings, which take Escape for themselves.
            .capture_key_down(cx.listener(|this, event: &KeyDownEvent, _, cx| {
                let pressed = &event.keystroke;
                if pressed.key == "escape" && (this.menu.is_some() || this.view_menu.is_some()) {
                    this.view_menu = None;
                    this.close_thread_menu(cx);
                    cx.stop_propagation();
                }
            }));
        let support = super::get(cx).map_or(Support::Unknown, Projects::support);
        // Another machine's project shows also where this computer runs none.
        if support == Support::No && self.view(cx).is_none() {
            return frame.child(self.header(cx)).child(Self::note(
                language::text(cx, "projects.unsupported"),
                "project-unsupported",
            ));
        }
        if let Some(session) = self.not_project(cx) {
            let known = super::get(cx).is_some_and(|p| p.listed().is_some());
            let make = ActionButton::new("project-make")
                .secondary()
                .small()
                .label(language::text(cx, "projects.make"))
                .disabled(!known || support != Support::Yes)
                .debug_selector(|| "project-make".into())
                .on_click(cx.listener(move |_, _, _, cx| {
                    cx.emit(PanelEvent::MakeProject(session.clone()))
                }));
            return frame.child(self.header(cx)).child(
                Self::note(
                    language::text(cx, "projects.not_project"),
                    "project-not-project",
                )
                .child(ui::tab_stop(make)),
            );
        }
        if self.project.is_none() {
            return frame.child(self.header(cx)).child(Self::note(
                language::text(cx, "projects.panel.empty"),
                "project-empty",
            ));
        }
        let project = self.project.clone().unwrap_or_default();
        // A view + just added shows once the project has it.
        let added = self.adding.as_ref().and_then(|(of, had)| {
            let view = super::get(cx)?.view(of)?;
            let new = view.views.iter().find(|v| !had.contains(&v.id))?;
            Some((of.clone(), new.id.clone()))
        });
        if let Some((of, id)) = added {
            self.adding = None;
            super::change_own(cx, |own| own.show_view(&of, &id));
        }
        let shown = super::get(cx).map_or(Tab::Threads, |p| p.own().tab(&project));
        // A Machines tab the project no longer has shows the threads.
        let shown = match shown {
            Tab::Machines if !self.view(cx).is_some_and(super::machines::others) => Tab::Threads,
            shown => shown,
        };
        let needs = super::get(cx)
            .and_then(|p| p.view(&project))
            .map_or(0, |view| {
                view.threads
                    .iter()
                    .filter(|t| !t.archived && !asks::questions_of(view, &t.session).is_empty())
                    .count()
            });
        let has_words = super::get(cx).is_some_and(|p| !p.words.is_empty());
        if has_words {
            cx.defer(asks::pass_words);
        }
        self.page_shown = None;
        let body = match shown {
            Tab::Threads => self.threads_tab(window, cx).into_any_element(),
            tab => self.other_tab(tab, window, cx),
        };
        let page_shown = self.page_shown.clone();
        for (id, state) in &mut self.views {
            if page_shown.as_deref() != Some(id.as_str()) {
                state.drop_page();
            }
        }
        self.cover_pages(cx);
        frame
            .child(self.header(cx))
            .child(self.tabs(shown, needs, window, cx))
            .child(div().flex_1().min_h_0().flex().flex_col().child(body))
    }
}

/// The tabs in sight, by whole names: from `first`, or moved so tab
/// `chosen` is in sight when it was just chosen, and back as far as the
/// room allows. `widths` are the tabs', `gap` between two; when not all fit
/// `arrows` of the room go to the arrows. Returns the first and how many.
pub(super) fn tabs_in_sight(
    widths: &[f32],
    gap: f32,
    room: f32,
    arrows: f32,
    first: usize,
    chosen: Option<usize>,
) -> (usize, usize) {
    let n = widths.len();
    if n == 0 {
        return (0, 0);
    }
    let all: f32 = widths.iter().sum::<f32>() + gap * (n - 1) as f32;
    if all <= room {
        return (0, n);
    }
    let room = (room - arrows).max(0.);
    // How many fit from `from`, at least one.
    let fits = |from: usize| {
        let mut used = 0.;
        let mut count = 0;
        for width in &widths[from..] {
            let next = used + width + if count > 0 { gap } else { 0. };
            if next > room && count > 0 {
                break;
            }
            used = next;
            count += 1;
        }
        count
    };
    let mut first = first.min(n - 1);
    if let Some(chosen) = chosen.filter(|c| *c < n) {
        if chosen < first {
            first = chosen;
        }
        while first < chosen && chosen >= first + fits(first) {
            first += 1;
        }
    }
    // Room left at the end brings earlier tabs back.
    while first > 0 && first - 1 + fits(first - 1) >= first + fits(first) {
        first -= 1;
    }
    (first, fits(first))
}

/// Where the first tab in sight goes for an arrow: forward, as far as brings
/// the next tab in; back, to the one before.
pub(super) fn step_tabs(
    widths: &[f32],
    gap: f32,
    room: f32,
    arrows: f32,
    first: usize,
    forward: bool,
) -> usize {
    let n = widths.len();
    let (first, count) = tabs_in_sight(widths, gap, room, arrows, first, None);
    let target = if forward {
        if first + count >= n {
            return first;
        }
        first + count
    } else {
        if first == 0 {
            return 0;
        }
        first - 1
    };
    tabs_in_sight(widths, gap, room, arrows, first, Some(target)).0
}

#[cfg(test)]
mod sight_tests {
    use super::{step_tabs, tabs_in_sight};

    /// Each press of More tabs brings a tab in, also where the one that
    /// goes is narrower than the one that comes.
    #[test]
    fn more_tabs_always_brings_one_in() {
        let widths = [80., 60., 70., 90., 90., 90., 90., 90., 90.];
        let (gap, room, arrows) = (2., 380., 40.);
        let (mut first, mut count) = tabs_in_sight(&widths, gap, room, arrows, 0, None);
        let mut pressed = 0;
        while first + count < widths.len() {
            let last = first + count;
            first = step_tabs(&widths, gap, room, arrows, first, true);
            (first, count) = tabs_in_sight(&widths, gap, room, arrows, first, None);
            assert!(first + count > last, "a press at {first} brought nothing");
            pressed += 1;
            assert!(pressed < 20);
        }
        while first > 0 {
            let was = first;
            first = step_tabs(&widths, gap, room, arrows, first, false);
            (first, _) = tabs_in_sight(&widths, gap, room, arrows, first, None);
            assert!(first < was, "back brought nothing");
        }
    }

    #[test]
    fn tabs_go_by_whole_names() {
        let widths = [60., 60., 60., 60.];
        assert_eq!(tabs_in_sight(&widths, 0., 300., 0., 0, None), (0, 4));
        assert_eq!(tabs_in_sight(&widths, 0., 150., 20., 0, None), (0, 2));
        // The chosen one comes into sight; earlier ones go.
        assert_eq!(tabs_in_sight(&widths, 0., 150., 20., 0, Some(3)), (2, 2));
        // Back by one, as the arrow asks.
        assert_eq!(tabs_in_sight(&widths, 0., 150., 20., 1, None), (1, 2));
        // A wider room brings earlier ones back.
        assert_eq!(tabs_in_sight(&widths, 0., 220., 20., 2, None), (1, 3));
    }
}
