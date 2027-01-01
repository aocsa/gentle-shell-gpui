//! The Projects engine (contract: `docs/projects.md`): one long conversation
//! with an orchestrator, which hands work to threads, each a session of this
//! server. The engine is the only part that changes a project; the rules it
//! applies are `gentle_core::projects`, the agents ask it through the
//! Projects extension (`pi_rpc::extensions`), and the owner's clients through
//! the relay's `project_*` messages.
//!
//! - [`store`]: the saved projects.
//! - [`engine`]: projects made, adopted and removed; what agents are told of
//!   one, and the view the app draws.
//! - [`runs`]: what comes into a thread's run, the reports of its end, and
//!   the deliveries that carry them, once each and in order.
//! - [`calls`]: the agents' calls and the project tools.
//! - [`client`]: the owner's requests.
//! - [`worktrees`]: threads' git worktrees, and [`pulls`]: following the
//!   pull requests threads open.
//! - [`remote`]: threads on other machines, as their home sees them, and
//!   [`guests`]: threads of other machines' projects that run here.
//! - [`reviews`]: Gentle AI's review questions, skipped for the person once
//!   they chose so for the project.
//!
//! How the server learns what happened: a session's agent stream is read by
//! the host's `follow`, which hands the engine each call
//! ([`heard_call`]), each event ([`heard_event`]) and each dialog a thread
//! opens ([`Projects::heard_dialog`]); what a client writes to a session goes
//! through the host's `write_asked` ([`Projects::client_wrote`]: a prompt is
//! a person's words, an `abort` a person's stop), and its answers through
//! `answer` ([`Projects::answered`]). An agent that starts is told with
//! [`agent_started`], one that stops failing with [`agent_ended`].
//!
//! Locks: the host's state lock may be held while [`Projects::inner`] is
//! taken, never the other way round: nothing here asks the host anything
//! while it holds `inner`. No lock is held while a session is written to or
//! its file read, and `follow` never waits: what takes time runs on a thread
//! of its own.

pub(crate) mod calls;
pub(crate) mod client;
pub(crate) mod engine;
pub(crate) mod guests;
pub(crate) mod pulls;
pub(crate) mod questions;
pub(crate) mod remote;
pub(crate) mod reviews;
pub(crate) mod runs;
pub(crate) mod store;
pub(crate) mod worktrees;

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock, Weak};

use gentle_core::projects::prompt::ProjectContext;
use pi_rpc::UiRequest;
use pi_rpc::remote::relay::projects::{QuestionView, Unreadable};
use serde_json::Value;

use crate::host::Server;
use store::Saved;

/// The id this machine has in a project's records (`ProjectFile::machine`,
/// `Place::machine`). Another machine's is its id in the app's list, which
/// for one reached over SSH or the tailnet is its address ([`remote`]).
pub const MACHINE: &str = "local";

/// What a person is called in what a thread's run took in.
fn person() -> String {
    std::env::var("USER")
        .or_else(|_| std::env::var("USERNAME"))
        .ok()
        .filter(|name| !name.is_empty())
        .unwrap_or_else(|| "the owner".into())
}

/// What this machine is called.
fn machine_name() -> String {
    #[cfg(unix)]
    if let Ok(name) = std::fs::read_to_string("/etc/hostname") {
        let name = name.trim();
        if !name.is_empty() {
            return name.to_string();
        }
    }
    std::env::var("HOSTNAME")
        .or_else(|_| std::env::var("COMPUTERNAME"))
        .ok()
        .filter(|name| !name.is_empty())
        .unwrap_or_else(|| "This machine".into())
}

pub(crate) fn now() -> i64 {
    crate::host::now_ms() as i64
}

/// The engine's state: the projects, and what only this run knows of their
/// sessions.
pub(crate) struct Projects {
    state: PathBuf,
    /// This machine's name, as agents are told it.
    machine: String,
    inner: Mutex<Inner>,
    /// Saves of each project, in order: the number of the last written;
    /// [`REMOVED`] once it was removed.
    written: Mutex<HashMap<String, u64>>,
    /// Held while deliveries go to a session, one sender at a time, so they
    /// keep their order.
    sending: Mutex<HashMap<String, Arc<Mutex<()>>>>,
    /// What the watch of pull requests keeps while the server runs.
    pub(crate) pulls: pulls::Watching,
    /// The other machines this home's threads run on.
    pub(crate) remote: remote::Links,
    /// The threads of other machines' projects that run here.
    pub(crate) guests: guests::Guests,
    /// The server, once it runs: for what hooks under its lock do later.
    server: OnceLock<Weak<Server>>,
    /// Each session's tool calls waiting for their turn: taken one after
    /// another in the order its agent made them, as the original does. A
    /// session is listed while its calls are being taken.
    ordered: Mutex<HashMap<String, std::collections::VecDeque<UiRequest>>>,
}

#[derive(Default)]
pub(crate) struct Inner {
    pub projects: Vec<Saved>,
    pub unreadable: Vec<Unreadable>,
    /// What this run knows of each session of a project, by its id.
    pub live: HashMap<String, Live>,
    /// The clients that asked for the list: each change is told them.
    pub listeners: HashSet<u64>,
    /// The saves asked of each project, numbered.
    pub saves: HashMap<String, u64>,
    /// The questions answered while the server runs: a later answer is told
    /// that it came too late.
    pub settled: HashSet<String>,
    /// Questions not yet in their project's file: no one is shown one that a
    /// stop of the server could still lose.
    pub unsaved: HashSet<String>,
    /// Threads a stop of the server cut short: their conversation is looked
    /// at again once their agent starts, for what the engine missed then.
    pub rescan: HashSet<String>,
    /// The last time something came for an agent ([`Self::came`]).
    pub last_came: i64,
}

/// What this run knows of a session of a project.
#[derive(Default)]
pub(crate) struct Live {
    /// News given and not yet confirmed: how the project stood then.
    pub news: Option<ProjectContext>,
    /// The questions its agent waits on a person for, in the order asked.
    pub questions: Vec<QuestionView>,
    /// The deliveries sent to its agent now running.
    pub sent: HashSet<String>,
    /// Its conversation was looked at for deliveries already in it since its
    /// agent started.
    pub scanned: bool,
    /// Why the run under way failed, as its agent said.
    pub error: Option<String>,
    /// The run under way has given its final answer: words the agent queued
    /// that it takes now make a run of their own.
    pub answered: bool,
    /// When something first came for its agent to read since its last turn:
    /// its next turn counts from then, so that threads given work one after
    /// another stand in that order, however fast each agent starts.
    pub came_at: Option<i64>,
    /// How long its agent took to take up what came last: its later turns
    /// count that much earlier, so that an agent slow to start keeps its
    /// place.
    pub lag: i64,
    /// Its conversation file is being asked for.
    pub asking_file: bool,
    /// Its section was written as it was started, and its agent hasn't asked
    /// for it yet: it gets that one, with what changed since as news.
    pub section_at_start: bool,
    /// How many of those queued words still belong to the run they began:
    /// the agent reads them one after another, answering each, yet what came
    /// while one run went on makes one run, as in the original.
    pub batch: usize,
    /// The person picked [`gentle_core::projects::prompt::CHANGE_MY_COPY`]
    /// in a question of this agent's: its `edit` and `write` may
    /// change their copy until its run ends. Never saved: after a restart it
    /// asks again.
    pub own_copy: bool,
    /// Gentle AI's review questions open in it, asked of the person: given
    /// their skip once the person skips reviews in the project.
    pub reviews: Vec<reviews::Open>,
}

impl Inner {
    /// The project session `session` belongs to, by index.
    pub fn of(&self, session: &str) -> Option<usize> {
        self.projects
            .iter()
            .position(|project| project.member(session).is_some())
    }

    pub fn project(&self, id: &str) -> Option<usize> {
        self.projects.iter().position(|project| project.id == id)
    }

    /// Something came for `session`'s agent to read now.
    pub fn came(&mut self, session: &str) {
        // Never two at one time: what came later stands later.
        let at = now().max(self.last_came + 1);
        let live = self.live.entry(session.to_string()).or_default();
        if live.came_at.is_none() {
            live.came_at = Some(at);
            self.last_came = at;
        }
    }

    /// Whether `session` is a thread (not the orchestrator) of a project.
    pub fn is_thread(&self, session: &str) -> bool {
        self.of(session)
            .is_some_and(|at| self.projects[at].orchestrator.session != session)
    }

    /// Notes that project `at` changes and must be saved: its save's number.
    pub fn touch(&mut self, at: usize, revised: bool) -> (String, u64) {
        let project = &mut self.projects[at];
        if revised {
            project.revision += 1;
        }
        let id = project.id.clone();
        let number = self.saves.entry(id.clone()).or_default();
        *number += 1;
        (id, *number)
    }
}

impl Projects {
    /// The projects saved in `state`. What a crash cut short goes on, or is
    /// ended here ([`runs::after_crash`]).
    pub(crate) fn load(state: &Path) -> Self {
        let (projects, unreadable) = store::load(state);
        let engine = Self {
            state: state.to_path_buf(),
            machine: machine_name(),
            inner: Mutex::new(Inner {
                projects,
                unreadable,
                ..Inner::default()
            }),
            written: Mutex::default(),
            sending: Mutex::default(),
            pulls: pulls::Watching::default(),
            remote: remote::Links::load(state),
            guests: guests::Guests::load(state),
            server: OnceLock::new(),
            ordered: Mutex::default(),
        };
        let touched: Vec<String> = {
            let mut inner = engine.inner.lock().unwrap();
            runs::after_crash(&mut inner)
                .into_iter()
                .map(|at| inner.projects[at].id.clone())
                .collect()
        };
        for id in touched {
            engine.persist(&id);
        }
        engine
    }

    /// The server, while it runs.
    fn server(&self) -> Option<Arc<Server>> {
        self.server.get().and_then(Weak::upgrade)
    }

    /// Whether `session` belongs to a project, here or as another machine's
    /// guest: its agent gets the extension.
    pub(crate) fn is_member(&self, session: &str) -> bool {
        self.inner.lock().unwrap().of(session).is_some() || self.guests.is_guest(session)
    }

    /// The orchestrator of the project whose thread `session` is; none for
    /// an orchestrator, or a session of no project.
    pub(crate) fn orchestrator_of(&self, session: &str) -> Option<String> {
        let inner = self.inner.lock().unwrap();
        let at = inner.of(session)?;
        let main = &inner.projects[at].orchestrator.session;
        (main != session).then(|| main.clone())
    }

    /// Whether `session` is a guest: a thread of another machine's project.
    pub(crate) fn is_guest(&self, session: &str) -> bool {
        self.guests.is_guest(session)
    }

    /// The conversation file session `session` of a project was last known by.
    pub(crate) fn file_of(&self, session: &str) -> Option<String> {
        if self.guests.is_guest(session) {
            return self.guests.file_of(session);
        }
        let inner = self.inner.lock().unwrap();
        let at = inner.of(session)?;
        inner.projects[at].member(session)?.file.clone()
    }

    /// Whether `session` must stay awake: its run is going, or something
    /// waits to be given to it.
    pub(crate) fn holds_awake(&self, session: &str) -> bool {
        if self.guests.is_guest(session) {
            return self.guests.holds_awake(session);
        }
        let inner = self.inner.lock().unwrap();
        let Some(at) = inner.of(session) else {
            return false;
        };
        let project = &inner.projects[at];
        project.deliveries.iter().any(|one| one.to == session)
            || project
                .member(session)
                .is_some_and(|member| member.run == store::Run::Busy)
    }

    /// Save project `id` as it is now, unless a later save was written.
    pub(crate) fn persist(&self, id: &str) -> bool {
        let (number, text) = {
            let mut inner = self.inner.lock().unwrap();
            let Some(at) = inner.project(id) else {
                return true;
            };
            let text = inner.projects[at].to_json().to_string();
            let number = *inner.saves.entry(id.to_string()).or_default();
            (number, text)
        };
        let mut written = self.written.lock().unwrap();
        if written
            .get(id)
            .is_some_and(|last| *last == REMOVED || (*last >= number && number != 0))
        {
            return true;
        }
        match store::write(&self.state, id, &text) {
            Ok(()) => {
                written.insert(id.to_string(), number);
                true
            }
            Err(error) => {
                eprintln!("project {id}: could not save it: {error:#}");
                false
            }
        }
    }

    /// Forget project `id`'s file: it was removed.
    fn forget(&self, id: &str) {
        // A save that read it before writes nothing after.
        let mut written = self.written.lock().unwrap();
        written.insert(id.to_string(), REMOVED);
        let file = store::file(&self.state, id);
        if let Err(error) = std::fs::remove_file(&file)
            && error.kind() != std::io::ErrorKind::NotFound
        {
            eprintln!("project {id}: could not remove {}: {error}", file.display());
        }
    }

    /// The lock that orders what is sent to `session`.
    fn sending(&self, session: &str) -> Arc<Mutex<()>> {
        self.sending
            .lock()
            .unwrap()
            .entry(session.to_string())
            .or_default()
            .clone()
    }

    /// A dialog its agent opened in `session`: a thread's question to a
    /// person. The host holds its state lock.
    pub(crate) fn heard_dialog(&self, session: &str, request: &UiRequest) {
        if self.guests.is_guest(session) {
            return guests::heard_dialog(self, session, request);
        }
        reviews::heard(self, session, request);
        runs::heard_dialog(self, session, request);
    }

    /// The answer the engine gives for the person to the dialog `request`
    /// opened in `session`, before anyone sees it: the skip of Gentle AI's
    /// review question, once the person skips reviews in its project
    /// ([`reviews`]). The host holds its state lock; when it sent the
    /// answer it says so with [`Self::review_skipped`].
    pub(crate) fn skips_review(
        &self,
        session: &str,
        request: &UiRequest,
    ) -> Option<pi_rpc::UiAnswer> {
        reviews::skips(self, session, request)
    }

    /// The answer of [`Self::skips_review`] went to `session`'s agent. The
    /// host holds its state lock.
    pub(crate) fn review_skipped(&self, session: &str, request: &UiRequest) {
        reviews::skipped(self, session, request);
    }

    /// What a client wrote to `session`'s agent: a prompt is a person's words,
    /// an `abort` a person's stop. The host holds its state lock.
    pub(crate) fn client_wrote(&self, session: &str, command: &Value) {
        if self.guests.is_guest(session) {
            return guests::client_wrote(self, session, command);
        }
        runs::client_wrote(self, session, command);
    }

    /// A client answered `session`'s dialog `dialog`. The host holds its
    /// state lock.
    pub(crate) fn answered(&self, session: &str, dialog: &str, answer: &pi_rpc::UiAnswer) {
        reviews::gone(self, session, dialog);
        if self.guests.is_guest(session) {
            return guests::answered(self, session, dialog, Some(answer));
        }
        runs::answered(self, session, dialog, Some(answer));
    }

    /// `session`'s dialog `dialog` went unanswered in its time. The host
    /// holds its state lock.
    pub(crate) fn expired(&self, session: &str, dialog: &str) {
        reviews::gone(self, session, dialog);
        if self.guests.is_guest(session) {
            return guests::answered(self, session, dialog, None);
        }
        runs::answered(self, session, dialog, None);
    }

    /// A client is gone: it follows no list and no home any more.
    pub(crate) fn client_left(&self, number: u64) {
        self.inner.lock().unwrap().listeners.remove(&number);
        self.guests.client_left(number);
    }
}

/// What [`Projects::written`] has for a project removed.
const REMOVED: u64 = u64::MAX;

/// Run `work` on a thread of its own: `follow` and the clients never wait.
pub(crate) fn apart(name: &str, work: impl FnOnce() + Send + 'static) {
    if let Err(error) = std::thread::Builder::new().name(name.into()).spawn(work) {
        eprintln!("projects: could not start {name}: {error}");
    }
}

/// A call of session `session`'s agent to the engine, on a thread of its own.
pub(crate) fn heard_call(server: &Arc<Server>, session: &str, request: UiRequest) {
    let guest = server.projects.is_guest(session);
    if !guest {
        // Confirmed by the next call of any kind: this one.
        calls::confirm_news(server, session);
        learn_file(server, session);
    }
    let answer = move |server: &Arc<Server>, session: &str, request: &UiRequest| {
        if guest {
            guests::call(server, session, request)
        } else {
            calls::answer(server, session, request)
        }
    };
    if !is_tool_call(&request) {
        let (server, session) = (server.clone(), session.to_string());
        apart("project-call", move || answer(&server, &session, &request));
        return;
    }
    // Tool calls in the order they were made: of two threads of one name the
    // first starts, and threads start in the order asked.
    let first = {
        let mut ordered = server.projects.ordered.lock().unwrap();
        match ordered.get_mut(session) {
            Some(waiting) => {
                waiting.push_back(request);
                false
            }
            None => {
                ordered.insert(session.to_string(), [request].into());
                true
            }
        }
    };
    if !first {
        return;
    }
    let (server, session) = (server.clone(), session.to_string());
    apart("project-calls", move || {
        loop {
            let next = {
                let mut ordered = server.projects.ordered.lock().unwrap();
                let waiting = ordered.get_mut(&session).expect("listed while taken");
                match waiting.pop_front() {
                    Some(next) => next,
                    None => {
                        ordered.remove(&session);
                        return;
                    }
                }
            };
            answer(&server, &session, &next);
        }
    });
}

/// While the engine doesn't know `session`'s conversation file, each call of
/// its agent asks for it again, one at a time: under load the agent may not
/// say it in time as it starts, and a run a crash cuts short is read, and
/// resumed, there.
fn learn_file(server: &Arc<Server>, session: &str) {
    {
        let mut inner = server.projects.inner.lock().unwrap();
        let Some(at) = inner.of(session) else {
            return;
        };
        if inner.projects[at]
            .member(session)
            .is_none_or(|member| member.file.is_some())
        {
            return;
        }
        let live = inner.live.entry(session.to_string()).or_default();
        if std::mem::replace(&mut live.asking_file, true) {
            return;
        }
    }
    let (server, session) = (server.clone(), session.to_string());
    apart("project-file", move || {
        server.learn_project_file(&session);
        let mut inner = server.projects.inner.lock().unwrap();
        if let Some(live) = inner.live.get_mut(&session) {
            live.asking_file = false;
        }
    });
}

/// Whether `request` is a call of a project tool.
fn is_tool_call(request: &UiRequest) -> bool {
    let pi_rpc::UiMethod::Input { placeholder, .. } = &request.method else {
        return false;
    };
    placeholder
        .as_deref()
        .and_then(|text| serde_json::from_str::<Value>(text).ok())
        .is_some_and(|call| call["op"] == "tool")
}

/// An event of session `session`'s agent.
pub(crate) fn heard_event(server: &Arc<Server>, session: &str, event: &Value) {
    if server.projects.is_guest(session) {
        return guests::heard_event(server, session, event);
    }
    runs::heard_event(server, session, event);
}

/// Session `session`'s conversation is in `file` now: saved, so that a run
/// a crash cuts short is read there. The host may hold its state lock.
pub(crate) fn file_learned(server: &Arc<Server>, session: &str, file: &str) {
    if server.projects.is_guest(session) {
        if let Some(home) = server.projects.guests.file_learned(session, file) {
            let server = server.clone();
            apart("project-guest-save", move || guests::flush(&server, &home));
        }
        return;
    }
    let id = {
        let mut inner = server.projects.inner.lock().unwrap();
        let Some(at) = inner.of(session) else {
            return;
        };
        let member = inner.projects[at].member_mut(session).expect("a member");
        if member.file.as_deref() == Some(file) {
            return;
        }
        member.file = Some(file.to_string());
        inner.touch(at, false).0
    };
    let server = server.clone();
    apart("project-save", move || {
        server.projects.persist(&id);
    });
}

/// Session `session`'s agent started: what waits for it goes now.
pub(crate) fn agent_started(server: &Arc<Server>, session: &str) {
    if server.projects.is_guest(session) {
        return guests::agent_started(server, session);
    }
    if !server.projects.is_member(session) {
        return;
    }
    {
        let mut inner = server.projects.inner.lock().unwrap();
        let live = inner.live.entry(session.to_string()).or_default();
        live.sent.clear();
        live.scanned = false;
        live.questions.clear();
    }
    let (server, session) = (server.clone(), session.to_string());
    apart("project-send", move || runs::send(&server, &session, true));
}

/// Session `session`'s agent stopped on its own, failing, for `why`.
pub(crate) fn agent_ended(server: &Arc<Server>, session: &str, why: &str) {
    if !server.projects.is_member(session) {
        return;
    }
    let guest = server.projects.is_guest(session);
    let (server, session, why) = (server.clone(), session.to_string(), why.to_string());
    apart("project-ended", move || {
        if guest {
            guests::agent_ended(&server, &session, &why)
        } else {
            runs::agent_ended(&server, &session, &why)
        }
    });
}

/// After the saved sessions came back: what waits for one that sleeps wakes
/// it, one the server's list lost (a crash before it was saved there) starts
/// on its conversation, and the rest goes. The pull requests are watched.
pub(crate) fn resume(server: &Arc<Server>) {
    let _ = server.projects.server.set(Arc::downgrade(server));
    let targets: Vec<(String, String, String)> = {
        let inner = server.projects.inner.lock().unwrap();
        let mut targets: Vec<(String, String, String)> = Vec::new();
        for project in &inner.projects {
            for delivery in &project.deliveries {
                if targets.iter().all(|(to, ..)| *to != delivery.to)
                    && let Some(member) = project.member(&delivery.to)
                    && !member.is_remote()
                {
                    targets.push((
                        delivery.to.clone(),
                        member.name.clone(),
                        member.folder.clone(),
                    ));
                }
            }
        }
        targets
    };
    for (session, name, folder) in targets {
        let server = server.clone();
        apart("project-send", move || {
            if server.project_session(&session).is_none() {
                if let Err(why) =
                    server.start_project_session(&session, &name, Path::new(&folder), None)
                {
                    eprintln!("project session {session}: could not start it again: {why}");
                    if server.projects.inner.lock().unwrap().is_thread(&session) {
                        runs::failed_start(&server, &session, &why);
                    }
                }
                return;
            }
            runs::send(&server, &session, true)
        });
    }
    remote::resume(server);
    guests::resume(server);
    pulls::watch(server);
}
