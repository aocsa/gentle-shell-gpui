//! The sidebar's Projects, above the workspaces: the projects of every
//! machine in one list, the newest activity first, with an amber dot while a
//! thread waits for the person; + makes one (a name and a folder). When any
//! is another machine's, each row names its machine beside its age; one of a
//! machine offline is dimmed, as last seen. A row opens its orchestrator's
//! chat; its menu renames it, takes it off the list (Remove from Projects:
//! the session is then an ordinary one, and its tab's menu puts it back), or
//! deletes it after saying what stays. The compact rail has a tile each.
//! Nothing shows while no machine's server runs projects.

use super::parts::ROW;
use super::*;
use crate::features::explorer::{ExplorerEvent, ExplorerView};
use crate::features::projects::{self, NewProjectEvent, NewProjectSheet, Support};
use crate::shared::language;
use gentle_core::remote_machines::THIS_MACHINE;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use pi_rpc::remote::relay::projects::ProjectSummary;
use std::cell::Cell;
use std::rc::Rc;

/// What a tab's menu offers for projects.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(in super::super) enum ProjectChoice {
    None,
    /// Turn its ordinary session into a project.
    Make(String),
    /// Put the project taken off the list back.
    AddBack(String),
}

impl Workspace {
    /// What the menu of `tab` offers for projects.
    pub(in super::super) fn tab_project_choice(&self, tab: &Tab, cx: &App) -> ProjectChoice {
        let supported = projects::get(cx).is_some_and(|p| p.runs_any());
        if !supported || !tab.is_built() {
            return ProjectChoice::None;
        }
        // A session of this computer, or a project's on its own machine.
        let served = tab.leaves().into_iter().find_map(|id| {
            let agent = self.pane_agent(id, cx)?;
            let (machine, session) = agent.read(cx).on_server(cx)?;
            let here = crate::features::remote::is_this_computer(&machine, cx);
            let project = projects::of_session_at(&machine, &session, cx);
            (here || project.is_some()).then_some((session, project))
        });
        let Some((session, project)) = served else {
            return ProjectChoice::None;
        };
        let here = projects::get(cx).is_some_and(|p| p.support() == Support::Yes);
        match project {
            None if here => ProjectChoice::Make(session),
            None => ProjectChoice::None,
            Some((project, projects::Role::Orchestrator))
                if projects::get(cx).is_some_and(|p| p.own().removed(&project)) =>
            {
                ProjectChoice::AddBack(project)
            }
            Some(_) => ProjectChoice::None,
        }
    }

    /// The project whose orchestrator or thread the shown tab is: its row is
    /// the chosen one, as the tab has no row of its own.
    pub(super) fn shown_project(&self, cx: &App) -> Option<String> {
        if self.home.is_some() || self.selected_machine.is_some() {
            return None;
        }
        let tab = self.space()?.tabs.get(self.space()?.active)?;
        let pane = tab.focused()?;
        let session = self.pane_server_session(pane, cx)?;
        if !projects::lists_apart(&session, cx) {
            return None;
        }
        projects::of_session(&session, cx).map(|(project, _)| project)
    }

    /// The section; none while no machine's server runs projects.
    pub(super) fn projects_section(&self, query: &str, cx: &mut Context<Self>) -> Option<Div> {
        let state = projects::get(cx)?;
        if !state.runs_any() {
            return None;
        }
        let searching = !query.is_empty();
        let all = state.listed().unwrap_or_default();
        let named = names_machines(&all, state);
        let listed: Vec<ProjectSummary> = all
            .into_iter()
            .filter(|p| !searching || p.name.to_lowercase().contains(query))
            .cloned()
            .collect();
        if searching && listed.is_empty() {
            return None;
        }
        let unreadable = state.unreadable();
        let waits: Vec<bool> = listed.iter().map(|p| state.waits(&p.id)).collect();
        let shown = self.shown_project(cx);
        let sheet = self
            .projects_dock
            .new
            .as_ref()
            .filter(|_| self.overlay.is_none())
            .map(|(sheet, _)| Self::hang_sheet(sheet.clone().into_any_element()));
        let new_label = language::text(cx, "projects.new");
        let header =
            v_flex()
                .child(
                    h_flex()
                        .px_2()
                        .pt_2()
                        .pb_1()
                        .justify_between()
                        .child(ui::section_label(language::text(cx, "projects.title")))
                        .child(ui::tab_stop(
                            h_flex()
                                .id("projects-new")
                                .debug_selector(|| "projects-new".into())
                                .role(Role::Button)
                                .aria_label(new_label.clone())
                                .flex_none()
                                .size(rems(22. / 16.))
                                .justify_center()
                                .rounded_md()
                                .border_1()
                                .border_color(transparent_black())
                                .cursor_pointer()
                                .hover(|d| d.bg(ui::sidebar_hover()))
                                .tooltip(move |window, cx| {
                                    Tooltip::new(new_label.clone()).build(window, cx)
                                })
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.open_new_project(window, cx)
                                }))
                                .child(Icon::new(IconName::Plus).xsmall().text_color(ui::muted())),
                        )),
                )
                .children(sheet);
        let mut rows = v_flex().flex_none().gap_px();
        for (summary, waits) in listed.iter().zip(waits) {
            let on = shown.as_deref() == Some(summary.id.as_str());
            // Offline says so also where no machine is named.
            let machine = project_machine(&summary.id, cx).map(|m| Machine {
                name: m.name.filter(|_| named),
                ..m
            });
            rows = rows.child(self.project_row(summary, waits, on, machine, cx));
        }
        if unreadable > 0 && !searching {
            rows = rows.child(Self::quiet_row(
                language::text(cx, "projects.unreadable").replace("{}", &unreadable.to_string()),
                0.,
            ));
        }
        Some(
            v_flex()
                .flex_none()
                .gap_px()
                .debug_selector(|| "projects-section".into())
                .child(header)
                .child(rows),
        )
    }

    /// One project: the dot's column (always there, so a question arriving
    /// moves no name), its name, its machine when named, and its age or the
    /// menu. A long name is cut before the machine. One of a machine offline
    /// is dimmed and says so.
    fn project_row(
        &self,
        summary: &ProjectSummary,
        waits: bool,
        on: bool,
        machine: Option<Machine>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let id = summary.id.clone();
        let selector = format!("project-row-{id}");
        let renaming = self
            .projects_dock
            .rename
            .as_ref()
            .filter(|(project, ..)| *project == id)
            .map(|(_, input, _)| input.clone());
        let now = projects::now_ms();
        let age = crate::features::projects::threads::ago(now, summary.last_activity, cx);
        let open = summary.clone();
        let (on_right, on_more, on_keys) = (id.clone(), id.clone(), id.clone());
        // Where the row was last drawn: the keyboard opens its menu there.
        let drawn_at = Rc::new(Cell::new(None::<Bounds<Pixels>>));
        let bounds = drawn_at.clone();
        let dot = div()
            .flex_none()
            .w(rems(8. / 16.))
            .flex()
            .justify_center()
            .when(waits, |d| {
                d.child(
                    div()
                        .size(rems(6. / 16.))
                        .rounded_full()
                        .bg(ui::warning())
                        .id("project-row-dot")
                        .role(Role::Image)
                        .aria_label(language::text(cx, "projects.needs_you")),
                )
            });
        let name: AnyElement = match renaming {
            Some(input) => ui::field()
                .h(rems(22. / 16.))
                .flex_1()
                .debug_selector({
                    let id = format!("project-row-{id}-name");
                    move || id
                })
                // A click in the name being typed stays in it.
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .child(Input::new(&input).appearance(false).small())
                .into_any_element(),
            None => div()
                .flex_1()
                .min_w_0()
                .truncate()
                .text_size(rems(ui::SIDEBAR_TEXT_SIZE / 16.))
                .font_weight(if on {
                    FontWeight::SEMIBOLD
                } else {
                    FontWeight::NORMAL
                })
                .text_color(if on { ui::fg() } else { ui::muted() })
                .child(summary.name.clone())
                .into_any_element(),
        };
        let more_label = language::text(cx, "projects.menu");
        let working = summary.working > 0;
        let offline = machine.as_ref().is_some_and(|m| m.offline);
        let mut label = summary.name.clone();
        if let Some(name) = machine.as_ref().and_then(|m| m.name.clone()) {
            label = format!("{label} · {name}");
        }
        if offline {
            label = format!(
                "{label} · {}",
                language::text(cx, "projects.machine.offline")
            );
        }
        if waits {
            label = format!("{label} · {}", language::text(cx, "projects.needs_you"));
        }
        let tip: SharedString = label.clone().into();
        let machine_id = format!("project-row-{id}-machine");
        let machine_name = machine.and_then(|m| m.name).map(|name| {
            div()
                .flex_none()
                .max_w(rems(96. / 16.))
                .truncate()
                .debug_selector(move || machine_id)
                .child(name)
        });
        let more_id = format!("project-row-{id}-more");
        ui::tab_stop(
            h_flex()
                .id(SharedString::from(selector.clone()))
                .debug_selector(move || selector)
                .role(Role::Button)
                .aria_label(label)
                .aria_selected(on)
                .group("sidebar-project")
                .flex_none()
                .w_full()
                .h(rems(ROW / 16.))
                .pl_1()
                .pr_1()
                .gap_1p5()
                .rounded_md()
                .border_1()
                .border_color(transparent_black())
                .cursor_pointer()
                .when(on, |d| d.bg(ui::sidebar_selected()))
                .when(offline, |d| {
                    d.opacity(0.5)
                        .tooltip(move |window, cx| ui::title_tooltip(tip.clone()).build(window, cx))
                })
                .hover(|d| d.bg(ui::sidebar_hover()))
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.open_project_session(open.session.clone(), open.name.clone(), window, cx)
                }))
                .on_mouse_down(
                    MouseButton::Right,
                    cx.listener(move |this, event: &MouseDownEvent, window, cx| {
                        cx.stop_propagation();
                        this.open_project_row_menu(&on_right, event.position, window, cx)
                    }),
                )
                .on_key_down(cx.listener(move |this, event: &KeyDownEvent, window, cx| {
                    let key = &event.keystroke;
                    if (key.key == "f10" && key.modifiers.shift) || key.key == "menu" {
                        cx.stop_propagation();
                        let at = (bounds.get())
                            .map_or_else(|| window.mouse_position(), |b| b.bottom_left());
                        this.open_project_row_menu(&on_keys, at, window, cx);
                    }
                })),
        )
        .child(dot)
        .child(name)
        .when(working, |d| {
            d.child(ui::spinner(gpui_kit::component::Size::XSmall, ui::accent()))
        })
        .child(
            h_flex()
                .flex_none()
                .gap_1()
                .text_size(rems(ui::SIDEBAR_METADATA_SIZE / 16.))
                .text_color(ui::sidebar_faint(on))
                .group_hover("sidebar-project", |s| s.invisible())
                .children(machine_name)
                .child(match offline {
                    true => language::text(cx, "projects.new.offline"),
                    false => age,
                }),
        )
        .child(
            div()
                .id(SharedString::from(more_id.clone()))
                .debug_selector(move || more_id)
                .role(Role::Button)
                .aria_label(more_label)
                .absolute()
                .right(rems(4. / 16.))
                .size(rems(18. / 16.))
                .flex()
                .items_center()
                .justify_center()
                .rounded_md()
                .text_color(ui::sidebar_faint(on))
                .invisible()
                .group_hover("sidebar-project", |s| s.visible())
                .hover(|s| s.bg(ui::sidebar_hover()).text_color(ui::fg()))
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_click(cx.listener(move |this, event: &ClickEvent, window, cx| {
                    cx.stop_propagation();
                    this.open_project_row_menu(&on_more, event.position(), window, cx)
                }))
                .child(Icon::new(IconName::Ellipsis).xsmall()),
        )
        .child(
            canvas(move |row, _, _| drawn_at.set(Some(row)), |_, _, _, _| {})
                .absolute()
                .inset_0(),
        )
        .relative()
        .into_any_element()
    }

    /// Rename, Remove from Projects, Delete.
    fn open_project_row_menu(
        &mut self,
        project: &str,
        position: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let weak = cx.entity().downgrade();
        let project = project.to_string();
        self.open_owned_menu(
            "project-menu",
            position,
            move |menu, _, cx| {
                let (rename, remove, delete) = (weak.clone(), weak.clone(), weak);
                let (a, b, c) = (project.clone(), project.clone(), project);
                menu.item(
                    PopupMenuItem::new(language::text(cx, "projects.rename"))
                        .icon(Icon::new(IconName::Pencil))
                        .on_click(move |_, window, cx| {
                            let _ = rename
                                .update(cx, |this, cx| this.start_project_rename(&a, window, cx));
                        }),
                )
                .item(
                    PopupMenuItem::new(language::text(cx, "projects.remove"))
                        .icon(Icon::new(IconName::Archive))
                        .on_click(move |_, _, cx| {
                            projects::change_own(cx, |own| own.set_removed(&b, true));
                            let _ = remove.update(cx, |_, cx| cx.notify());
                        }),
                )
                .separator()
                .item(
                    PopupMenuItem::new(language::text(cx, "projects.delete"))
                        .icon(Icon::new(IconName::Trash))
                        .on_click(move |_, window, cx| {
                            let _ = delete
                                .update(cx, |this, cx| this.confirm_delete_project(&c, window, cx));
                        }),
                )
            },
            window,
            cx,
        );
    }

    fn start_project_rename(&mut self, project: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(name) = projects::get(cx)
            .and_then(|p| p.summary(project))
            .map(|p| p.name.clone())
        else {
            return;
        };
        let input = cx.new(|cx| {
            let mut input = InputState::new(window, cx);
            input.set_value(name, window, cx);
            input
        });
        input.update(cx, |input, cx| input.focus(window, cx));
        let of = project.to_string();
        let subscription = cx.subscribe_in(
            &input,
            window,
            move |this, input, event: &InputEvent, window, cx| match event {
                InputEvent::Change => projects::hold_to(input, projects::NAME_LIMIT, window, cx),
                InputEvent::PressEnter { .. } => {
                    let name = input.read(cx).value().trim().to_string();
                    if !name.is_empty() {
                        projects::rename(&of, &name, cx);
                    }
                    this.projects_dock.rename = None;
                    cx.notify();
                }
                InputEvent::Blur => {
                    this.projects_dock.rename = None;
                    cx.notify();
                }
                _ => {}
            },
        );
        self.projects_dock.rename = Some((project.to_string(), input, subscription));
        cx.notify();
    }

    /// Deleting a project ends its sessions: it says what stays first.
    fn confirm_delete_project(
        &mut self,
        project: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(name) = projects::get(cx)
            .and_then(|p| p.summary(project))
            .map(|p| p.name.clone())
        else {
            return;
        };
        let title = language::text(cx, "projects.delete.title").replace("{}", &name);
        let why = language::text(cx, "projects.delete.why");
        let project = project.to_string();
        window.open_alert_dialog(cx, move |alert, _, cx| {
            let project = project.clone();
            alert
                .title(title.clone())
                .description(why.clone())
                .ok_text(language::text(cx, "projects.delete.ok"))
                .ok_variant(ButtonVariant::Danger)
                .show_cancel(true)
                .on_ok(move |_, _, cx| {
                    projects::delete(&project, cx);
                    true
                })
        });
    }

    /// The + sheet, under the section's heading, on the machine of the
    /// shown project or tab when that one can take a project.
    pub(super) fn open_new_project(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.close_popups(window, cx);
        let recent: Vec<String> = workspaces::existing_folders(self.recent_folders.clone())
            .into_iter()
            .map(|folder| folder.to_string_lossy().into_owned())
            .collect();
        let folder = Some(self.root().to_string_lossy().into_owned());
        let shown = (self.shown_project(cx))
            .and_then(|p| Some(projects::get(cx)?.machine_of(&p)?.to_string()));
        let wanted = shown.or_else(|| self.focused_machine(cx));
        let sheet = cx.new(|cx| NewProjectSheet::new(folder, recent, wanted, window, cx));
        let subscription = cx.subscribe_in(
            &sheet,
            window,
            |this, sheet, event: &NewProjectEvent, window, cx| match event {
                NewProjectEvent::Browse { machine, start } => {
                    let (machine, start) = (machine.clone(), start.clone());
                    this.pick_project_folder(sheet.clone(), machine, start, window, cx)
                }
                NewProjectEvent::Created {
                    machine,
                    project,
                    session,
                    name,
                } => {
                    this.projects_dock.new = None;
                    let name = projects::get(cx)
                        .and_then(|p| p.summary(project))
                        .map_or_else(|| name.clone(), |p| p.name.clone());
                    if machine == THIS_MACHINE {
                        this.open_project_session(session.clone(), name, window, cx);
                    } else {
                        // Its list may not have come yet: it opens on its machine.
                        let at = crate::features::remote::SessionRef {
                            machine_name: crate::features::remote::machine_name(machine, cx),
                            machine: machine.clone(),
                            session: session.clone(),
                            title: name,
                        };
                        this.open_relay_session(at, false, window, cx);
                    }
                }
                NewProjectEvent::Close if window.has_active_dialog(cx) => {}
                NewProjectEvent::Close => {
                    this.projects_dock.new = None;
                    cx.notify();
                }
            },
        );
        self.projects_dock.new = Some((sheet, subscription));
        cx.notify();
    }

    /// The folder explorer of `machine`, to pick the new project's folder
    /// there: this computer's, or the one "Add workspace…" uses for another.
    fn pick_project_folder(
        &mut self,
        sheet: Entity<NewProjectSheet>,
        machine: String,
        start: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let here = machine == THIS_MACHINE;
        let view = if here {
            let dir = start.map_or_else(|| self.active_cwd(cx), PathBuf::from);
            let recent = self.recent_folders(cx);
            let backend = crate::features::backend::saved();
            cx.new(|cx| ExplorerView::new(dir, recent, backend, window, cx).picking())
        } else {
            let name = crate::features::remote::machine_name(&machine, cx);
            let id = machine.clone();
            cx.new(|cx| ExplorerView::remote(id, name, start, window, cx).picking())
        };
        let subscription = cx.subscribe_in(
            &view,
            window,
            move |this, _, event: &ExplorerEvent, window, cx| match event {
                ExplorerEvent::Pick(folder) => {
                    this.close_overlay(window, cx);
                    let folder = match here {
                        true => folder.to_string_lossy().into_owned(),
                        false => crate::features::explorer::remote_path(folder),
                    };
                    sheet.update(cx, |sheet, cx| sheet.set_folder(&machine, folder, cx));
                }
                ExplorerEvent::Close => this.close_overlay(window, cx),
                _ => {}
            },
        );
        self.show_overlay(Overlay::Explorer(view), subscription, window, cx);
    }

    /// A sheet hung under the row that opened it, over what follows.
    fn hang_sheet(sheet: AnyElement) -> Div {
        div().relative().w_full().h_0().child(
            deferred(
                anchored()
                    .snap_to_window_with_margin(px(8.))
                    .child(div().pt_1().child(sheet)),
            )
            .with_priority(1),
        )
    }

    /// The compact rail's projects: a tile each, its initial and the dot.
    pub(super) fn compact_projects(&self, cx: &mut Context<Self>) -> Option<Div> {
        let state = projects::get(cx)?;
        if !state.runs_any() {
            return None;
        }
        let all = state.listed().unwrap_or_default();
        let named = names_machines(&all, state);
        let listed: Vec<(ProjectSummary, bool)> = all
            .into_iter()
            .map(|p| (p.clone(), state.waits(&p.id)))
            .collect();
        let shown = self.shown_project(cx);
        let new_label = language::text(cx, "projects.new");
        let sheet = (self.projects_dock.new.as_ref())
            .filter(|_| self.overlay.is_none())
            .map(|(sheet, _)| Self::hang_sheet(sheet.clone().into_any_element()));
        let mut column = v_flex()
            .w_full()
            .items_center()
            .gap_1()
            .pb_1()
            .debug_selector(|| "compact-projects".into());
        for (summary, waits) in listed {
            let on = shown.as_deref() == Some(summary.id.as_str());
            let initial: String = summary
                .name
                .chars()
                .next()
                .map(|c| c.to_uppercase().collect())
                .unwrap_or_default();
            let machine = project_machine(&summary.id, cx);
            let offline = machine.as_ref().is_some_and(|m| m.offline);
            let mut tip = summary.name.clone();
            if let Some(name) = machine.and_then(|m| m.name).filter(|_| named) {
                tip = format!("{tip} · {name}");
            }
            if offline {
                tip = format!("{tip} · {}", language::text(cx, "projects.machine.offline"));
            }
            let tip: SharedString = tip.into();
            let label = tip.clone();
            let selector = format!("project-row-{}", summary.id);
            let open = summary.clone();
            column = column.child(ui::tab_stop(
                div()
                    .id(SharedString::from(selector.clone()))
                    .debug_selector(move || selector)
                    .role(Role::Button)
                    .aria_label(label)
                    .relative()
                    .size(rems(28. / 16.))
                    .when(offline, |d| d.opacity(0.5))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(rems(6. / 16.))
                    .border_1()
                    .border_color(if waits {
                        ui::warning()
                    } else {
                        transparent_black()
                    })
                    .bg(if on {
                        ui::sidebar_selected()
                    } else {
                        ui::surface()
                    })
                    .cursor_pointer()
                    .hover(|d| d.bg(ui::sidebar_hover()))
                    .text_size(rems(12. / 16.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(if on { ui::fg() } else { ui::muted() })
                    .tooltip(move |window, cx| ui::title_tooltip(tip.clone()).build(window, cx))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.open_project_session(
                            open.session.clone(),
                            open.name.clone(),
                            window,
                            cx,
                        )
                    }))
                    .child(initial),
            ));
        }
        column = column.child(ui::tab_stop(
            div()
                .id("projects-new")
                .debug_selector(|| "projects-new".into())
                .role(Role::Button)
                .aria_label(new_label.clone())
                .size(rems(28. / 16.))
                .flex()
                .items_center()
                .justify_center()
                .rounded(rems(6. / 16.))
                .border_1()
                .border_color(transparent_black())
                .cursor_pointer()
                .hover(|d| d.bg(ui::sidebar_hover()))
                .tooltip(move |window, cx| Tooltip::new(new_label.clone()).build(window, cx))
                .on_click(cx.listener(|this, _, window, cx| this.open_new_project(window, cx)))
                .child(
                    Icon::new(IconName::FolderKanban)
                        .small()
                        .text_color(ui::muted()),
                ),
        ));
        Some(column.children(sheet))
    }
}

/// What a row says of a project's machine.
#[derive(Clone)]
struct Machine {
    /// Its short name; none where no machine is named.
    name: Option<String>,
    offline: bool,
}

/// Whether the rows name their machines: a project of another machine than
/// this computer is listed.
fn names_machines(listed: &[&ProjectSummary], state: &projects::Projects) -> bool {
    let other = |p: &&ProjectSummary| state.machine_of(&p.id).is_some_and(|m| m != THIS_MACHINE);
    listed.iter().any(other)
}

/// The machine of `project`, as its row says it: its name up to the first
/// dot, and whether it is offline.
fn project_machine(project: &str, cx: &App) -> Option<Machine> {
    let state = projects::get(cx)?;
    let machine = state.machine_of(project)?;
    let name = if machine == THIS_MACHINE {
        crate::features::remote::this_computer(cx)
            .map(|m| m.saved.name.clone())
            .unwrap_or_else(|| language::text(cx, "settings.remote.this_machine"))
    } else {
        crate::features::remote::machine_name(machine, cx)
    };
    Some(Machine {
        name: Some(projects::short_name(&name)),
        offline: !state.connected(machine),
    })
}

#[cfg(all(test, unix))]
pub(super) mod tests {
    use std::time::Duration;

    use super::super::super::{
        LayoutTool, Space, TabLayout, Workspace, render::tests::drawn_workspace,
    };
    use super::super::machines::launcher_tests::{next_record, redraw_until};
    use super::ProjectChoice;
    use crate::features::projects::{self, Role};
    use crate::features::remote::{self, SavedMachine};
    use gentle_core::projects::model::{Project, ProjectFile};
    use gentle_core::projects::prompt::ProjectContext;
    use gentle_core::remote_machines::THIS_MACHINE;
    use gpui_kit::{Entity, Modifiers, TestAppContext, VisualTestContext};
    use pi_rpc::remote::relay::projects::{
        ProjectSettings, ProjectSummary, ProjectView, QuestionView, RunView, ThreadView,
        project_answer,
    };
    use pi_rpc::remote::relay::{self as wire, SessionInfo};
    use pi_rpc::remote::{Connection, Stream, plain};
    use serde_json::{Value, json};

    pub(in super::super) struct Scratch(pub(in super::super) std::path::PathBuf);

    impl Scratch {
        pub(in super::super) fn new(name: &str) -> Self {
            let path = std::env::temp_dir().join(format!(
                "gentle-projects-{name}-{}-{:?}",
                std::process::id(),
                std::thread::current().id()
            ));
            std::fs::create_dir_all(&path).unwrap();
            Self(path)
        }

        pub(in super::super) fn own(&self) -> std::path::PathBuf {
            self.0.join("projects.json")
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    pub(in super::super) fn ipc() -> (Connection, Connection) {
        let (desktop, relay) = std::os::unix::net::UnixStream::pair().unwrap();
        (
            Connection::plain(Stream::Unix(desktop), "relay".into()).unwrap(),
            Connection::plain(Stream::Unix(relay), "desktop".into()).unwrap(),
        )
    }

    pub(in super::super) fn sel(selector: String) -> &'static str {
        Box::leak(selector.into_boxed_str())
    }

    pub(in super::super) fn drawn(cx: &mut VisualTestContext, selector: &str) -> bool {
        cx.debug_bounds(sel(selector.into())).is_some()
    }

    pub(in super::super) fn click(cx: &mut VisualTestContext, selector: &str) {
        let selector = sel(selector.into());
        redraw_until(cx, |cx| cx.debug_bounds(selector).is_some());
        let at = cx.debug_bounds(selector).unwrap().center();
        cx.simulate_click(at, Modifiers::none());
        cx.run_until_parked();
    }

    /// A window `width` px wide whose projects are kept in `scratch`.
    pub(in super::super) fn window(
        cx: &mut TestAppContext,
        scratch: &Scratch,
        width: f32,
        scale: f32,
    ) -> (Entity<Workspace>, VisualTestContext) {
        cx.executor().allow_parking();
        let space = Space::new("app".into(), scratch.0.clone());
        let (workspace, mut cx) = drawn_workspace(cx, space, width, scale);
        let own = scratch.own();
        cx.update(|_, cx| {
            cx.set_reduce_motion(true);
            remote::load(None, None, false, cx);
            projects::load(Some(own), cx);
            workspace.update(cx, |ws, cx| ws.set_tab_layout(TabLayout::Vertical, cx));
        });
        (workspace, cx)
    }

    /// This computer's server connected, saying `hello`: its end.
    pub(in super::super) fn attach(cx: &mut VisualTestContext, hello: &Value) -> Connection {
        let (placeholder, _peer) = ipc();
        let (desktop, relay) = ipc();
        let saved = SavedMachine::this_machine();
        cx.update(|_, cx| {
            remote::serve_machine(saved, placeholder, hello, Vec::new(), cx);
            remote::reconnect(THIS_MACHINE, Some(desktop), hello, cx);
        });
        relay
    }

    pub(in super::super) fn projects_hello() -> Value {
        let mut hello = plain::hello();
        hello["projects"] = json!(1);
        hello["answerListed"] = json!(true);
        hello
    }

    /// The next request of `kind` the server gets; others are passed over.
    pub(in super::super) fn next_of(
        cx: &mut VisualTestContext,
        relay: &Connection,
        kind: &str,
    ) -> Value {
        loop {
            let record = next_record(cx, relay);
            if record["type"] == kind {
                return record;
            }
        }
    }

    /// Every request the server has, after the app settled.
    pub(in super::super) fn drain(cx: &mut VisualTestContext, relay: &Connection) -> Vec<Value> {
        cx.run_until_parked();
        std::thread::sleep(Duration::from_millis(50));
        cx.run_until_parked();
        let incoming = relay.incoming();
        std::iter::from_fn(|| incoming.try_recv().ok()).collect()
    }

    pub(in super::super) fn id(request: &Value) -> &str {
        request["id"].as_str().unwrap()
    }

    pub(in super::super) fn summary(
        id: &str,
        name: &str,
        session: &str,
        last: i64,
        needs: usize,
    ) -> ProjectSummary {
        ProjectSummary {
            id: id.into(),
            name: name.into(),
            session: session.into(),
            revision: 1,
            threads: 0,
            needs,
            working: 0,
            last_activity: last,
            sessions: vec![],
        }
    }

    pub(in super::super) fn thread(session: &str, run: RunView, last: i64) -> ThreadView {
        ThreadView {
            session: session.into(),
            name: session.into(),
            archived: false,
            run,
            last_activity: last,
            started: 1,
            machine: "local".into(),
            folder: "/w".into(),
            line: None,
            steps: None,
            question: None,
            pulls: vec![],
            files: vec![],
            answer: None,
            ..Default::default()
        }
    }

    pub(in super::super) fn view(id: &str, session: &str, threads: Vec<ThreadView>) -> ProjectView {
        ProjectView {
            id: id.into(),
            name: id.into(),
            revision: 1,
            session: session.into(),
            folder: "/w".into(),
            machine: "local".into(),
            threads,
            record: Project::default(),
            context: ProjectContext::default(),
            places: vec![],
            views: vec![],
            settings: ProjectSettings { reacts: true },
            ..Default::default()
        }
    }

    /// The server answers the list with `list` and each view it is asked for
    /// with the one of `views` it names.
    pub(in super::super) fn serve_list(
        cx: &mut VisualTestContext,
        relay: &Connection,
        list: &[ProjectSummary],
        views: &[ProjectView],
    ) {
        let asked = next_of(cx, relay, "project_list");
        relay
            .send(
                &json!({"type": "projects", "id": id(&asked), "projects": list, "unreadable": []}),
            )
            .unwrap();
        for _ in views {
            let get = next_of(cx, relay, "project_get");
            let wanted = get["project"].as_str().unwrap();
            let view = views.iter().find(|view| view.id == wanted).unwrap();
            relay.send(&project_answer(id(&get), view)).unwrap();
        }
        let count = views.len();
        redraw_until(cx, |cx| {
            cx.update(|_, cx| {
                projects::get(cx).is_some_and(|p| {
                    p.listed().is_some_and(|l| l.len() == list.len())
                        && views.iter().filter(|v| p.view(&v.id).is_some()).count() == count
                })
            })
        });
    }

    pub(in super::super) fn served_tabs(
        workspace: &Entity<Workspace>,
        cx: &mut VisualTestContext,
    ) -> Vec<String> {
        workspace.read_with(cx, |ws, cx| {
            ws.panes
                .values()
                .filter_map(|pane| Some(pane.session.as_ref()?.read(cx).served()?.to_string()))
                .collect()
        })
    }

    /// The list comes once on connecting, and each view; a change
    /// asks again for the list and for the view that is behind, and nothing
    /// else is ever asked: no polling.
    #[gpui_kit::test]
    fn the_list_is_asked_again_only_when_the_server_says_it_changed(cx: &mut TestAppContext) {
        let scratch = Scratch::new("changed");
        let (_workspace, mut cx) = window(cx, &scratch, 1280., 1.);
        let relay = attach(&mut cx, &projects_hello());
        let list = [
            summary("p1", "Shop", "o1", 20, 0),
            summary("p2", "Docs", "o2", 10, 0),
        ];
        let views = [view("p1", "o1", vec![]), view("p2", "o2", vec![])];
        serve_list(&mut cx, &relay, &list, &views);
        let quiet = drain(&mut cx, &relay);
        assert!(
            quiet
                .iter()
                .all(|m| !m["type"].as_str().unwrap_or("").starts_with("project")),
            "{quiet:?}"
        );
        // Time passes: nothing is asked.
        std::thread::sleep(Duration::from_millis(200));
        let quiet = drain(&mut cx, &relay);
        assert!(
            quiet
                .iter()
                .all(|m| !m["type"].as_str().unwrap_or("").starts_with("project"))
        );
        relay
            .send(&json!({"type": "projects_changed", "project": "p2", "revision": 2}))
            .unwrap();
        let asked = next_of(&mut cx, &relay, "project_list");
        let mut changed = list.clone();
        changed[1].revision = 2;
        relay
            .send(&json!({"type": "projects", "id": id(&asked), "projects": changed, "unreadable": []}))
            .unwrap();
        let get = next_of(&mut cx, &relay, "project_get");
        assert_eq!(get["project"], "p2");
        let mut newer = views[1].clone();
        newer.revision = 2;
        newer.name = "Docs 2".into();
        relay.send(&project_answer(id(&get), &newer)).unwrap();
        redraw_until(&mut cx, |cx| {
            cx.update(|_, cx| {
                projects::get(cx)
                    .and_then(|p| p.view("p2"))
                    .is_some_and(|v| v.revision == 2)
            })
        });
        let rest = drain(&mut cx, &relay);
        assert!(
            rest.iter().all(|m| m["type"] != "project_get"),
            "p1 isn't asked again: {rest:?}"
        );
    }

    /// An old server is said once, and the feature stays away.
    #[gpui_kit::test]
    fn an_old_server_is_said_once_and_the_section_stays_away(cx: &mut TestAppContext) {
        let scratch = Scratch::new("old");
        let (_workspace, mut cx) = window(cx, &scratch, 1280., 1.);
        let relay = attach(&mut cx, &plain::hello());
        redraw_until(&mut cx, |cx| drawn(cx, "sidebar-new-workspace"));
        assert!(!drawn(&mut cx, "projects-section"));
        assert!(!drawn(&mut cx, "projects-new"));
        let asked = drain(&mut cx, &relay);
        assert!(
            asked.iter().all(|m| m["type"] != "project_list"),
            "{asked:?}"
        );
        let said = cx.update(|_, cx| projects::get(cx).map(|p| p.support()));
        assert_eq!(said, Some(projects::Support::No));
        // Connecting again says nothing more: it was said.
        cx.update(|_, cx| projects::connected(THIS_MACHINE, &plain::hello(), cx));
        assert!(cx.update(|_, cx| projects::get(cx).is_some_and(|p| p.said_once())));
    }

    /// Above the workspaces, newest activity first, the dot while
    /// a thread waits; a row opens its orchestrator's chat once, attached to
    /// its session, in the compact rail too.
    #[gpui_kit::test]
    fn the_section_lists_projects_and_opens_the_orchestrator_once(cx: &mut TestAppContext) {
        let scratch = Scratch::new("section");
        let (workspace, mut cx) = window(cx, &scratch, 1280., 1.);
        let relay = attach(&mut cx, &projects_hello());
        let mut asks = thread("t1", RunView::Busy, 5);
        asks.question = Some(QuestionView {
            dialog: "d1".into(),
            text: "Ship?".into(),
            ..Default::default()
        });
        let list = [
            summary("p2", "Newer", "o2", 20, 1),
            summary("p1", "Older", "o1", 10, 0),
        ];
        let views = [view("p2", "o2", vec![asks]), view("p1", "o1", vec![])];
        serve_list(&mut cx, &relay, &list, &views);
        redraw_until(&mut cx, |cx| {
            drawn(cx, "project-row-p1") && drawn(cx, "project-row-p2")
        });
        let y = |cx: &mut VisualTestContext, s: &'static str| cx.debug_bounds(s).unwrap().top();
        assert!(y(&mut cx, "project-row-p2") < y(&mut cx, "project-row-p1"));
        assert!(y(&mut cx, "project-row-p1") < y(&mut cx, "sidebar-new-workspace"));
        assert!(drawn(&mut cx, "projects-new"));
        let waits = cx.update(|_, cx| {
            let p = projects::get(cx).unwrap();
            (p.waits("p2"), p.waits("p1"))
        });
        assert_eq!(waits, (true, false));

        click(&mut cx, "project-row-p1");
        redraw_until(&mut cx, |cx| {
            served_tabs(&workspace, cx).contains(&"o1".to_string())
        });
        click(&mut cx, "project-row-p1");
        let tabs = served_tabs(&workspace, &mut cx);
        assert_eq!(tabs.iter().filter(|s| *s == "o1").count(), 1, "{tabs:?}");

        // The compact rail has them too.
        cx.update(|_, cx| workspace.update(cx, |ws, cx| ws.toggle_sidebar_compact(cx)));
        redraw_until(&mut cx, |cx| drawn(cx, "compact-projects"));
        assert!(drawn(&mut cx, "project-row-p2") && drawn(&mut cx, "projects-new"));
    }

    /// Taken off the list it is an ordinary session, whose tab
    /// puts it back; an ordinary chat's tab offers to make it one.
    #[gpui_kit::test]
    fn off_the_list_and_back(cx: &mut TestAppContext) {
        let scratch = Scratch::new("off");
        let (workspace, mut cx) = window(cx, &scratch, 1280., 1.);
        let relay = attach(&mut cx, &projects_hello());
        let list = [summary("p1", "Shop", "o1", 10, 0)];
        serve_list(&mut cx, &relay, &list, &[view("p1", "o1", vec![])]);
        click(&mut cx, "project-row-p1");
        redraw_until(&mut cx, |cx| {
            served_tabs(&workspace, cx).contains(&"o1".to_string())
        });
        let choice = |cx: &mut VisualTestContext| {
            workspace.read_with(cx, |ws, cx| {
                let tab = ws.spaces[ws.current].tabs.last().unwrap();
                ws.tab_project_choice(tab, cx)
            })
        };
        assert_eq!(choice(&mut cx), ProjectChoice::None);
        cx.update(|_, cx| projects::change_own(cx, |own| own.set_removed("p1", true)));
        redraw_until(&mut cx, |cx| !drawn(cx, "project-row-p1"));
        assert_eq!(choice(&mut cx), ProjectChoice::AddBack("p1".into()));
        assert!(cx.update(|_, cx| !projects::lists_apart("o1", cx)));
        cx.update(|_, cx| projects::change_own(cx, |own| own.set_removed("p1", false)));
        redraw_until(&mut cx, |cx| drawn(cx, "project-row-p1"));
        assert!(cx.update(|_, cx| projects::lists_apart("o1", cx)));
        // It stays off after a restart: the file keeps it.
        cx.update(|_, cx| projects::change_own(cx, |own| own.set_removed("p1", true)));
        let kept = std::fs::read_to_string(scratch.own()).unwrap();
        assert!(kept.contains("\"removed\""), "{kept}");

        // An ordinary chat: Make it a project adopts its session.
        let session = cx.update(|window, cx| {
            workspace.update(cx, |ws, cx| {
                ws.open_project_session("plain".into(), "Plain".into(), window, cx);
                let tab = ws.spaces[ws.current].tabs.last().unwrap();
                ws.tab_project_choice(tab, cx)
            })
        });
        assert_eq!(session, ProjectChoice::Make("plain".into()));
        cx.update(|window, cx| {
            workspace.update(cx, |ws, cx| ws.make_project("plain".into(), window, cx))
        });
        let adopt = next_of(&mut cx, &relay, "project_adopt");
        assert_eq!(adopt["session"], "plain");
    }

    /// The panel opens by itself the first time a project shows,
    /// follows the shown tab, and stays closed once closed.
    #[gpui_kit::test]
    fn the_panel_opens_by_itself_once(cx: &mut TestAppContext) {
        let scratch = Scratch::new("panel");
        let (workspace, mut cx) = window(cx, &scratch, 1280., 1.);
        let relay = attach(&mut cx, &projects_hello());
        let list = [summary("p1", "Shop", "o1", 10, 0)];
        serve_list(&mut cx, &relay, &list, &[view("p1", "o1", vec![])]);
        click(&mut cx, "project-row-p1");
        redraw_until(&mut cx, |cx| drawn(cx, "project-panel"));
        let tool = workspace.read_with(&cx, |ws, cx| ws.active_right_tool(cx));
        assert_eq!(tool, LayoutTool::Projects);
        assert!(drawn(&mut cx, "project-tab-threads") && drawn(&mut cx, "project-tab-context"));
        assert!(!drawn(&mut cx, "project-tab-machines") && drawn(&mut cx, "project-tab-settings"));
        assert!(drawn(&mut cx, "project-no-threads"));
        assert!(cx.update(|_, cx| projects::get(cx).unwrap().own().opened("p1")));
        // Closed, it stays closed when the project shows again.
        cx.update(|window, cx| workspace.update(cx, |ws, cx| ws.toggle_sidebar(window, cx)));
        redraw_until(&mut cx, |cx| !drawn(cx, "project-panel"));
        click(&mut cx, "project-row-p1");
        std::thread::sleep(Duration::from_millis(50));
        redraw_until(&mut cx, |_| true);
        assert!(!drawn(&mut cx, "project-panel"));
        // The gear's page and back.
        cx.update(|window, cx| {
            workspace.update(cx, |ws, cx| {
                ws.select_right_tool(LayoutTool::Projects, window, cx)
            })
        });
        click(&mut cx, "project-tab-settings");
        redraw_until(&mut cx, |cx| drawn(cx, "project-settings"));
        click(&mut cx, "project-tab-threads");
        redraw_until(&mut cx, |cx| drawn(cx, "project-search"));
    }

    /// Types `text` in the panel's search.
    pub(in super::super) fn search(
        workspace: &Entity<Workspace>,
        cx: &mut VisualTestContext,
        text: &str,
    ) {
        cx.update(|window, cx| {
            let panel = workspace
                .read(cx)
                .projects_dock
                .panel
                .as_ref()
                .unwrap()
                .0
                .clone();
            panel.update(cx, |panel, cx| panel.search_for(text, window, cx));
        });
    }

    /// Scrolls the panel's threads to their end, and draws them there.
    pub(in super::super) fn scroll_to_end(
        workspace: &Entity<Workspace>,
        cx: &mut VisualTestContext,
    ) {
        cx.update(|window, cx| {
            let panel = workspace
                .read(cx)
                .projects_dock
                .panel
                .as_ref()
                .unwrap()
                .0
                .clone();
            panel.read(cx).scroll_to_end();
            let _ = window.draw(cx);
        });
        redraw_until(cx, |_| true);
    }

    /// Opens project `p1` whose orchestrator is `o1`, with `threads`, and
    /// shows its panel; the server's end, and `sessions` listed.
    pub(in super::super) fn panel_with(
        cx: &mut TestAppContext,
        scratch: &Scratch,
        threads: Vec<ThreadView>,
        sessions: Vec<SessionInfo>,
    ) -> (Entity<Workspace>, VisualTestContext, Connection) {
        panel_at(cx, scratch, threads, sessions, 1.)
    }

    /// [`panel_with`] at interface size `scale`.
    pub(in super::super) fn panel_at(
        cx: &mut TestAppContext,
        scratch: &Scratch,
        threads: Vec<ThreadView>,
        sessions: Vec<SessionInfo>,
        scale: f32,
    ) -> (Entity<Workspace>, VisualTestContext, Connection) {
        let (workspace, mut cx) = window(cx, scratch, 1280., scale);
        let relay = attach(&mut cx, &projects_hello());
        let list = [summary("p1", "Shop", "o1", 10, 0)];
        serve_list(&mut cx, &relay, &list, &[view("p1", "o1", threads)]);
        relay.send(&wire::sessions(&sessions)).unwrap();
        click(&mut cx, "project-row-p1");
        redraw_until(&mut cx, |cx| {
            drawn(cx, "project-panel") && drawn(cx, "project-search")
        });
        (workspace, cx, relay)
    }

    /// Each thread in its group, the groups in the original's order, the
    /// resolved ones folded until asked for; the tab counts who waits.
    #[gpui_kit::test]
    fn every_state_is_in_its_group_in_order(cx: &mut TestAppContext) {
        let scratch = Scratch::new("groups");
        let now = projects::now_ms();
        let mut asks = thread("asks", RunView::Busy, now - 1000);
        asks.question = Some(QuestionView {
            dialog: "d".into(),
            text: "Go?".into(),
            ..Default::default()
        });
        let mut resolved = thread("done", RunView::Idle, now - 5000);
        resolved.archived = true;
        let failed = thread(
            "broke",
            RunView::Failed {
                reason: "The model failed".into(),
            },
            now - 2000,
        );
        let quiet = thread("quiet", RunView::Busy, now - 38 * 60_000);
        let idle = thread("rests", RunView::Idle, now - 3000);
        let (workspace, mut cx, _relay) = panel_with(
            cx,
            &scratch,
            vec![asks, resolved, failed, quiet, idle],
            vec![],
        );
        let order = ["needs", "failed", "working", "idle", "resolved"];
        redraw_until(&mut cx, |cx| {
            order
                .iter()
                .all(|g| drawn(cx, &format!("project-group-{g}")))
        });
        let tops: Vec<_> = order
            .iter()
            .map(|g| {
                cx.debug_bounds(sel(format!("project-group-{g}")))
                    .unwrap()
                    .top()
            })
            .collect();
        assert!(tops.windows(2).all(|w| w[0] < w[1]), "{tops:?}");
        assert!(!drawn(&mut cx, "project-group-ready") && !drawn(&mut cx, "project-group-waiting"));
        assert!(drawn(&mut cx, "project-needs-badge"));
        // Resolved starts folded; its heading unfolds it.
        assert!(!drawn(&mut cx, "project-thread-done-open"));
        // The quiet one says for how long, with Stop.
        assert!(drawn(&mut cx, "project-thread-quiet-quiet"));
        assert!(drawn(&mut cx, "project-thread-quiet-stop"));
        // A resolved thread is found by its name too, and its heading
        // unfolds the group for good.
        search(&workspace, &mut cx, "done");
        redraw_until(&mut cx, |cx| drawn(cx, "project-thread-done-open"));
        click(&mut cx, "project-group-resolved");
        redraw_until(&mut cx, |cx| {
            cx.update(|_, cx| !projects::get(cx).unwrap().own().folded("p1", "resolved"))
        });
        // And it says when nothing matches.
        search(&workspace, &mut cx, "zzz");
        redraw_until(&mut cx, |cx| drawn(cx, "project-no-match"));
    }

    /// A question under its thread is answered there; one cut can't
    /// be answered until shown whole; a decline goes at any time.
    #[gpui_kit::test]
    fn a_question_is_answered_under_its_thread_and_a_cut_one_waits(cx: &mut TestAppContext) {
        let scratch = Scratch::new("asks");
        // A project's own question: choices, and own words always.
        let mut short = thread("t1", RunView::Idle, 5);
        short.questions = vec![QuestionView {
            dialog: "q1".into(),
            text: "Ship it?".into(),
            options: vec!["Ship the index".into(), "Keep searching online".into()],
            ..Default::default()
        }];
        // A dialog of Gentle Shell itself, with five choices: more than show
        // until it is shown whole.
        let mut cut = thread("t2", RunView::Busy, 4);
        cut.questions = vec![QuestionView {
            dialog: "d2".into(),
            text: "Which way?".into(),
            method: Some("select".into()),
            options: [
                "Ship the index",
                "Keep searching online",
                "Cache",
                "Ask later",
                "Both",
            ]
            .map(String::from)
            .to_vec(),
            ..Default::default()
        }];
        // At 80 %, the whole question fits the test window's height.
        let (workspace, mut cx, relay) = panel_at(cx, &scratch, vec![short, cut], vec![], 0.8);
        redraw_until(&mut cx, |cx| drawn(cx, "project-thread-t1-answer-1"));
        click(&mut cx, "project-thread-t1-answer-1");
        click(&mut cx, "project-thread-t1-submit");
        let answer = next_of(&mut cx, &relay, "project_answer");
        assert_eq!(
            (
                answer["thread"].clone(),
                answer["dialog"].clone(),
                answer["value"].clone()
            ),
            (json!("t1"), json!("q1"), json!("Keep searching online"))
        );
        // Answered elsewhere first: the server says so, and so does the row.
        relay
            .send(&json!({"type": "error", "id": answer["id"],
                "message": "That question was answered already."}))
            .unwrap();
        redraw_until(&mut cx, |cx| drawn(cx, "project-thread-t1-said"));
        // The long one, found by its name: nothing goes until it was shown
        // whole.
        search(&workspace, &mut cx, "t2");
        redraw_until(&mut cx, |cx| !drawn(cx, "project-thread-t1-open"));
        click(&mut cx, "project-thread-t2-answer-0");
        scroll_to_end(&workspace, &mut cx);
        click(&mut cx, "project-thread-t2-submit");
        redraw_until(&mut cx, |cx| drawn(cx, "project-thread-t2-read-first"));
        assert!(
            drain(&mut cx, &relay)
                .iter()
                .all(|m| m["type"] != "project_answer")
        );
        scroll_to_end(&workspace, &mut cx);
        click(&mut cx, "project-thread-t2-more");
        scroll_to_end(&workspace, &mut cx);
        click(&mut cx, "project-thread-t2-submit");
        let answer = next_of(&mut cx, &relay, "project_answer");
        assert_eq!(
            (answer["dialog"].clone(), answer["value"].clone()),
            (json!("d2"), json!("Ship the index"))
        );
        // Its server says it went; a decline needs nothing shown.
        relay
            .send(&json!({"type": "project_answered", "id": answer["id"]}))
            .unwrap();
        redraw_until(&mut cx, |_| true);
        scroll_to_end(&workspace, &mut cx);
        click(&mut cx, "project-thread-t2-decline");
        let declined = next_of(&mut cx, &relay, "project_answer");
        assert_eq!(
            (declined["dialog"].clone(), declined["cancelled"].clone()),
            (json!("d2"), json!(true))
        );
    }

    /// A thread on another machine says when that machine is out of reach,
    /// and its question is answered through the project's home.
    #[gpui_kit::test]
    fn a_thread_elsewhere_is_answered_through_the_home(cx: &mut TestAppContext) {
        let scratch = Scratch::new("away");
        let mut away = thread("t9", RunView::Busy, 5);
        away.machine = "ssh://box".into();
        away.offline = Some("box is not reachable".into());
        away.questions = vec![QuestionView {
            dialog: "d9".into(),
            text: "Use the old phone?".into(),
            options: vec!["Yes".into(), "No".into()],
            ..Default::default()
        }];
        let (_workspace, mut cx, relay) = panel_with(cx, &scratch, vec![away], vec![]);
        redraw_until(&mut cx, |cx| drawn(cx, "project-thread-t9-offline"));
        assert!(drawn(&mut cx, "project-thread-t9-machine"));
        click(&mut cx, "project-thread-t9-answer-0");
        click(&mut cx, "project-thread-t9-submit");
        let answer = next_of(&mut cx, &relay, "project_answer");
        assert_eq!(
            (
                answer["project"].clone(),
                answer["thread"].clone(),
                answer["dialog"].clone(),
                answer["value"].clone()
            ),
            (json!("p1"), json!("t9"), json!("d9"), json!("Yes"))
        );
        // Refused, the row says it didn't get there.
        relay
            .send(&json!({"type": "error", "id": answer["id"], "message": "box is not reachable"}))
            .unwrap();
        redraw_until(&mut cx, |cx| drawn(cx, "project-thread-t9-said"));
        let none = drain(&mut cx, &relay);
        assert!(none.iter().all(|m| m["type"] != "answer"), "{none:?}");
    }

    /// Stop, resolve, reopen and rename go to the engine as the person's.
    #[gpui_kit::test]
    fn a_thread_s_acts_go_to_the_engine(cx: &mut TestAppContext) {
        let scratch = Scratch::new("acts");
        let now = projects::now_ms();
        let mut resolved = thread("done", RunView::Idle, now - 10);
        resolved.archived = true;
        let threads = vec![
            thread("busy", RunView::Busy, now - 10),
            thread("rests", RunView::Idle, now - 10),
            resolved,
        ];
        let (_workspace, mut cx, relay) = panel_with(cx, &scratch, threads, vec![]);
        click(&mut cx, "project-thread-busy-stop");
        let stop = next_of(&mut cx, &relay, "project_thread");
        assert_eq!(
            (stop["thread"].clone(), stop["do"].clone()),
            (json!("busy"), json!("stop"))
        );
        click(&mut cx, "project-thread-rests-resolve");
        let resolve = next_of(&mut cx, &relay, "project_thread");
        assert_eq!(resolve["do"], "resolve");
        click(&mut cx, "project-group-resolved");
        click(&mut cx, "project-thread-done-reopen");
        let reopen = next_of(&mut cx, &relay, "project_thread");
        assert_eq!(
            (reopen["thread"].clone(), reopen["do"].clone()),
            (json!("done"), json!("reopen"))
        );
        click(&mut cx, "project-thread-rests-menu");
        click(&mut cx, "project-thread-rests-rename");
        redraw_until(&mut cx, |cx| drawn(cx, "project-thread-rests-name"));
        cx.simulate_keystrokes(if cfg!(target_os = "macos") {
            "cmd-a"
        } else {
            "ctrl-a"
        });
        cx.simulate_input("Docs");
        cx.simulate_keystrokes("enter");
        let rename = next_of(&mut cx, &relay, "project_thread");
        assert_eq!(
            (rename["do"].clone(), rename["name"].clone()),
            (json!("rename"), json!("Docs"))
        );
        // Refused, it says why.
        relay
            .send(&json!({"type": "error", "id": rename["id"], "message": "no such thread"}))
            .unwrap();
        redraw_until(&mut cx, |cx| drawn(cx, "project-refused"));
    }

    /// A thread opens as a tab on its session; closing that tab
    /// never stops it; its new dot goes once seen, and that is kept.
    #[gpui_kit::test]
    fn a_thread_opens_as_a_tab_that_closes_without_stopping_it(cx: &mut TestAppContext) {
        let scratch = Scratch::new("open");
        let now = projects::now_ms();
        let threads = vec![thread("t1", RunView::Idle, now - 1000)];
        let (workspace, mut cx, relay) = panel_with(cx, &scratch, threads, vec![]);
        redraw_until(&mut cx, |cx| drawn(cx, "project-thread-t1-new"));
        click(&mut cx, "project-thread-t1-open");
        redraw_until(&mut cx, |cx| {
            served_tabs(&workspace, cx).contains(&"t1".to_string())
        });
        redraw_until(&mut cx, |cx| !drawn(cx, "project-thread-t1-new"));
        assert!(cx.update(|_, cx| projects::keeps_running("t1", cx)));
        let _ = drain(&mut cx, &relay);
        cx.update(|window, cx| {
            workspace.update(cx, |ws, cx| {
                let id = ws.spaces[ws.current].tabs.last().unwrap().id;
                ws.close_tab_by_id(id, window, cx);
            })
        });
        let after = drain(&mut cx, &relay);
        assert!(
            after
                .iter()
                .all(|m| !(m["type"] == "close" && m["session"] == "t1")),
            "{after:?}"
        );
        // What was seen stays after a restart.
        let kept = crate::features::projects::Own::read(&scratch.own());
        assert!(
            kept.seen("p1")
                .get("t1")
                .is_some_and(|at| *at >= now - 1000)
        );
        // The thread's session stays out of the workspace's own list.
        assert!(cx.update(|_, cx| projects::lists_apart("t1", cx)));
        assert!(matches!(
            cx.update(|_, cx| projects::of_session("t1", cx)),
            Some((_, Role::Thread))
        ));
    }

    /// Forty threads draw, again and again.
    #[gpui_kit::test]
    fn forty_threads_draw(cx: &mut TestAppContext) {
        let scratch = Scratch::new("forty");
        let now = projects::now_ms();
        let threads: Vec<ThreadView> = (0..40)
            .map(|n| {
                let run = match n % 4 {
                    0 => RunView::Busy,
                    1 => RunView::Idle,
                    2 => RunView::Failed {
                        reason: "error".into(),
                    },
                    _ => RunView::Idle,
                };
                let mut t = thread(&format!("t{n}"), run, now - n * 1000);
                t.line = Some(format!("Step {n} of the work"));
                t.files = vec![ProjectFile {
                    machine: "local".into(),
                    path: format!("/w/out-{n}.md"),
                }];
                t
            })
            .collect();
        let (_workspace, mut cx, _relay) = panel_with(cx, &scratch, threads, vec![]);
        redraw_until(&mut cx, |cx| drawn(cx, "project-group-working"));
        for _ in 0..10 {
            cx.update(|window, cx| {
                window.refresh();
                let _ = window.draw(cx);
            });
        }
        assert!(drawn(&mut cx, "project-thread-t0-open"));
    }
}
