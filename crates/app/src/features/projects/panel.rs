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

use gentle_core::projects::steps::{file_name, same_file};
use gentle_core::projects::threads::{GROUPS, Group, is_new};
use gpui_kit::assets::IconName;
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::{Icon, Selectable as _, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use pi_rpc::remote::relay::projects::{ProjectView, ThreadAct};

use super::asks::{self, AskState};
use super::own::Tab;
use super::row::{self, RowOf};
use super::{Projects, Support, now_ms, threads};
use crate::shared::{button::ActionButton, language, ui};

/// How often the panel reads the time while a thread works or was never
/// heard of: quiet times count in minutes.
const TICK: Duration = Duration::from_secs(10);

/// What the panel asks of the window.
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
}

impl EventEmitter<PanelEvent> for ProjectPanel {}

pub(crate) struct ProjectPanel {
    /// The shown tab's session of this computer's server, if it has one.
    session: Option<String>,
    /// The project shown: the shown tab's, else the last one.
    project: Option<String>,
    search: Entity<InputState>,
    pub(super) asks: AskState,
    /// The thread being renamed, with its new name.
    rename: Option<(String, String, Entity<InputState>)>,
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
            asks: AskState::default(),
            rename: None,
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
            move |this, input, event: &InputEvent, _, cx| match event {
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

    fn set_tab(&mut self, tab: Tab, cx: &mut Context<Self>) {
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
                        .aria_label(label.clone())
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
        // Custom views (`+`) come with the next slice, after the tabs.
        let on = shown == Tab::Settings;
        h_flex()
            .w_full()
            .min_w_0()
            .px_2()
            .pt_1p5()
            .gap_1()
            .child(row)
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

    /// What the threads made, as small cards: its files, the newest first.
    // The original shows the session's artifacts (documents, widgets,
    // boards) shrunk to pictures, with "New" since last opened; the view
    // names files only, without their times, so they show by name.
    fn artifacts(&self, view: &ProjectView, folded: bool, cx: &mut Context<Self>) -> Option<Div> {
        let mut made: Vec<&gentle_core::projects::model::ProjectFile> = Vec::new();
        for output in view
            .record
            .outputs
            .values()
            .collect::<Vec<_>>()
            .into_iter()
            .rev()
        {
            for file in output.files.iter().rev() {
                if !made.iter().any(|known| same_file(known, file)) {
                    made.push(file);
                }
            }
        }
        if made.is_empty() {
            return None;
        }
        let heading = ui::tab_stop(
            h_flex()
                .id("project-group-artifacts")
                .debug_selector(|| "project-group-artifacts".into())
                .role(Role::Button)
                .aria_expanded(!folded)
                .gap_1()
                .px_1()
                .pt_2()
                .pb_1()
                .rounded_md()
                .border_1()
                .border_color(transparent_black())
                .cursor_pointer()
                .text_xs()
                .text_color(ui::muted())
                .hover(|s| s.text_color(ui::fg()))
                .on_click(cx.listener({
                    let project = view.id.clone();
                    move |_, _, _, cx| {
                        super::change_own(cx, |own| {
                            own.toggle_fold(&project, "artifacts");
                            true
                        })
                    }
                })),
        )
        .child(language::text(cx, "projects.artifacts"))
        .child(
            Icon::new(if folded {
                IconName::ChevronRight
            } else {
                IconName::ChevronDown
            })
            .xsmall(),
        );
        let mut cards = h_flex().flex_wrap().gap_2().px_1();
        if !folded {
            for (at, file) in made.iter().take(12).enumerate() {
                let name = file_name(&file.path);
                let path = PathBuf::from(&file.path);
                let tip: SharedString = file.path.clone().into();
                let selector = format!("project-artifact-{at}");
                cards = cards.child(ui::tab_stop(
                    v_flex()
                        .id(SharedString::from(selector.clone()))
                        .debug_selector(move || selector)
                        .role(Role::Button)
                        .aria_label(language::text(cx, "projects.open_file").replace("{}", &name))
                        .w(rems(112. / 16.))
                        .rounded_lg()
                        .border_1()
                        .border_color(ui::border())
                        .overflow_hidden()
                        .cursor_pointer()
                        .hover(|s| s.bg(ui::surface_hover()))
                        .tooltip(move |window, cx| ui::tooltip(tip.clone()).build(window, cx))
                        .on_click(cx.listener(move |_, _, _, cx| {
                            cx.emit(PanelEvent::OpenFile(path.clone()))
                        }))
                        .child(
                            div()
                                .h(rems(44. / 16.))
                                .bg(ui::well())
                                .flex()
                                .items_center()
                                .justify_center()
                                .child(
                                    Icon::new(IconName::FileText)
                                        .small()
                                        .text_color(ui::muted()),
                                ),
                        )
                        .child(
                            div()
                                .px_2()
                                .py_1()
                                .min_w_0()
                                .truncate()
                                .text_xs()
                                .text_color(ui::fg())
                                .child(name),
                        ),
                ));
            }
        }
        Some(
            v_flex()
                .w_full()
                .child(heading)
                .when(!folded, |d| d.child(cards)),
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
            list = list.children(self.artifacts(&view, folded["artifacts"], cx));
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
                    let question = of
                        .and_then(|t| t.question.as_ref())
                        .filter(|_| *group == Group::Needs);
                    let away = of.is_some_and(|t| t.machine != view.machine);
                    let home = away.then_some(project.as_str());
                    let ask_list = asks::asks_of(&thread.conversation, question, home, cx);
                    let asking = !ask_list.is_empty();
                    let drawn = asks::render(self, &thread.conversation, &ask_list, window, cx);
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

    /// Context, Machines and the settings show what the view says; editing
    /// them comes with the next slice.
    fn later_tab(&self, tab: Tab, cx: &mut Context<Self>) -> Div {
        let Some(view) = self.view(cx).cloned() else {
            return Self::note(language::text(cx, "projects.loading"), "project-loading");
        };
        let section = |title: String, body: String, empty: String| {
            v_flex().gap_1().child(ui::section_label(title)).child(
                div()
                    .text_sm()
                    .whitespace_normal()
                    .text_color(if body.trim().is_empty() {
                        ui::faint()
                    } else {
                        ui::fg()
                    })
                    .child(if body.trim().is_empty() { empty } else { body }),
            )
        };
        let none = language::text(cx, "projects.none_yet");
        let body = match tab {
            Tab::Context => v_flex()
                .gap_4()
                .child(section(
                    language::text(cx, "projects.instructions"),
                    view.record.instructions.clone(),
                    none.clone(),
                ))
                .child(section(
                    language::text(cx, "projects.memory"),
                    view.record.memory.clone(),
                    none,
                )),
            Tab::Machines => {
                let places = if view.places.is_empty() {
                    crate::features::remote::machine_name(&view.machine, cx)
                } else {
                    (view.places.iter().map(|p| p.name.clone()))
                        .collect::<Vec<_>>()
                        .join("\n")
                };
                v_flex().gap_4().child(section(
                    language::text(cx, "projects.places"),
                    places,
                    String::new(),
                ))
            }
            _ => v_flex().gap_4().child(section(
                language::text(cx, "projects.reacts"),
                language::text(
                    cx,
                    if view.settings.reacts {
                        "settings.toggle.on"
                    } else {
                        "settings.toggle.off"
                    },
                ),
                String::new(),
            )),
        };
        v_flex()
            .debug_selector(move || format!("project-{}", tab.name()))
            .p_3()
            .gap_3()
            .child(body)
    }
}

impl Render for ProjectPanel {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        crate::shared::diagnostics::render("ProjectPanel");
        let frame = v_flex()
            .id("project-panel")
            .debug_selector(|| "project-panel".into())
            .size_full()
            .min_h_0();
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
        let shown = super::get(cx).map_or(Tab::Threads, |p| p.own().tab(&project));
        let needs = super::get(cx)
            .and_then(|p| p.view(&project))
            .map_or(0, |view| {
                view.threads
                    .iter()
                    .filter(|t| !t.archived && t.question.is_some())
                    .count()
            });
        let has_words = super::get(cx).is_some_and(|p| !p.words.is_empty());
        if has_words {
            cx.defer(asks::pass_words);
        }
        let body = match shown {
            Tab::Threads => self.threads_tab(window, cx),
            tab => self.later_tab(tab, cx),
        };
        frame
            .child(self.header(cx))
            .child(self.tabs(shown, needs, cx))
            .child(div().flex_1().min_h_0().flex().flex_col().child(body))
    }
}
