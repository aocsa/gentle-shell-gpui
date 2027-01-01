//! Projects (contract: `docs/projects.md`): one long conversation with an
//! orchestrator, which hands work to threads, each a session of this
//! computer's `gentle-shell-server`. The engine there is the only part that
//! changes a project; the app lists them, draws one, and sends the person's
//! decisions, all through the relay's `project_*` messages
//! (`pi_rpc::remote::relay::projects`).
//!
//! - [`Projects`] (this file and `client.rs`): the list and the views of this
//!   computer's projects, asked again whenever the server says one changed
//!   (`projects_changed`), never polled. A server that doesn't offer them is
//!   said once, and the feature stays away.
//! - `own.rs`: what is the person's own on this computer (seen times, the
//!   panel opened before, projects off the list, folds, the tab shown).
//! - `threads.rs`: a view as the rules of `gentle_core::projects` take it,
//!   and how the panel says what they give.
//! - `panel.rs`, `row.rs`, `asks.rs`: the Project panel of the right rail.
//! - `new_project.rs`: the sheet of the sidebar's +.
//! - `chat.rs`: what a project's conversation shows of its threads.
//! - `reviews.rs`: Gentle AI's review questions, skipped in a whole project
//!   once the person chose so.
//!
//! The sidebar's section lives with the workspace
//! (`workspace/sidebars/projects.rs`), which opens tabs.
//!
//! Ported in behaviour and wording from pi-roam-projects 0.9.1 (`2cbbdaa`,
//! MIT, Ben Vinegar); drawn with this app's own parts.

mod asks;
pub(crate) mod chat;
mod client;
mod context;
mod machines;
mod new_project;
mod own;
mod panel;
mod previews;
pub(crate) mod reviews;
mod row;
pub(crate) mod threads;
mod tips;
mod views;

#[cfg(test)]
mod tests;

#[cfg(test)]
pub(crate) use previews::preview_size;
#[cfg(test)]
pub(crate) use tips::tips_built_take;

use std::collections::HashMap;
use std::path::PathBuf;

use gpui_kit::*;
use pi_rpc::remote::relay::projects::{ProjectSummary, ProjectView, ThreadView, Unreadable};

pub(crate) use chat::{OpenThread, ShowPanel};
pub(crate) use client::{adopt, connected, delete, edit, heard, lost, rename};
pub(crate) use machines::HOME;
pub(crate) use new_project::{NewProjectEvent, NewProjectSheet};
#[cfg(test)]
pub(crate) use own::Own;
pub(crate) use panel::{PanelEvent, ProjectPanel};

/// Whether this computer's server runs projects for its owner.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Support {
    /// Not connected yet.
    #[default]
    Unknown,
    Yes,
    /// Its `hello` doesn't offer them: an older server.
    No,
}

/// What a session is to a project.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Role {
    Orchestrator,
    Thread,
}

/// A request on its way, by its id.
enum Pending {
    List,
    Get(String),
    /// Made or adopted a project: who waits for `(project, session)`.
    Start(async_channel::Sender<Result<(String, String), String>>),
    /// An edit, a thread's act or a removal of `project`; a refusal is said.
    Act(String),
    /// An answer to a thread's question through the project's home: who
    /// waits for what the server says.
    Answer(async_channel::Sender<serde_json::Value>),
}

/// The projects of this computer's server, as the app last heard them.
#[derive(Default)]
pub(crate) struct Projects {
    support: Support,
    /// It was said that the server runs no projects.
    said: bool,
    /// The list, newest activity first; `None` until it came.
    list: Option<Vec<ProjectSummary>>,
    unreadable: Vec<Unreadable>,
    views: HashMap<String, ProjectView>,
    pending: HashMap<String, Pending>,
    next: u64,
    own: own::Own,
    /// Where `own` is kept; none in tests that set none.
    path: Option<PathBuf>,
    /// By project, when each thread nothing was heard of was first seen.
    unheard: HashMap<String, HashMap<String, i64>>,
    /// Why the last decision was refused, by project.
    refused: HashMap<String, String>,
    /// By thread session, the person's own words waiting for the question
    /// that asks for them, with the list question they chose them in.
    words: HashMap<String, (String, String)>,
    /// By project, the threads the Working line showed last and since when
    /// none works: it stays a moment.
    linger: std::cell::RefCell<HashMap<String, Lingering>>,
    /// By session, the card of its open questions above its chat's composer.
    cards: std::cell::RefCell<HashMap<String, Entity<asks::AskView>>>,
}

impl Global for Projects {}

/// The threads the Working line showed last, since when none works, and
/// whether a redraw for its end was asked.
type Lingering = (
    Vec<gentle_core::projects::threads::Thread>,
    std::time::Instant,
    bool,
);

/// Keeps what is in `input` to `max` characters, typed or pasted, as the
/// original's fields do.
pub(crate) fn hold_to(
    input: &Entity<gpui_kit::component::input::InputState>,
    max: usize,
    window: &mut Window,
    cx: &mut App,
) {
    let text = input.read(cx).value().to_string();
    if text.chars().count() > max {
        let cut: String = text.chars().take(max).collect();
        input.update(cx, |input, cx| input.set_value(cut, window, cx));
    }
}

/// The longest name of a project or a thread.
pub(crate) const NAME_LIMIT: usize = pi_rpc::remote::relay::projects::NAME_LIMIT;

/// Now, in Unix ms.
pub(crate) fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |since| since.as_millis() as i64)
}

/// Reads what was kept on this computer.
pub fn init(cx: &mut App) {
    let path = crate::shared::data_dir::app().map(|dir| dir.join(own::FILE));
    load(path, cx);
}

/// Starts the feature with what `path` keeps (tests give their own).
pub(crate) fn load(path: Option<PathBuf>, cx: &mut App) {
    let own = path.as_deref().map(own::Own::read).unwrap_or_default();
    cx.set_global(Projects {
        own,
        path,
        ..Projects::default()
    });
}

pub(crate) fn get(cx: &App) -> Option<&Projects> {
    cx.try_global::<Projects>()
}

impl Projects {
    pub(crate) fn support(&self) -> Support {
        self.support
    }

    /// Whether it was said that the server runs no projects.
    #[cfg(test)]
    pub(crate) fn said_once(&self) -> bool {
        self.said
    }

    /// The listed projects, newest activity first, without those taken off
    /// the list; `None` until the server listed them.
    pub(crate) fn listed(&self) -> Option<Vec<&ProjectSummary>> {
        let list = self.list.as_ref()?;
        Some(list.iter().filter(|p| !self.own.removed(&p.id)).collect())
    }

    pub(crate) fn unreadable(&self) -> &[Unreadable] {
        &self.unreadable
    }

    pub(crate) fn summary(&self, project: &str) -> Option<&ProjectSummary> {
        self.list.iter().flatten().find(|p| p.id == project)
    }

    pub(crate) fn view(&self, project: &str) -> Option<&ProjectView> {
        self.views.get(project)
    }

    pub(crate) fn own(&self) -> &own::Own {
        &self.own
    }

    pub(crate) fn refused(&self, project: &str) -> Option<&str> {
        self.refused.get(project).map(String::as_str)
    }

    /// The project `session` belongs to, and what it is there: as the server
    /// lists it, else, until its list or its project's view comes (right
    /// after the start), as it was last listed.
    pub(crate) fn of_session(&self, session: &str) -> Option<(&str, Role)> {
        let list = self.list.iter().flatten();
        if let Some(summary) = list.clone().find(|p| p.session == session) {
            return Some((&summary.id, Role::Orchestrator));
        }
        if let Some(summary) = list
            .clone()
            .find(|p| p.sessions.iter().any(|s| s == session))
        {
            return Some((&summary.id, Role::Thread));
        }
        let live = self.views.values().find_map(|view| {
            view.threads
                .iter()
                .any(|thread| thread.session == session)
                .then_some((view.id.as_str(), Role::Thread))
        });
        if live.is_some() {
            return live;
        }
        let known = self.own.known(session)?;
        let unheard = match &self.list {
            None => true,
            // A listed orchestrator would have been found above.
            Some(list) => {
                !known.orchestrator
                    && list.iter().any(|p| p.id == known.project)
                    && !self.views.contains_key(&known.project)
            }
        };
        let role = if known.orchestrator {
            Role::Orchestrator
        } else {
            Role::Thread
        };
        unheard.then_some((known.project.as_str(), role))
    }

    /// Keeps the sessions of the projects as now listed, for the next start;
    /// whether that changed what is kept.
    fn remember_sessions(&mut self) -> bool {
        let Some(list) = &self.list else {
            return false;
        };
        let mut known = std::collections::BTreeMap::new();
        let thread = |project: &str| own::Known {
            project: project.to_string(),
            orchestrator: false,
        };
        for summary in list {
            for session in &summary.sessions {
                known.insert(session.clone(), thread(&summary.id));
            }
        }
        for view in self.views.values() {
            for t in &view.threads {
                known.insert(t.session.clone(), thread(&view.id));
            }
        }
        for summary in list {
            let orchestrator = own::Known {
                project: summary.id.clone(),
                orchestrator: true,
            };
            known.insert(summary.session.clone(), orchestrator);
        }
        self.own.set_known(known)
    }

    /// A thread, by its session.
    pub(crate) fn thread(&self, session: &str) -> Option<(&ProjectView, &ThreadView)> {
        self.views.values().find_map(|view| {
            let thread = view.threads.iter().find(|t| t.session == session)?;
            Some((view, thread))
        })
    }

    /// Whether a thread of `project` waits on the person.
    pub(crate) fn waits(&self, project: &str) -> bool {
        // The summary counts the orchestrator's own questions too.
        if self.summary(project).is_some_and(|p| p.needs > 0) {
            return true;
        }
        self.views.get(project).is_some_and(|view| {
            let asked = |session: &str| !asks::questions_of(view, session).is_empty();
            asked(&view.session) || (view.threads.iter()).any(|t| !t.archived && asked(&t.session))
        })
    }

    /// When each thread of `project` nothing was heard of was first seen.
    pub(crate) fn unheard(&self, project: &str) -> HashMap<String, i64> {
        self.unheard.get(project).cloned().unwrap_or_default()
    }

    fn save(&self) {
        if let Some(path) = &self.path
            && let Err(error) = self.own.write(path)
        {
            eprintln!("projects: couldn't save {}: {error}", path.display());
        }
    }
}

/// Changes what is the person's own, and keeps it.
pub(crate) fn change_own(cx: &mut App, change: impl FnOnce(&mut own::Own) -> bool) {
    if !cx.has_global::<Projects>() {
        return;
    }
    let projects = cx.global_mut::<Projects>();
    if change(&mut projects.own) {
        projects.save();
        cx.refresh_windows();
    }
}

/// The project and role of `session` of this computer's server.
pub(crate) fn of_session(session: &str, cx: &App) -> Option<(String, Role)> {
    let (project, role) = get(cx)?.of_session(session)?;
    Some((project.to_string(), role))
}

/// What a tab of `session` is called: its project's name for an
/// orchestrator, its thread's for a thread, following a rename; none for a
/// session that is neither.
pub(crate) fn tab_title(session: &str, cx: &App) -> Option<String> {
    let projects = get(cx)?;
    match projects.of_session(session)? {
        (project, Role::Orchestrator) => projects.summary(project).map(|p| p.name.clone()),
        (_, Role::Thread) => projects.thread(session).map(|(_, t)| t.name.clone()),
    }
}

/// Whether closing a tab of `session`, or quitting, leaves it running: every
/// session of a project goes on without the app.
pub(crate) fn keeps_running(session: &str, cx: &App) -> bool {
    get(cx).is_some_and(|projects| projects.of_session(session).is_some())
}

/// Whether `session` lists in the Projects section or the panel instead of
/// among the workspace's sessions: a listed project's orchestrator, or any
/// thread. One taken off the list is an ordinary session again.
pub(crate) fn lists_apart(session: &str, cx: &App) -> bool {
    let Some(projects) = get(cx) else {
        return false;
    };
    match projects.of_session(session) {
        Some((project, Role::Orchestrator)) => !projects.own.removed(project),
        Some((_, Role::Thread)) => true,
        None => false,
    }
}

/// The threads at work now, in every project: work that goes on when the
/// app quits.
pub(crate) fn working_threads(cx: &App) -> Vec<String> {
    let Some(projects) = get(cx) else {
        return Vec::new();
    };
    let now = now_ms();
    projects
        .views
        .values()
        .flat_map(|view| {
            let source = threads::source(view, projects, now);
            let groups = gentle_core::projects::threads::thread_groups(&source, "");
            groups
                .get(gentle_core::projects::threads::Group::Working)
                .iter()
                .map(|thread| thread.conversation.clone())
                .collect::<Vec<_>>()
        })
        .collect()
}

/// The person has the tab of `session` open with its last news `at`:
/// a thread's new dot goes.
pub(crate) fn seen_open(session: &str, cx: &mut App) {
    let Some((project, at)) = get(cx).and_then(|projects| {
        let (view, thread) = projects.thread(session)?;
        Some((view.id.clone(), thread.news()))
    }) else {
        return;
    };
    change_own(cx, |own| {
        let seen = own.seen(&project);
        match gentle_core::projects::threads::seen_up_to(&seen, session, Some(at)) {
            Some(at) => own.see(&project, session, at),
            None => false,
        }
    });
}
