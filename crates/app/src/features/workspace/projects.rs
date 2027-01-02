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
    /// By tab id, when each project tab was last the shown one (a count
    /// that only grows), and the tab shown last: which threads are kept
    /// ([`Workspace::project_tabs_behind`]).
    pub(super) shown: HashMap<usize, u64>,
    pub(super) shown_last: Option<usize>,
}

/// How many thread tabs a workspace keeps while the tabs list in the
/// sidebar: those shown last.
pub(super) const THREADS_KEPT: usize = 4;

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

    /// The shown tab's session on this computer's server, or a project's
    /// session on the project's own machine.
    pub(super) fn shown_served(&self, cx: &App) -> Option<String> {
        let session = self.tab_session(cx, |_| true)?;
        let (machine, id) = session.read(cx).on_server(cx)?;
        let ours = crate::features::remote::is_this_computer(&machine, cx)
            || projects::of_session_at(&machine, &id, cx).is_some();
        ours.then_some(id)
    }

    /// Point the panel at the shown tab; the first time a project shows on
    /// this computer its panel opens by itself, without taking the keyboard.
    /// A thread shown is seen up to its last activity. Project tabs with no
    /// row are let go by [`Self::project_tabs_behind`]'s rule.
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
        self.note_project_tab_shown(cx);
        let behind = self.project_tabs_behind(cx);
        if !behind.is_empty() {
            cx.defer_in(window, move |this, _, cx| {
                this.let_go_project_tabs(&behind, cx)
            });
        }
    }

    /// The server session pane `pane`'s agent follows: this computer's, or
    /// another machine's.
    pub(super) fn pane_server_session(&self, pane: PaneId, cx: &App) -> Option<String> {
        let agent = self.panes.get(&pane)?.session.as_ref()?.read(cx);
        (agent.served().map(str::to_string))
            .or_else(|| agent.remote_session().map(|at| at.session.clone()))
    }

    /// Whether `tab` is a project's orchestrator or thread, known by its
    /// session (every pane of it one that [`projects::lists_apart`]). While
    /// tabs list in the sidebar it lists in Projects or in its panel, not
    /// among its workspace's tabs ([`Self::tab_listed`]). A tab mixing one
    /// with other panes lists as any other.
    pub(super) fn tab_lists_apart(&self, tab: &Tab, cx: &App) -> bool {
        let apart = |session: Option<&str>| session.is_some_and(|s| projects::lists_apart(s, cx));
        match &tab.state {
            TabState::Built { tree, .. } => {
                let leaves = tree.leaves();
                !leaves.is_empty()
                    && (leaves.iter())
                        .all(|pane| apart(self.pane_server_session(*pane, cx).as_deref()))
            }
            TabState::Unbuilt(saved) => {
                let panes = saved.layout.leaves();
                !panes.is_empty() && panes.iter().all(|pane| apart(pane.served.as_deref()))
            }
        }
    }

    /// Whether the shown workspace's shown tab is a project's that has no
    /// row ([`Self::tab_listed`]): its project's row is the chosen one then.
    pub(super) fn shown_lists_apart(&self, cx: &App) -> bool {
        self.project_tabs_apart()
            && (self.space())
                .and_then(|space| space.tabs.get(space.active))
                .is_some_and(|tab| self.tab_lists_apart(tab, cx))
    }

    /// Whether `tab` is in what lists the workspace's tabs (the sidebar, its
    /// counts and states, Search tabs, the Command center, the keyboard's
    /// steps): all but a project's while the tabs list in the sidebar, where
    /// Projects and its panel have them. With horizontal tabs there is no
    /// Projects section and the strip draws them, so they are in, as any tab.
    pub(super) fn tab_listed(&self, tab: &Tab, cx: &App) -> bool {
        !(self.project_tabs_apart() && self.tab_lists_apart(tab, cx))
    }

    /// Whether a project's sessions list apart from the workspace's: while
    /// the tabs list in the sidebar.
    pub(super) fn project_tabs_apart(&self) -> bool {
        self.layout_profiles.current().vertical_tabs()
    }

    /// What project `tab` ([`Self::tab_lists_apart`]) is of, and what it is
    /// there, by its shown pane's session.
    fn tab_project(&self, tab: &Tab, cx: &App) -> Option<(String, Role)> {
        let session = match &tab.state {
            TabState::Built { focused, .. } => self.pane_server_session(*focused, cx)?,
            TabState::Unbuilt(_) => tab.state.saved_focused()?.served.clone()?,
        };
        projects::of_session(&session, cx)
    }

    /// Whether a pane of `tab` holds something the person hasn't sent
    /// ([`SessionView::holds_unsent`]).
    fn tab_holds_unsent(&self, tab: &Tab, cx: &App) -> bool {
        (tab.leaves().into_iter())
            .filter_map(|pane| self.pane_agent(pane, cx))
            .any(|agent| agent.read(cx).holds_unsent(cx))
    }

    /// Notes the shown workspace's shown tab as shown now, when it is a
    /// project's.
    fn note_project_tab_shown(&mut self, cx: &App) {
        let Some(tab) = (self.space()).and_then(|space| space.tabs.get(space.active)) else {
            return;
        };
        let id = tab.id;
        if self.projects_dock.shown_last == Some(id) || !self.tab_lists_apart(tab, cx) {
            return;
        }
        // Tabs closed since are forgotten.
        let open: std::collections::HashSet<usize> = (self.spaces.iter())
            .flat_map(|space| space.tabs.iter().map(|tab| tab.id))
            .collect();
        let shown = &mut self.projects_dock.shown;
        shown.retain(|id, _| open.contains(id));
        let next = shown.values().max().copied().unwrap_or(0) + 1;
        shown.insert(id, next);
        self.projects_dock.shown_last = Some(id);
    }

    /// The ids of the project tabs to let go, in every workspace, while they
    /// have no row ([`Self::tab_listed`]). Never the shown tab, nor one that
    /// holds something unsent. An orchestrator stays while its project is
    /// the one its workspace shows; of threads, the [`THREADS_KEPT`] last
    /// shown stay (by when they were shown; restored ones, never shown yet,
    /// by when their tabs were opened), the older ones go.
    fn project_tabs_behind(&self, cx: &App) -> Vec<usize> {
        if !self.project_tabs_apart() {
            return Vec::new();
        }
        let mut behind = Vec::new();
        for space in &self.spaces {
            let shown = (space.tabs.get(space.active))
                .filter(|tab| self.tab_lists_apart(tab, cx))
                .and_then(|tab| self.tab_project(tab, cx))
                .map(|(project, _)| project);
            let mut threads = Vec::new();
            for (index, tab) in space.tabs.iter().enumerate() {
                if !self.tab_lists_apart(tab, cx) {
                    continue;
                }
                let keep = index == space.active || self.tab_holds_unsent(tab, cx);
                match self.tab_project(tab, cx) {
                    Some((_, Role::Thread)) => {
                        let at = self.projects_dock.shown.get(&tab.id).copied();
                        let when = (at.unwrap_or(0), self.tab_stamps(tab.id).opened, index);
                        threads.push((when, tab.id, keep));
                    }
                    Some((project, Role::Orchestrator))
                        if !keep && shown.as_ref() != Some(&project) =>
                    {
                        behind.push(tab.id);
                    }
                    _ => {}
                }
            }
            threads.sort_by_key(|(when, ..)| std::cmp::Reverse(*when));
            let old = threads.into_iter().skip(THREADS_KEPT);
            behind.extend(old.filter(|(.., keep)| !keep).map(|(_, id, _)| id));
        }
        behind
    }

    /// A project's tab has no row, so no close button of its own; the tabs
    /// [`Self::project_tabs_behind`] names are let go: their sessions go on
    /// in the server, Projects or the panel open them again, reloaded and
    /// shown at their end. Closing by the shortcut works as for any tab.
    /// The tabs kept come back at the next start, and go by the same rule.
    fn let_go_project_tabs(&mut self, ids: &[usize], cx: &mut Context<Self>) {
        let behind = self.project_tabs_behind(cx);
        let mut gone = false;
        for id in ids.iter().filter(|id| behind.contains(id)) {
            let found = self.spaces.iter().enumerate().find_map(|(space, s)| {
                let index = s.tabs.iter().position(|tab| tab.id == *id)?;
                Some((space, index))
            });
            let Some((space, index)) = found else {
                continue;
            };
            let space = &mut self.spaces[space];
            let tab = space.tabs.remove(index);
            if index < space.active {
                space.active -= 1;
            }
            // Its agents only let go: a project's sessions never end with a
            // tab (`SessionView::close_agent`).
            for pane in tab.leaves() {
                self.drop_pane(pane, cx);
            }
            gone = true;
        }
        if gone {
            self.prune_tab_selection(cx);
            self.schedule_save(cx);
            cx.notify();
        }
    }

    /// Opens session `session`, a project's orchestrator or thread, as a tab
    /// of its folder's workspace, on the project's own machine: the tab that
    /// has it already, or a new one attached to it, never a second agent.
    pub(super) fn open_project_session(
        &mut self,
        session: String,
        title: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // A thread on another machine than its project's home is a session
        // of that machine's server; the others are of the project's machine.
        let elsewhere = projects::get(cx)
            .and_then(|p| p.thread(&session))
            .map(|(_, thread)| thread.machine.clone())
            .filter(|machine| machine != crate::features::projects::HOME);
        let home = projects::get(cx)
            .and_then(|p| Some(p.machine_of(p.of_session(&session)?.0)?.to_string()))
            .filter(|machine| machine != THIS_MACHINE);
        let at = match elsewhere.or(home) {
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
        let name = name.map(|name| name.chars().take(projects::NAME_LIMIT).collect::<String>());
        match projects::adopt(THIS_MACHINE, &session, name, cx) {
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

    /// The Context tab's add: a file or folder of the project's machine,
    /// picked with the explorer there (this computer's, or that machine's
    /// over its link), is added to `project`.
    fn pick_project_files(
        &mut self,
        project: String,
        start: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        use crate::features::explorer::{ExplorerEvent, ExplorerView};
        use crate::features::projects::files::{self, Source};
        let there = match files::source(&project, crate::features::projects::HOME, cx) {
            Source::Here => None,
            Source::There(runner) => Some(runner),
            // Never this computer's files for another machine's project.
            Source::Elsewhere => {
                let why = files::unreached(&project, cx);
                window.push_notification(Notification::warning(why), cx);
                return;
            }
        };
        let view = match &there {
            None => {
                let dir = std::path::PathBuf::from(&start);
                let dir = if dir.is_dir() {
                    dir
                } else {
                    self.active_cwd(cx)
                };
                let recent = self.recent_folders(cx);
                let backend = crate::features::backend::saved();
                cx.new(|cx| ExplorerView::new(dir, recent, backend, window, cx).picking_files())
            }
            Some(runner) => {
                let (key, name) = (runner.fingerprint().to_string(), runner.name().to_string());
                let start = Some(start).filter(|start| !start.is_empty());
                cx.new(|cx| ExplorerView::remote(key, name, start, window, cx).picking_files())
            }
        };
        let here = there.is_none();
        let subscription = cx.subscribe_in(
            &view,
            window,
            move |this, _, event: &ExplorerEvent, window, cx| match event {
                ExplorerEvent::Pick(path) => {
                    this.close_overlay(window, cx);
                    let path = if here {
                        path.to_string_lossy().into_owned()
                    } else {
                        crate::features::explorer::remote_path(path)
                    };
                    let file = gentle_core::projects::model::ProjectFile {
                        machine: crate::features::projects::HOME.into(),
                        path,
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
