//! The Project panel, a tool of the right rail: the project of the shown
//! tab, when that is a project's orchestrator or one of its threads. Its
//! tabs are Threads, Context and Machines, with the settings behind the
//! gear; Threads lists what the threads made and the threads by what they
//! need (`row.rs`), with their questions (`asks.rs`).
//!
//! Context, Machines, the settings and custom views are the next slice's:
//! their places are here, and they show what the view already says.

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
use pi_rpc::remote::relay::projects::{ProjectView, ThreadAct};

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
    /// The tabs' row, which scrolls to keep the chosen tab in sight.
    tab_scroll: ScrollHandle,
    /// The custom view whose page this frame draws: a page of any other
    /// goes, since a native web view covers whatever is drawn under it.
    pub(super) page_shown: Option<String>,
    /// The thread being renamed, with its new name.
    rename: Option<(String, String, Entity<InputState>)>,
    /// Each thread row's keyboard handle, and the rows in the order drawn.
    focus: std::cell::RefCell<HashMap<String, FocusHandle>>,
    order: std::cell::RefCell<Vec<String>>,
    /// The thread whose row menu is open, and what gives its first item the
    /// keyboard.
    menu: Option<String>,
    menu_focus: FocusHandle,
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
            tab_scroll: ScrollHandle::new(),
            page_shown: None,
            rename: None,
            focus: Default::default(),
            order: Default::default(),
            menu: None,
            menu_focus: cx.focus_handle(),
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
    #[cfg(test)]
    pub(crate) fn search_for(&mut self, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.search.update(cx, |input, cx| {
            input.set_value(text.to_string(), window, cx)
        });
        cx.notify();
    }

    /// The thread whose row has the keyboard.
    #[cfg(test)]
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

    #[cfg(test)]
    pub(crate) fn menu_has_keyboard(&self, window: &Window) -> bool {
        self.menu_focus.is_focused(window)
    }

    /// Whether Submit of thread `session`'s first question can be pressed.
    #[cfg(test)]
    pub(crate) fn can_submit(&self, session: &str, cx: &App) -> bool {
        let Some(view) = self.asks.get(session) else {
            return false;
        };
        let view = view.read(cx);
        view.asks(cx).first().is_some_and(|ask| view.ready(ask, cx))
    }

    /// Scrolls the threads to their end.
    #[cfg(test)]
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
        self._subscriptions.push(subscription);
        self.rename = Some((session.to_string(), String::new(), input));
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
            .view(cx)
            .map(|view| view.name.clone())
            .unwrap_or_else(|| language::text(cx, "projects.panel"));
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
            .child(
                ActionButton::new("project-panel-close")
                    .ghost()
                    .xsmall()
                    .icon(Icon::new(IconName::X))
                    .tooltip(language::text(cx, "projects.panel.hide"))
                    .on_click(cx.listener(|_, _, _, cx| cx.emit(PanelEvent::Close))),
            )
    }

    /// Threads (with how many wait on the person), Context, Machines; the
    /// gear's settings at the end. In a narrow panel the names yield first.
    fn tabs(&self, shown: Tab, needs: usize, cx: &mut Context<Self>) -> Div {
        // In a narrow panel the tabs scroll sideways, as the original's do;
        // the gear stays.
        let mut row = h_flex()
            .id("project-tabs")
            .track_scroll(&self.tab_scroll)
            .role(Role::TabList)
            .flex_1()
            .min_w_0()
            .overflow_x_scroll()
            .gap_0p5();
        for tab in [Tab::Threads, Tab::Context, Tab::Machines] {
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
                    .aria_label(
                        language::text(cx, "projects.needs_count")
                            .replace("{}", &needs.to_string()),
                    )
                    .child(needs.to_string())
            });
            row = row.child(
                ui::tab_stop(
                    h_flex()
                        .id(SharedString::from(selector.clone()))
                        .debug_selector(move || selector)
                        .role(Role::Tab)
                        .aria_label(if tab == Tab::Threads && needs > 0 {
                            format!(
                                "{label}, {}",
                                language::text(cx, "projects.needs_count")
                                    .replace("{}", &needs.to_string())
                            )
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
                .children(badge),
            );
        }
        // The custom views, then + for another, which stays in sight as the
        // gear does while the tabs scroll.
        let mut add = None;
        if let Some(view) = self.view(cx).cloned() {
            let custom = (shown == Tab::View)
                .then(|| super::get(cx).and_then(|p| p.own().view(&view.id).map(str::to_string)))
                .flatten();
            // The chosen tab stays in sight.
            let at = match shown {
                Tab::Threads | Tab::Settings => 0,
                Tab::Context => 1,
                Tab::Machines => 2,
                Tab::View => {
                    3 + (view.views.iter())
                        .position(|v| Some(v.id.as_str()) == custom.as_deref())
                        .unwrap_or(0)
                }
            };
            self.tab_scroll.scroll_to_item(at);
            row = row.children(super::views::tabs(&view, custom.as_deref(), cx));
            add = Some(super::views::add_button(&view, cx));
        }
        let on = shown == Tab::Settings;
        h_flex()
            .w_full()
            .min_w_0()
            .px_2()
            .pt_1p5()
            .gap_1()
            .child(row)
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
        }
        let mut any = false;
        for (group, members) in groups.iter() {
            if members.is_empty() {
                continue;
            }
            any = true;
            let name = threads::group_name(*group);
            let shut = folded[name] && !searching;
            let mut section = v_flex()
                .id(SharedString::from(format!("project-group-{name}-section")))
                .w_full()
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
                        .map(|(_, _, input)| input.clone());
                    let offline = of.and_then(|t| t.offline.clone());
                    section = section.child(row::render(
                        RowOf {
                            project: &project,
                            thread,
                            is_new: is_new(&seen, thread),
                            machine,
                            offline,
                            now,
                            asks: drawn,
                            asking,
                            renaming,
                            focus,
                            menu,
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
            _ => super::machines::settings(&view, cx).into_any_element(),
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
                if pressed.key == "escape" && this.menu.is_some() {
                    this.close_thread_menu(cx);
                    cx.stop_propagation();
                }
            }));
        let support = super::get(cx).map_or(Support::Unknown, Projects::support);
        if support == Support::No {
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
        frame
            .child(self.header(cx))
            .child(self.tabs(shown, needs, cx))
            .child(div().flex_1().min_h_0().flex().flex_col().child(body))
    }
}
