//! The Project panel as the right rail's Projects tool, following the shown
//! tab's session; opening a project's orchestrator or thread as a tab of its
//! folder's workspace, attached to its session on this computer's server;
//! and the person's decisions it sends (`features/projects`). The sidebar's
//! section is `sidebars/projects.rs`.

use super::*;
use crate::features::projects::{
    self, NewProjectSheet, OpenThread, PanelEvent, ProjectPanel, Role, ShowPanel,
};
use crate::shared::language;
use gentle_core::remote_machines::THIS_MACHINE;
use gpui_kit::component::input::InputState;

/// What the workspace keeps of projects for this window.
#[derive(Default)]
pub(super) struct ProjectsDock {
    /// The right sidebar shows the Project panel.
    pub(super) active: bool,
    pub(super) panel: Option<(Entity<ProjectPanel>, Subscription)>,
    /// The sidebar's new-project sheet.
    pub(super) new: Option<(Entity<NewProjectSheet>, Subscription)>,
    /// The project being renamed in the sidebar, with its new name.
    pub(super) rename: Option<(String, Entity<InputState>, Subscription)>,
}

impl Workspace {
    pub(super) fn ensure_project_panel(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.projects_dock.panel.is_some() {
            return;
        }
        let panel = cx.new(|cx| ProjectPanel::new(window, cx));
        let subscription = cx.subscribe_in(
            &panel,
            window,
            |this, _, event: &PanelEvent, window, cx| match event {
                PanelEvent::Close => {
                    if this.projects_dock.active && this.sidebar_visible {
                        this.toggle_sidebar(window, cx);
                    }
                }
                PanelEvent::OpenThread { session, title } => {
                    this.open_project_session(session.clone(), title.clone(), window, cx)
                }
                PanelEvent::OpenFile(path) => this.open_file(path.clone(), window, cx),
                PanelEvent::MakeProject(session) => this.make_project(session.clone(), window, cx),
                PanelEvent::PickFiles { project, start } => {
                    this.pick_project_files(project.clone(), start.clone(), window, cx)
                }
                PanelEvent::PickFolder { project, place } => {
                    this.pick_place_folder(project.clone(), place.clone(), window, cx)
                }
                PanelEvent::Ask { session, text } => {
                    this.ask_in_chat(session.clone(), text.clone(), window, cx)
                }
            },
        );
        self.projects_dock.panel = Some((panel, subscription));
    }

    /// The shown tab's session on this computer's server.
    pub(super) fn shown_served(&self, cx: &App) -> Option<String> {
        let session = self.tab_session(cx, |_| true)?;
        let (machine, id) = session.read(cx).on_server(cx)?;
        crate::features::remote::is_this_computer(&machine, cx).then_some(id)
    }

    /// Point the panel at the shown tab; the first time a project shows on
    /// this computer its panel opens by itself, without taking the keyboard.
    /// A thread shown is seen up to its last activity.
    pub(super) fn sync_project_panel(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let session = self.shown_served(cx);
        let role = session
            .as_deref()
            .and_then(|session| projects::of_session(session, cx));
        if let (Some(session), Some((_, Role::Thread))) = (&session, &role) {
            let session = session.clone();
            cx.defer(move |cx| projects::seen_open(&session, cx));
        }
        if let Some((project, _)) = &role
            && projects::get(cx).is_some_and(|p| !p.own().opened(project))
        {
            let project = project.clone();
            cx.defer_in(window, move |this, window, cx| {
                projects::change_own(cx, |own| own.open(&project));
                let focused = window.focused(cx);
                this.reveal_right_tool(LayoutTool::Projects, window, cx);
                if let Some(focused) = focused {
                    window.focus(&focused, cx);
                }
            });
        }
        if let Some((panel, _)) = &self.projects_dock.panel {
            panel.update(cx, |panel, cx| panel.follow(session, cx));
        }
        // A project's tabs are called after it and its threads, whose names
        // change with no event of their own sessions.
        let mut renamed = false;
        for pane in self.panes.values_mut() {
            let project = pane.session.as_ref().is_some_and(|agent| {
                agent
                    .read(cx)
                    .on_server(cx)
                    .is_some_and(|(_, id)| projects::of_session(&id, cx).is_some())
            });
            if project {
                renamed |= pane.sync_chrome(cx);
            }
        }
        if renamed {
            cx.notify();
        }
    }

    /// Opens session `session` of this computer's server, a project's
    /// orchestrator or thread, as a tab of its folder's workspace: the tab
    /// that has it already, or a new one attached to it, never a second
    /// agent.
    pub(super) fn open_project_session(
        &mut self,
        session: String,
        title: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // A thread on another machine is a session of that machine's server.
        let elsewhere = projects::get(cx)
            .and_then(|p| p.thread(&session))
            .map(|(_, thread)| thread.machine.clone())
            .filter(|machine| machine != crate::features::projects::HOME);
        let at = match elsewhere {
            Some(machine) => crate::features::remote::SessionRef {
                machine_name: crate::features::remote::machine_name(&machine, cx),
                machine,
                session,
                title,
            },
            None => crate::features::remote::SessionRef {
                machine: THIS_MACHINE.to_string(),
                machine_name: crate::features::remote::this_computer(cx)
                    .map(|machine| machine.saved.name.clone())
                    .unwrap_or_else(|| language::text(cx, "settings.remote.this_machine")),
                session,
                title,
            },
        };
        self.open_relay_session(at, false, window, cx);
    }

    pub(super) fn on_open_project_thread(
        &mut self,
        action: &OpenThread,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_project_session(action.session.clone(), action.title.clone(), window, cx);
    }

    pub(super) fn on_show_project_panel(
        &mut self,
        _: &ShowPanel,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.reveal_right_tool(LayoutTool::Projects, window, cx);
    }

    /// Turns the ordinary session `session` into a project named as its
    /// tab: its conversation stays whole.
    pub(super) fn make_project(
        &mut self,
        session: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let name = crate::features::remote::listed_session(THIS_MACHINE, &session, cx)
            .map(|listed| listed.title.clone())
            .filter(|title| !title.trim().is_empty());
        let name = name.map(|name| name.chars().take(120).collect::<String>());
        match projects::adopt(&session, name, cx) {
            Err(why) => window.push_notification(Notification::warning(why), cx),
            Ok(answer) => {
                cx.spawn_in(window, async move |this, cx| {
                    let outcome = answer.recv().await;
                    let _ = this.update_in(cx, |_, window, cx| {
                        if let Ok(Err(why)) = outcome {
                            window.push_notification(Notification::warning(why), cx);
                        }
                        cx.notify();
                    });
                })
                .detach();
            }
        }
    }

    /// The Context tab's add: a file or folder of this computer, picked
    /// with the explorer, is added to `project`.
    fn pick_project_files(
        &mut self,
        project: String,
        start: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        use crate::features::explorer::{ExplorerEvent, ExplorerView};
        let dir = std::path::PathBuf::from(&start);
        let dir = if dir.is_dir() {
            dir
        } else {
            self.active_cwd(cx)
        };
        let recent = self.recent_folders(cx);
        let backend = crate::features::backend::saved();
        let view = cx.new(|cx| ExplorerView::new(dir, recent, backend, window, cx).picking());
        let subscription = cx.subscribe_in(
            &view,
            window,
            move |this, _, event: &ExplorerEvent, window, cx| match event {
                ExplorerEvent::Pick(path) => {
                    this.close_overlay(window, cx);
                    let file = gentle_core::projects::model::ProjectFile {
                        machine: crate::features::projects::HOME.into(),
                        path: path.to_string_lossy().into_owned(),
                    };
                    projects::edit(
                        &project,
                        pi_rpc::remote::relay::projects::ProjectEdit::AddFiles {
                            files: vec![file],
                        },
                        cx,
                    );
                }
                ExplorerEvent::Close => this.close_overlay(window, cx),
                _ => {}
            },
        );
        self.show_overlay(Overlay::Explorer(view), subscription, window, cx);
    }

    /// The folder threads start in where `place` is, picked with the
    /// explorer on that machine.
    fn pick_place_folder(
        &mut self,
        project: String,
        place: gentle_core::projects::model::Place,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        use crate::features::explorer::{ExplorerEvent, ExplorerView};
        let here = place.machine == crate::features::projects::HOME;
        let view = if here {
            let dir = std::path::PathBuf::from(&place.folder);
            let dir = if dir.is_dir() {
                dir
            } else {
                self.active_cwd(cx)
            };
            let recent = self.recent_folders(cx);
            let backend = crate::features::backend::saved();
            cx.new(|cx| ExplorerView::new(dir, recent, backend, window, cx).picking())
        } else {
            let name = crate::features::remote::machine_name(&place.machine, cx);
            let (machine, start) = (place.machine.clone(), Some(place.folder.clone()));
            cx.new(|cx| ExplorerView::remote(machine, name, start, window, cx).picking())
        };
        let subscription = cx.subscribe_in(
            &view,
            window,
            move |this, _, event: &ExplorerEvent, window, cx| match event {
                ExplorerEvent::Pick(folder) => {
                    this.close_overlay(window, cx);
                    let folder = if here {
                        folder.to_string_lossy().into_owned()
                    } else {
                        crate::features::explorer::remote_path(folder)
                    };
                    let place = gentle_core::projects::model::Place {
                        folder,
                        ..place.clone()
                    };
                    projects::edit(
                        &project,
                        pi_rpc::remote::relay::projects::ProjectEdit::Place {
                            machine: place.machine.clone(),
                            place: Some(place),
                        },
                        cx,
                    );
                }
                ExplorerEvent::Close => this.close_overlay(window, cx),
                _ => {}
            },
        );
        self.show_overlay(Overlay::Explorer(view), subscription, window, cx);
    }

    /// Opens `session`'s chat and puts `text` in its composer, for the person
    /// to finish and send.
    fn ask_in_chat(
        &mut self,
        session: String,
        text: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let title = projects::tab_title(&session, cx).unwrap_or_default();
        self.open_project_session(session.clone(), title, window, cx);
        let agent = self.panes.values().find_map(|pane| {
            let agent = pane.session.clone()?;
            let on = agent.read(cx).on_server(cx)?;
            (on.1 == session).then_some(agent)
        });
        if let Some(agent) = agent {
            agent.update(cx, |agent, cx| agent.begin_with(text, window, cx));
        }
    }
}
