//! The home's side of threads on other machines (`docs/projects.md`,
//! "Other machines"). A thread whose machine isn't this one is a guest of
//! that machine's own server ([`super::guests`] there). The engine keeps one
//! relay connection to each machine that has open threads, reached as the
//! app and the hub reach it ([`crate::hub::connect`]: its `ssh` or the
//! tailnet, never a paired machine, whose key is the app's), tried again
//! waiting twice as long each time while threads are open there.
//!
//! Over it the engine follows that machine's journal for this home and
//! takes each entry in as if the guest's agent ran here: its runs, answers,
//! questions, a person's words and stops ([`apply`]). Each entry is taken
//! once: a thread keeps the last it took ([`Member::guest_entry`]), saved
//! with what it changed, and the home says what it has (`after`, saved in
//! `<state>/project-home.json` with the home's id). The guests' agents'
//! calls come the same way and are answered by the engine as any agent's.
//!
//! [`Member::guest_entry`]: super::store::Member::guest_entry

use std::collections::{BTreeSet, HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, Weak, mpsc};
use std::time::{Duration, Instant};

use pi_rpc::UiRequest;
use pi_rpc::remote::Connection;
use pi_rpc::remote::relay::project_guests::{
    GuestAct, GuestCall, GuestDelivery, GuestEvent, GuestRequest, parse_answer,
    parse_guest_following, supports_project_guests,
};
use pi_rpc::remote::relay::projects::MachineView;
use serde_json::{Value, json};

use super::store::Saved;
use super::{MACHINE, apart, calls, engine, runs, worktrees};
use crate::host::Server;
use crate::hub::{self, FIRST_RETRY, LAST_RETRY, Target};

/// How long the other machine has to answer a request.
const ANSWER_DEADLINE: Duration = Duration::from_secs(60);

/// How long starting a thread there waits for the link.
const READY_WAIT: Duration = Duration::from_secs(30);

/// How many of the last calls of guests keep their answer at least, so one
/// sent again over a new link is answered as it was.
const CALLS_KEPT: usize = 64;

/// How long each keeps it at least, in ms: longer than an agent waits for a
/// call (590 s), so no copy of one comes after it was let go.
const CALL_LIFE: i64 = 20 * 60 * 1000;

/// What a machine answers about a thread it doesn't run.
const NO_GUEST: &str = "there is no such guest";

/// The answer to a call the home began before its server restarted.
pub const RESTARTED: &str = "projects: the home's server restarted while it handled this call, so it may have taken effect. Check before you ask again.";

/// The answer to a call the home failed in the middle of.
const FAILED: &str = "projects: the home failed while it handled this call, so it may have taken effect. Check before you ask again.";

/// What follows when a machine was asked and didn't answer.
const MAYBE_DONE: &str =
    "it was asked before that, so this may have taken effect: check before you try again";

/// Why a machine whose server lacks guests is refused.
pub const TOO_OLD: &str =
    "that machine's gentle-shell-server is too old to run threads of projects; update it there";

/// How a link stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    Connecting,
    Up,
    Down,
    /// Its server can't run guests.
    Refused,
}

impl State {
    fn word(self) -> &'static str {
        match self {
            State::Connecting => "connecting",
            State::Up => "connected",
            State::Down | State::Refused => "down",
        }
    }
}

/// How each link stands, by machine.
pub type Statuses = HashMap<String, (State, Option<String>)>;

/// One machine the engine keeps connected.
pub(crate) struct Link {
    machine: String,
    target: Target,
    status: Mutex<(State, Option<String>)>,
    /// While connected; dropping it closes the connection.
    connection: Mutex<Option<Connection>>,
    pending: Mutex<HashMap<String, mpsc::Sender<Value>>>,
    /// Dropped to stop it; told to try again at once.
    wake: Mutex<Option<mpsc::Sender<()>>>,
    stopped: AtomicBool,
    /// Deliveries sent over the connection now up.
    sent: Mutex<HashSet<String>>,
    /// The model each thread's guest was last told to go on with.
    models: Mutex<HashMap<String, String>>,
    counter: AtomicU64,
    /// When it was made: kept a while before any thread needs it, for the
    /// one about to start there.
    since: Instant,
}

impl Link {
    fn next(&self, what: &str) -> String {
        format!(
            "{what}-{}",
            self.counter.fetch_add(1, Ordering::Relaxed) + 1
        )
    }

    fn set(&self, state: State, error: Option<String>) {
        *self.status.lock().unwrap() = (state, error);
    }

    fn state(&self) -> (State, Option<String>) {
        self.status.lock().unwrap().clone()
    }

    /// Send `message` (with an `id`) and wait for its answer.
    fn ask(&self, message: &Value) -> Result<Value, String> {
        let id = message["id"].as_str().unwrap_or_default().to_string();
        let (answer, answered) = mpsc::channel();
        self.pending.lock().unwrap().insert(id.clone(), answer);
        let sent = self
            .connection
            .lock()
            .unwrap()
            .as_ref()
            .is_some_and(|connection| connection.send(message).is_ok());
        let reply = if sent {
            answered.recv_timeout(ANSWER_DEADLINE).ok()
        } else {
            None
        };
        self.pending.lock().unwrap().remove(&id);
        match reply {
            Some(reply) if reply["type"] == "error" => Err(reply["message"]
                .as_str()
                .unwrap_or("the other machine refused")
                .to_string()),
            Some(reply) => Ok(reply),
            None => {
                let why = (self.state().1).unwrap_or_else(|| {
                    let up = self.connection.lock().unwrap().is_some();
                    if up {
                        "it didn't answer in time"
                    } else {
                        "its link went down"
                    }
                    .into()
                });
                Err(if sent {
                    format!("{why}; {MAYBE_DONE}")
                } else {
                    why
                })
            }
        }
    }

    /// Send `message`, answered by nobody.
    fn tell(&self, message: &Value) {
        if let Some(connection) = self.connection.lock().unwrap().as_ref() {
            let _ = connection.send(message);
        }
    }
}

/// What a thread's machine is told once it can be reached.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Waits {
    /// Its run stops.
    Stop,
    /// It left that machine: its agent there ends.
    Close,
}

/// The home's id, what it took of each machine's journal, the ids of the
/// guests' calls it began to decide and when, and what waits for a machine
/// (by machine and thread).
#[derive(Default)]
struct HomeFile {
    id: Option<String>,
    after: HashMap<String, u64>,
    calls: Vec<(String, i64)>,
    waits: BTreeSet<(Waits, String, String)>,
}

/// A guest's call, begun `at`, with its answer; none while it is decided.
struct Call {
    id: String,
    at: i64,
    answer: Option<Value>,
}

/// Lets go of the oldest answered calls no copy can come of any more.
fn let_go(calls: &mut VecDeque<Call>, now: i64) {
    while calls.len() > CALLS_KEPT
        && let Some(at) =
            (calls.iter()).position(|one| one.answer.is_some() && now - one.at > CALL_LIFE)
    {
        calls.remove(at);
    }
}

/// The links of this home.
pub(crate) struct Links {
    state: PathBuf,
    home: Mutex<HomeFile>,
    links: Mutex<HashMap<String, Arc<Link>>>,
    /// Guests' calls. Their ids are saved in the home's file before they are
    /// decided.
    answered: Mutex<VecDeque<Call>>,
}

/// A guest's call being decided: one that ends without an answer, as by a
/// panic, may have taken effect, and a copy sent again is told so.
struct Deciding<'a>(&'a Links, &'a str);

impl Drop for Deciding<'_> {
    fn drop(&mut self) {
        if let Ok(mut answered) = self.0.answered.lock()
            && let Some(one) = answered.iter_mut().find(|one| one.id == self.1)
        {
            (one.answer).get_or_insert_with(|| json!({"ok": false, "error": FAILED}));
        }
    }
}

/// How what waits is called in the home's file.
const WAITS: [(Waits, &str); 2] = [(Waits::Stop, "stops"), (Waits::Close, "closes")];

fn home_file(state: &Path) -> PathBuf {
    state.join("project-home.json")
}

impl Links {
    pub fn load(state: &Path) -> Self {
        let path = home_file(state);
        let read = match std::fs::read_to_string(&path) {
            Ok(text) => serde_json::from_str::<Value>(&text).map_err(|why| why.to_string()),
            Err(why) if why.kind() == std::io::ErrorKind::NotFound => Ok(Value::Null),
            Err(why) => Err(why.to_string()),
        };
        let saved = read.unwrap_or_else(|why| {
            // Moved aside, so nothing saved later writes over it.
            let aside = path.with_extension(format!("json.unreadable-{}", crate::saved::new_id()));
            let _ = std::fs::rename(&path, &aside);
            eprintln!(
                "projects: {} can't be read, kept as {}: {why}",
                path.display(),
                aside.display()
            );
            Value::Null
        });
        let id = saved["home"]
            .as_str()
            .filter(|id| pi_rpc::remote::relay::saved_id(id))
            .map(str::to_string);
        let after = saved["after"]
            .as_object()
            .into_iter()
            .flatten()
            .filter_map(|(machine, after)| Some((machine.clone(), after.as_u64()?)))
            .collect();
        let calls: Vec<(String, i64)> =
            serde_json::from_value(saved["calls"].clone()).unwrap_or_default();
        let mut waits = BTreeSet::new();
        for (what, key) in WAITS {
            let saved: Vec<(String, String)> =
                serde_json::from_value(saved[key].clone()).unwrap_or_default();
            waits.extend(saved.into_iter().map(|(at, thread)| (what, at, thread)));
        }
        // Begun by the server before this one: never decided again.
        let answered = calls
            .iter()
            .map(|(id, at)| Call {
                id: id.clone(),
                at: *at,
                answer: Some(json!({"ok": false, "error": RESTARTED})),
            })
            .collect();
        let home = HomeFile {
            id,
            after,
            calls,
            waits,
        };
        Self {
            state: state.to_path_buf(),
            home: Mutex::new(home),
            links: Mutex::default(),
            answered: Mutex::new(answered),
        }
    }

    /// What waits for `machine`: the threads to stop, or to end, there.
    fn waiting(&self, what: Waits, machine: &str) -> Vec<String> {
        (self.home.lock().unwrap().waits.iter())
            .filter(|(one, at, _)| *one == what && at == machine)
            .map(|(.., thread)| thread.clone())
            .collect()
    }

    /// The machines that agents of threads that left are to end on.
    fn closing(&self) -> HashSet<String> {
        (self.home.lock().unwrap().waits.iter())
            .filter(|(what, ..)| *what == Waits::Close)
            .map(|(_, machine, _)| machine.clone())
            .collect()
    }

    /// Keeps that `what` of `thread` waits for `machine`, or (not `on`) that
    /// it no longer does: saved, so a restart of this server keeps it too.
    fn wait(&self, what: Waits, machine: &str, thread: &str, on: bool) {
        let mut home = self.home.lock().unwrap();
        let one = (what, machine.to_string(), thread.to_string());
        let changed = if on {
            home.waits.insert(one)
        } else {
            home.waits.remove(&one)
        };
        if changed {
            let _ = self.save(&home);
        }
    }

    fn save(&self, home: &HomeFile) -> Result<(), String> {
        let mut saved = json!({"home": home.id, "after": home.after, "calls": home.calls});
        for (what, key) in WAITS {
            let waits = (home.waits.iter()).filter(|(one, ..)| *one == what);
            saved[key] = waits.map(|(_, at, thread)| json!([at, thread])).collect();
        }
        let text = saved.to_string();
        let path = home_file(&self.state);
        crate::saved::write_private(&path, &text)
            .and_then(|()| crate::saved::sync_parent(&path))
            .map_err(|error| {
                let why = format!("could not save {}: {error:#}", path.display());
                eprintln!("projects: {why}");
                why
            })
    }

    /// This home's id, made and saved the first time.
    fn home(&self) -> String {
        let mut home = self.home.lock().unwrap();
        if let Some(id) = &home.id {
            return id.clone();
        }
        let id = crate::saved::new_id();
        home.id = Some(id.clone());
        let _ = self.save(&home);
        id
    }

    fn after(&self, machine: &str) -> u64 {
        self.home
            .lock()
            .unwrap()
            .after
            .get(machine)
            .copied()
            .unwrap_or(0)
    }

    fn took(&self, machine: &str, entry: u64) {
        let mut home = self.home.lock().unwrap();
        let after = home.after.entry(machine.to_string()).or_default();
        if entry > *after {
            *after = entry;
            let _ = self.save(&home);
        }
    }

    /// How each link stands now.
    pub fn statuses(&self) -> Statuses {
        self.links
            .lock()
            .unwrap()
            .iter()
            .map(|(machine, link)| (machine.clone(), link.state()))
            .collect()
    }
}

/// Why `machine` can't be reached now, when a link to it is down.
pub fn offline(statuses: &Statuses, machine: &str) -> Option<String> {
    match statuses.get(machine) {
        Some((State::Down | State::Refused, error)) => {
            Some(error.clone().unwrap_or_else(|| "its link is down".into()))
        }
        _ => None,
    }
}

/// The other machines of `project`, ticked or with threads, and their links.
pub fn machines_view(statuses: &Statuses, project: &Saved) -> Vec<MachineView> {
    let mut machines: Vec<(String, String)> = Vec::new();
    let places = project
        .record
        .places
        .iter()
        .map(|place| (place.machine.clone(), place.name.clone()));
    let threads = project
        .threads
        .iter()
        .map(|thread| (thread.machine.clone(), thread.machine.clone()));
    for (machine, name) in places.chain(threads) {
        if machine != MACHINE && machines.iter().all(|(one, _)| *one != machine) {
            machines.push((machine, name));
        }
    }
    machines
        .into_iter()
        .map(|(machine, name)| {
            let (state, error) = statuses
                .get(&machine)
                .cloned()
                .unwrap_or((State::Down, None));
            MachineView {
                link: if statuses.contains_key(&machine) {
                    state.word().into()
                } else {
                    "idle".into()
                },
                machine,
                name,
                error,
            }
        })
        .collect()
}

/// How to reach `machine`: by the host's list when it has it, else by its id,
/// which is its address.
fn target(server: &Server, machine: &str) -> Option<Target> {
    server
        .listed_machines()
        .iter()
        .find(|entry| entry["fingerprint"] == machine)
        .and_then(Target::of)
        .or_else(|| Target::of_machine(machine))
}

/// What `machine` is called in `server`'s projects, for what a person reads.
fn name_of(server: &Server, machine: &str) -> String {
    let inner = server.projects.inner.lock().unwrap();
    inner
        .projects
        .iter()
        .flat_map(|project| &project.record.places)
        .find(|place| place.machine == machine)
        .map(|place| place.name.clone())
        .unwrap_or_else(|| machine.to_string())
}

/// Whether threads are open on `machine`, or something waits for one there.
fn wanted(server: &Server, machine: &str) -> bool {
    let inner = server.projects.inner.lock().unwrap();
    inner.projects.iter().any(|project| {
        project.threads.iter().any(|thread| {
            thread.machine == machine
                && (!thread.archived
                    || thread.run == super::store::Run::Busy
                    || project
                        .deliveries
                        .iter()
                        .any(|one| one.to == thread.session))
        })
    })
}

/// Tell the clients of each project with a thread on `machine`.
fn notify(server: &Arc<Server>, machine: &str) {
    let ids: Vec<String> = {
        let inner = server.projects.inner.lock().unwrap();
        inner
            .projects
            .iter()
            .filter(|project| project.threads.iter().any(|one| one.machine == machine))
            .map(|project| project.id.clone())
            .collect()
    };
    for id in ids {
        engine::changed(server, &id);
    }
}

/// The link to `machine`, started when there is none, and woken to try
/// again at once when it is down.
pub fn link(server: &Arc<Server>, machine: &str) -> Result<Arc<Link>, String> {
    let links = &server.projects.remote;
    let mut all = links.links.lock().unwrap();
    if let Some(link) = all.get(machine)
        && !link.stopped.load(Ordering::SeqCst)
    {
        // Down: it tries again at once.
        if matches!(link.state().0, State::Down | State::Refused)
            && let Some(wake) = link.wake.lock().unwrap().as_ref()
        {
            let _ = wake.send(());
        }
        return Ok(link.clone());
    }
    let target = target(server, machine).ok_or_else(|| {
        format!("projects: threads run only on this machine and on machines reached over SSH or the tailnet, and {machine} is neither")
    })?;
    let (wake, woken) = mpsc::channel();
    let link = Arc::new(Link {
        machine: machine.to_string(),
        target,
        status: Mutex::new((State::Connecting, None)),
        connection: Mutex::default(),
        pending: Mutex::default(),
        wake: Mutex::new(Some(wake)),
        stopped: AtomicBool::new(false),
        sent: Mutex::default(),
        models: Mutex::default(),
        counter: AtomicU64::new(0),
        since: Instant::now(),
    });
    all.insert(machine.to_string(), link.clone());
    drop(all);
    let (weak, kept) = (Arc::downgrade(server), link.clone());
    apart("project-link", move || keep(&weak, &kept, &woken));
    Ok(link)
}

/// The link to `machine`, once it is up: within [`READY_WAIT`], or why not.
pub fn ready(server: &Arc<Server>, machine: &str) -> Result<Arc<Link>, String> {
    let link = link(server, machine)?;
    let deadline = Instant::now() + READY_WAIT;
    loop {
        match link.state() {
            (State::Up, _) => return Ok(link),
            (State::Refused, error) => {
                return Err(format!(
                    "projects: {} can't run threads: {}",
                    name_of(server, machine),
                    error.unwrap_or_else(|| TOO_OLD.into())
                ));
            }
            (_, error) if Instant::now() >= deadline => {
                return Err(format!(
                    "projects: {} can't be reached now: {}",
                    name_of(server, machine),
                    error.unwrap_or_else(|| "it didn't answer".into())
                ));
            }
            _ => std::thread::sleep(Duration::from_millis(50)),
        }
    }
}

/// The link to the machine of thread `session`, up now; none for a thread of
/// this machine.
fn link_of(server: &Arc<Server>, session: &str) -> Option<Result<Arc<Link>, String>> {
    let machine = machine_of(server, session)?;
    Some(link(server, &machine).and_then(|link| match link.state() {
        (State::Up, _) => Ok(link),
        (_, error) => Err(format!(
            "projects: {} can't be reached now: {}",
            name_of(server, &machine),
            error.unwrap_or_else(|| "its link is down".into())
        )),
    }))
}

/// The other machine thread `session` runs on; none for this one's.
pub fn machine_of(server: &Server, session: &str) -> Option<String> {
    let inner = server.projects.inner.lock().unwrap();
    let at = inner.of(session)?;
    let member = inner.projects[at].member(session)?;
    member.is_remote().then(|| member.machine.clone())
}

/// Starts thread `session`'s guest on its machine, or finds the one it has,
/// and sends it what waits for it.
pub fn start_guest(server: &Arc<Server>, session: &str) -> Result<(), String> {
    let (machine, name, folder, model, effort, main_file) = {
        let inner = server.projects.inner.lock().unwrap();
        let at = inner.of(session).ok_or(calls::NOT_OURS)?;
        let member = inner.projects[at].member(session).ok_or(calls::NOT_OURS)?;
        (
            member.machine.clone(),
            member.name.clone(),
            member.folder.clone(),
            member.model.clone(),
            member.effort.clone(),
            inner.projects[at].orchestrator.file.clone(),
        )
    };
    // The thread's own model, else the one its orchestrator runs with: that
    // machine takes it when it has it, else runs with its own default.
    let (main_model, main_effort) = if model.is_none() || effort.is_none() {
        model_and_effort_in(main_file.as_deref())
    } else {
        (None, None)
    };
    let model = model.or(main_model);
    let effort = effort.or(main_effort);
    let link = ready(server, &machine)?;
    let mode = server
        .projects
        .orchestrator_of(session)
        .and_then(|main| server.permission_mode(&main));
    let request = GuestRequest::Start {
        id: link.next("start"),
        home: server.projects.remote.home(),
        thread: session.to_string(),
        name,
        folder: Some(folder).filter(|folder| !folder.is_empty()),
        model,
        effort,
        mode,
    };
    let started = link.ask(&request.to_json())?;
    if let Some(folder) = started["folder"].as_str() {
        let id = {
            let mut inner = server.projects.inner.lock().unwrap();
            let at = inner.of(session).ok_or(calls::NOT_OURS)?;
            let member = inner.projects[at].member_mut(session).expect("a member");
            if member.folder == folder {
                None
            } else {
                member.folder = folder.to_string();
                Some(inner.touch(at, true).0)
            }
        };
        if let Some(id) = id {
            engine::save_later(server, &id);
        }
    }
    send(server, session);
    Ok(())
}

/// The model the conversation in `file` last ran with, as `provider/id`,
/// and the thinking effort it has now: what a new thread takes from its
/// orchestrator. One reading, from the end, and only lines that may be such
/// an entry are parsed: a long conversation is mostly tool results.
pub fn model_and_effort_in(file: Option<&str>) -> (Option<String>, Option<String>) {
    let Some(text) = file.and_then(|file| std::fs::read_to_string(file).ok()) else {
        return (None, None);
    };
    let (mut model, mut effort) = (None, None);
    for line in text.lines().rev() {
        if model.is_some() && effort.is_some() {
            break;
        }
        let maybe_model =
            model.is_none() && (line.contains("model_change") || line.contains("assistant"));
        let maybe_effort = effort.is_none() && line.contains("thinking_level_change");
        if !maybe_model && !maybe_effort {
            continue;
        }
        let Ok(entry) = serde_json::from_str::<Value>(line) else {
            continue;
        };
        if maybe_model {
            model = model_of(&entry);
        }
        if maybe_effort && entry["type"] == "thinking_level_change" {
            effort = entry["thinkingLevel"].as_str().map(str::to_string);
        }
    }
    (model, effort)
}

/// The model entry `entry` of a conversation says, as `provider/id`.
fn model_of(entry: &Value) -> Option<String> {
    let (provider, id) = if entry["type"] == "model_change" {
        (entry["provider"].as_str()?, entry["modelId"].as_str()?)
    } else if entry["message"]["role"] == "assistant" {
        (
            entry["message"]["provider"].as_str()?,
            entry["message"]["model"].as_str()?,
        )
    } else {
        return None;
    };
    Some(format!("{provider}/{id}"))
}

/// How long an agent has to change its model.
const MODEL_WAIT: Duration = Duration::from_secs(15);

/// Gives an agent `model` (`provider/id`) and `effort` to go on with. Waits
/// for the model: the agent takes other commands while it changes it, and the
/// change ends with that model's own default effort.
pub fn give(process: &pi_rpc::PiProcess, model: Option<&str>, effort: Option<&str>) {
    if let Some((provider, id)) = model.and_then(|model| model.split_once('/')) {
        let set = json!({"type": "set_model", "provider": provider, "modelId": id});
        if let Err(why) = process.request_blocking(set, MODEL_WAIT) {
            eprintln!("project agent: keeps its model, not {provider}/{id}: {why}");
        }
    }
    if let Some(level) = effort {
        let _ = process.relay(json!({"type": "set_thinking_level", "level": level}));
    }
}

/// Does `act` to thread `session` on its machine.
pub fn act(server: &Arc<Server>, session: &str, act: GuestAct) -> Result<(), String> {
    let link = match link_of(server, session) {
        Some(link) => link?,
        None => return Err("projects: that thread runs on this machine".into()),
    };
    act_over(&link, session, act)
}

/// Does `act` to thread `session` over `link`, whatever its state.
fn act_over(link: &Link, session: &str, act: GuestAct) -> Result<(), String> {
    let request = GuestRequest::Do {
        id: link.next("do"),
        thread: session.to_string(),
        act,
    };
    link.ask(&request.to_json()).map(drop)
}

/// Sends thread `session`'s guest what waits for it, in order, over a link
/// that is up; the rest goes once it is. The caller holds its sending lock.
pub fn send(server: &Arc<Server>, session: &str) {
    let Some(Ok(link)) = link_of(server, session) else {
        return;
    };
    let (pending, model) = {
        let inner = server.projects.inner.lock().unwrap();
        let Some(at) = inner.of(session) else {
            return;
        };
        let sent = link.sent.lock().unwrap();
        let pending: Vec<GuestDelivery> = inner.projects[at]
            .deliveries
            .iter()
            .filter(|one| one.to == session && !sent.contains(&one.id))
            .filter_map(|one| serde_json::from_value(one.to_prompt()).ok())
            .collect();
        let model = inner.projects[at]
            .member(session)
            .and_then(|one| one.model.clone());
        (pending, model)
    };
    // A model named since it was last told, as while the link was down: it
    // goes first, once. That machine keeps a choice made there since.
    if let Some(model) = model
        && link.models.lock().unwrap().get(session) != Some(&model)
    {
        let request = GuestRequest::Do {
            id: link.next("do"),
            thread: session.to_string(),
            act: GuestAct::SetModel {
                model: model.clone(),
            },
        };
        match link.ask(&request.to_json()) {
            Ok(_) => drop(link.models.lock().unwrap().insert(session.into(), model)),
            Err(why) => eprintln!("project thread {session}: could not give it {model}: {why}"),
        }
    }
    for delivery in pending {
        let id = delivery.id.clone();
        let request = GuestRequest::Do {
            id: link.next("deliver"),
            thread: session.to_string(),
            act: GuestAct::Deliver { delivery },
        };
        match link.ask(&request.to_json()) {
            Ok(_) => {
                link.sent.lock().unwrap().insert(id);
            }
            Err(why) if why == NO_GUEST => {
                // That machine lost it: it starts there again.
                eprintln!("project thread {session}: its machine lost it, it starts again");
                let (server, session) = (server.clone(), session.to_string());
                apart("project-guest-start", move || {
                    if let Err(why) = start_guest(&server, &session) {
                        runs::failed_start(&server, &session, &why);
                    }
                });
                return;
            }
            Err(why) => {
                eprintln!("project thread {session}: could not send it {id}: {why}");
                return;
            }
        }
    }
}

/// After the server started: each machine with open threads is connected.
pub fn resume(server: &Arc<Server>) {
    let machines: HashSet<String> = {
        let inner = server.projects.inner.lock().unwrap();
        inner
            .projects
            .iter()
            .flat_map(|project| &project.threads)
            .filter(|thread| thread.is_remote())
            .map(|thread| thread.machine.clone())
            .collect()
    };
    let closing = server.projects.remote.closing();
    let machines: HashSet<String> = machines.union(&closing).cloned().collect();
    for machine in machines {
        if (closing.contains(&machine) || wanted(server, &machine))
            && let Err(why) = link(server, &machine)
        {
            eprintln!("projects: {why}");
        }
    }
}

/// Keep `link` connected while it is wanted and the server runs.
fn keep(server: &Weak<Server>, link: &Arc<Link>, woken: &mpsc::Receiver<()>) {
    let mut delay = FIRST_RETRY;
    loop {
        let Some(strong) = server.upgrade() else {
            return;
        };
        let young = link.since.elapsed() < READY_WAIT * 2;
        let closing = strong.projects.remote.closing().contains(&link.machine);
        if link.stopped.load(Ordering::SeqCst)
            || !(young || closing || wanted(&strong, &link.machine))
        {
            link.stopped.store(true, Ordering::SeqCst);
            let mut links = strong.projects.remote.links.lock().unwrap();
            if links
                .get(&link.machine)
                .is_some_and(|one| Arc::ptr_eq(one, link))
            {
                links.remove(&link.machine);
            }
            drop(links);
            notify(&strong, &link.machine);
            return;
        }
        drop(strong);
        link.set(State::Connecting, link.state().1);
        match hub::connect(&link.target) {
            Ok((connection, hello)) if !supports_project_guests(&hello) => {
                drop(connection);
                let version = hello["server"].as_str().unwrap_or("an older version");
                link.set(
                    State::Refused,
                    Some(format!("{TOO_OLD} (it runs {version})")),
                );
            }
            Ok((connection, _)) => {
                let incoming = connection.incoming();
                link.sent.lock().unwrap().clear();
                *link.connection.lock().unwrap() = Some(connection);
                let (weak, up) = (server.clone(), link.clone());
                apart("project-link-up", move || {
                    if let Some(server) = weak.upgrade() {
                        came_up(&server, &up);
                    }
                });
                let since = Instant::now();
                while let Ok(message) = incoming.recv_blocking() {
                    let Some(server) = server.upgrade() else {
                        return;
                    };
                    heard(&server, link, &message);
                }
                link.connection.lock().unwrap().take();
                link.pending.lock().unwrap().clear();
                link.set(State::Down, Some("its link went down".into()));
                if since.elapsed() >= LAST_RETRY {
                    delay = FIRST_RETRY;
                }
            }
            Err(error) => {
                eprintln!("projects: could not reach {}: {error:#}", link.machine);
                link.set(State::Down, Some(format!("{error:#}")));
            }
        }
        if let Some(server) = server.upgrade() {
            notify(&server, &link.machine);
        }
        if matches!(
            woken.recv_timeout(delay),
            Err(mpsc::RecvTimeoutError::Disconnected)
        ) {
            return;
        }
        delay = (delay * 2).min(LAST_RETRY);
    }
}

/// `link` connected: it follows the journal from what the home has, learns
/// how the guests stand, and sends what waits for them.
fn came_up(server: &Arc<Server>, link: &Arc<Link>) {
    // What the home has, with what a thread there took and saved before the
    // home's own file said so: that machine numbers on past it.
    let after = {
        let inner = server.projects.inner.lock().unwrap();
        inner
            .projects
            .iter()
            .flat_map(|project| &project.threads)
            .filter(|thread| thread.machine == link.machine)
            .map(|thread| thread.guest_entry)
            .fold(server.projects.remote.after(&link.machine), u64::max)
    };
    let follow = GuestRequest::Follow {
        id: link.next("follow"),
        home: server.projects.remote.home(),
        after,
    };
    if let Err(why) = link.ask(&follow.to_json()) {
        eprintln!("projects: {} refused to be followed: {why}", link.machine);
        link.set(State::Down, Some(why));
        link.connection.lock().unwrap().take();
        return;
    }
    // Before anything is sent: stops, and agents of threads that left.
    tell_waiting(server, link);
    {
        // Not once the connection went again meanwhile.
        let connection = link.connection.lock().unwrap();
        if connection.is_none() {
            return;
        }
        link.set(State::Up, None);
    }
    tell_waiting(server, link);
    notify(server, &link.machine);
    let sessions: Vec<String> = {
        let inner = server.projects.inner.lock().unwrap();
        inner
            .projects
            .iter()
            .flat_map(|project| &project.threads)
            .filter(|thread| thread.machine == link.machine)
            .map(|thread| thread.session.clone())
            .collect()
    };
    for session in sessions {
        runs::send(server, &session, false);
    }
}

/// Tells `link`'s machine the stops and ends that waited for it; one that
/// fails waits for the next link.
fn tell_waiting(server: &Arc<Server>, link: &Link) {
    let remote = &server.projects.remote;
    for (what, _) in WAITS {
        for thread in remote.waiting(what, &link.machine) {
            let act = match what {
                Waits::Stop => GuestAct::Stop,
                // It came back to that machine meanwhile.
                Waits::Close if machine_of(server, &thread).as_ref() == Some(&link.machine) => {
                    remote.wait(what, &link.machine, &thread, false);
                    continue;
                }
                Waits::Close => GuestAct::Close,
            };
            match act_over(link, &thread, act) {
                Err(why) if why != NO_GUEST => {
                    eprintln!("project thread {thread}: {what:?} waits for its machine: {why}");
                }
                _ => remote.wait(what, &link.machine, &thread, false),
            }
        }
    }
}

/// How `link`'s guests stood when it was followed. The journal's entries up
/// to then came before it, so it is taken in their order: questions as they
/// are there, and a stop of a run that ended dropped.
fn followed(server: &Arc<Server>, link: &Link, following: &Value) {
    let Some(guests) = parse_guest_following(following) else {
        return;
    };
    let mut idle = Vec::new();
    {
        let mut inner = server.projects.inner.lock().unwrap();
        for guest in guests {
            let Some(at) = inner.of(&guest.thread) else {
                continue;
            };
            let ours = inner.projects[at]
                .member(&guest.thread)
                .is_some_and(|member| member.machine == link.machine);
            if ours {
                if !guest.busy {
                    idle.push(guest.thread.clone());
                }
                inner.live.entry(guest.thread).or_default().questions = guest.questions;
            }
        }
    }
    for thread in idle {
        (server.projects.remote).wait(Waits::Stop, &link.machine, &thread, false);
    }
}

/// `message` from `link`'s machine: an answer, a journal entry or a call.
fn heard(server: &Arc<Server>, link: &Arc<Link>, message: &Value) {
    if let Some(event) = GuestEvent::parse(message) {
        apply(server, link, &event);
        return;
    }
    if let Some(call) = GuestCall::parse(message) {
        let (server, link) = (server.clone(), link.clone());
        apart("project-guest-call", move || {
            answer_call(&server, &link, &call)
        });
        return;
    }
    if let Some(id) = message["id"].as_str()
        && let Some(waiter) = link.pending.lock().unwrap().remove(id)
    {
        followed(server, link, message);
        let _ = waiter.send(message.clone());
    }
}

/// Answers a guest's call as the engine answers any agent's: only for a
/// thread that runs on that machine. Its id is saved before it is decided,
/// so a copy sent again decides nothing: over a new link meanwhile, the
/// answer goes over the link up when it is decided, or to a copy sent
/// later; after a restart of this server, the copy is told it may have
/// taken effect ([`RESTARTED`]). A call whose id can't be saved is refused.
fn answer_call(server: &Arc<Server>, link: &Link, call: &GuestCall) {
    let links = &server.projects.remote;
    let kept = {
        let mut answered = links.answered.lock().unwrap();
        match answered.iter().find(|one| one.id == call.call) {
            Some(Call { answer: None, .. }) => return,
            Some(Call { answer, .. }) => answer.clone(),
            None => {
                answered.push_back(Call {
                    id: call.call.clone(),
                    at: super::now(),
                    answer: None,
                });
                let mut home = links.home.lock().unwrap();
                home.calls = (answered.iter().map(|one| (one.id.clone(), one.at))).collect();
                links.save(&home).err().map(|why| {
                    answered.pop_back();
                    home.calls.pop();
                    json!({"ok": false,
                        "error": format!("projects: the home could not keep this call, so it did nothing: {why}")})
                })
            }
        }
    };
    let value = match kept {
        Some(value) => value,
        None => {
            let _deciding = Deciding(links, &call.call);
            let ours = machine_of(server, &call.thread).as_deref() == Some(link.machine.as_str());
            let value = if ours {
                calls::confirm_news(server, &call.thread);
                calls::decide(server, &call.thread, &call.op, &call.args)
            } else {
                json!({"ok": false, "error": calls::NOT_OURS})
            };
            let mut answered = links.answered.lock().unwrap();
            if let Some(one) = answered.iter_mut().find(|one| one.id == call.call) {
                one.answer = Some(value.clone());
            }
            let_go(&mut answered, super::now());
            value
        }
    };
    let answer = GuestRequest::Answer {
        call: call.call.clone(),
        ok: value["ok"] == true,
        result: value.get("result").cloned(),
        error: value["error"].as_str().map(str::to_string),
    };
    link.tell(&answer.to_json());
}

/// Takes in entry `event` of `link`'s journal, once: it is saved with what it
/// changed before the machine is told the home has it.
fn apply(server: &Arc<Server>, link: &Arc<Link>, event: &GuestEvent) {
    let thread = event.thread.as_str();
    let project = {
        let mut inner = server.projects.inner.lock().unwrap();
        let found = inner.of(thread).filter(|at| {
            inner.projects[*at]
                .member(thread)
                .is_some_and(|member| member.machine == link.machine)
        });
        match found {
            Some(at) => {
                let member = inner.projects[at].member_mut(thread).expect("a member");
                if event.entry <= member.guest_entry {
                    None
                } else {
                    member.guest_entry = event.entry;
                    Some(inner.touch(at, false).0)
                }
            }
            None => None,
        }
    };
    if let Some(id) = &project {
        take(server, link, thread, &event.event);
        let saved = server.projects.persist(id);
        engine::save_later(server, id);
        if !saved {
            // It is sent again should this server restart before it is saved.
            return;
        }
    }
    server.projects.remote.took(&link.machine, event.entry);
    let ack = GuestRequest::Follow {
        id: link.next("ack"),
        home: server.projects.remote.home(),
        after: event.entry,
    };
    link.tell(&ack.to_json());
}

/// What entry `event` of guest `thread` means here.
fn take(server: &Arc<Server>, link: &Link, thread: &str, event: &Value) {
    let projects = &server.projects;
    match event["type"].as_str() {
        Some(
            "agent_start"
            | "turn_start"
            | "message_end"
            | "agent_settled"
            | "extension_ui_response",
        ) => {
            // The run a waiting stop was for ended.
            if event["type"] == "agent_settled" {
                (server.projects.remote).wait(Waits::Stop, &link.machine, thread, false);
            }
            runs::heard_event(server, thread, event);
        }
        Some("dialog") => match serde_json::from_value::<UiRequest>(event["request"].clone()) {
            Ok(request) => runs::heard_dialog(projects, thread, &request),
            Err(error) => {
                eprintln!("project thread {thread}: a question that can't be read: {error}")
            }
        },
        Some("wrote") => runs::client_wrote(projects, thread, &event["command"]),
        Some("answered") => {
            let dialog = event["dialog"].as_str().unwrap_or_default();
            match &event["answer"] {
                Value::Null => runs::answered(projects, thread, dialog, None),
                answer => {
                    if let Ok(answer) = parse_answer(answer) {
                        runs::answered(projects, thread, dialog, Some(&answer));
                    }
                }
            }
        }
        Some("ended") => {
            (server.projects.remote).wait(Waits::Stop, &link.machine, thread, false);
            let why = event["why"].as_str().unwrap_or("it stopped");
            runs::agent_ended(server, thread, why);
        }
        Some("delivered") => {
            if let Some(id) = event["id"].as_str() {
                link.sent.lock().unwrap().remove(id);
                runs::delivered(server, thread, id);
            }
        }
        Some("worktree") => {
            if let Some(folder) = event["folder"].as_str() {
                worktrees::move_to(server, thread, folder);
            }
        }
        Some("cut") => {
            (server.projects.remote).wait(Waits::Stop, &link.machine, thread, false);
            runs::guest_cut(server, thread, event);
        }
        Some("unstartable") => {
            let machine = link.machine.clone();
            let why = format!(
                "{} has no model to run it with: sign in to a provider there, or give the thread a model that machine has.",
                name_of(server, &machine)
            );
            runs::failed_start(server, thread, &why);
        }
        _ => {}
    }
}

/// Ends thread `session`'s agent on `machine`, which it leaves.
pub fn close_on(server: &Arc<Server>, machine: &str, session: &str) {
    // Once the link is up, now or later.
    (server.projects.remote).wait(Waits::Close, machine, session, true);
    match link(server, machine) {
        Ok(link) if link.state().0 == State::Up => tell_waiting(server, &link),
        Ok(_) => {}
        Err(why) => eprintln!("project thread {session}: could not end it on {machine}: {why}"),
    }
}

/// Stops thread `session`'s run, wherever it runs. One that can't be reached
/// stops once its link is up, unless that run ended meanwhile.
pub fn abort(server: &Arc<Server>, session: &str) {
    let Some(machine) = machine_of(server, session) else {
        return server.abort_project_session(session);
    };
    // Kept first, so the end of that run lets go of it.
    (server.projects.remote).wait(Waits::Stop, &machine, session, true);
    match link(server, &machine) {
        Ok(link) if link.state().0 == State::Up => tell_waiting(server, &link),
        Ok(_) => {}
        Err(why) => eprintln!("project thread {session}: could not stop its run: {why}"),
    }
}

/// Thread `session` is called `name` now, wherever it runs.
pub fn rename(server: &Arc<Server>, session: &str, name: &str) {
    if machine_of(server, session).is_none() {
        return server.rename_project_session(session, name);
    }
    let act_of = GuestAct::Rename {
        name: name.to_string(),
    };
    if let Err(why) = act(server, session, act_of) {
        eprintln!("project thread {session}: renamed here only: {why}");
    }
}

/// Thread `session` goes on with `model` (`provider/id`), wherever it runs.
pub fn set_model(server: &Arc<Server>, session: &str, model: &str) {
    if machine_of(server, session).is_none() {
        if let Some((provider, id)) = model.split_once('/')
            && let Some(process) = server
                .project_session(session)
                .and_then(|look| look.process)
        {
            let _ =
                process.relay(json!({"type": "set_model", "provider": provider, "modelId": id}));
        }
        return;
    }
    // Named in its record already: it goes with what is sent to it, now or
    // when the link is back.
    runs::send(server, session, false);
}

/// Thread `session` starts again in `folder` of its machine.
pub fn move_folder(server: &Arc<Server>, session: &str, folder: &str) -> Result<(), String> {
    if machine_of(server, session).is_none() {
        return server.restart_project_session(session, Some(Path::new(folder)), None);
    }
    let act_of = GuestAct::Move {
        folder: folder.to_string(),
    };
    act(server, session, act_of)
}

/// Answers thread `session`'s question `dialog`, wherever it runs.
pub fn answer(
    server: &Arc<Server>,
    session: &str,
    dialog: &str,
    answer: pi_rpc::UiAnswer,
) -> Result<(), String> {
    if machine_of(server, session).is_none() {
        return server.answer_project_question(session, dialog, answer);
    }
    let act_of = GuestAct::Answer {
        dialog: dialog.to_string(),
        answer,
    };
    act(server, session, act_of)
}

/// Starts thread `session` (again), wherever it runs; a local one resumes
/// its conversation. What waits for it goes then.
pub fn start(server: &Arc<Server>, session: &str) -> Result<(), String> {
    if machine_of(server, session).is_some() {
        return start_guest(server, session);
    }
    let (name, folder) = {
        let inner = server.projects.inner.lock().unwrap();
        let at = inner.of(session).ok_or(calls::NOT_OURS)?;
        let member = inner.projects[at].member(session).ok_or(calls::NOT_OURS)?;
        (member.name.clone(), member.folder.clone())
    };
    server.start_project_session(session, &name, Path::new(&folder), None)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A conversation file of `lines`, in a folder of its own; removed when
    /// dropped.
    struct Conversation(std::path::PathBuf);

    impl Conversation {
        fn new(lines: &[Value]) -> Self {
            let dir = std::env::temp_dir().join(format!("gss-model-{}", crate::saved::new_id()));
            std::fs::create_dir_all(&dir).unwrap();
            let text: String = lines.iter().map(|line| format!("{line}\n")).collect();
            std::fs::write(dir.join("c.jsonl"), text).unwrap();
            Self(dir)
        }

        fn file(&self) -> String {
            self.0.join("c.jsonl").display().to_string()
        }
    }

    impl Drop for Conversation {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn assistant(provider: &str, model: &str) -> Value {
        json!({"type": "message", "message": {"role": "assistant", "provider": provider,
            "model": model, "content": [{"type": "text", "text": "ok"}]}})
    }

    /// What a new thread takes from its orchestrator: the last model it ran
    /// with and the effort it has, from one reading of its conversation.
    #[test]
    fn a_new_thread_takes_the_orchestrators_last_model_and_effort_from_one_reading() {
        // Words that only name an entry's type are no such entry.
        let said = json!({"type": "message", "message": {"role": "toolResult", "content": [{"type": "text",
            "text": "{\"type\":\"model_change\",\"provider\":\"x\",\"modelId\":\"y\"} thinking_level_change assistant"}]}});
        let conversation = Conversation::new(&[
            json!({"type": "thinking_level_change", "thinkingLevel": "high"}),
            assistant("anthropic", "opus"),
            json!({"type": "model_change", "provider": "openai", "modelId": "gpt"}),
            said.clone(),
        ]);
        assert_eq!(
            model_and_effort_in(Some(&conversation.file())),
            (Some("openai/gpt".into()), Some("high".into()))
        );
        let later = Conversation::new(&[
            json!({"type": "model_change", "provider": "openai", "modelId": "gpt"}),
            json!({"type": "thinking_level_change", "thinkingLevel": "low"}),
            assistant("anthropic", "opus"),
            said,
        ]);
        assert_eq!(
            model_and_effort_in(Some(&later.file())),
            (Some("anthropic/opus".into()), Some("low".into()))
        );
        assert_eq!(model_and_effort_in(None), (None, None));
        assert_eq!(model_and_effort_in(Some("/nowhere/c.jsonl")), (None, None));
    }

    #[test]
    fn a_call_is_let_go_only_when_no_copy_of_it_can_come() {
        let call = |n: i64, answer: Option<Value>| Call {
            id: n.to_string(),
            at: n,
            answer,
        };
        let mut calls: VecDeque<Call> = (0..100)
            .map(|n| call(n, (n != 0).then(|| json!({"ok": true}))))
            .collect();
        let_go(&mut calls, CALL_LIFE);
        assert_eq!(calls.len(), 100, "each may come again");
        let_go(&mut calls, CALL_LIFE + 20);
        let ids: Vec<&str> = calls.iter().map(|one| one.id.as_str()).collect();
        assert_eq!(ids.len(), 81);
        assert_eq!(ids[..2], ["0", "20"], "one still decided stays");
        let_go(&mut calls, CALL_LIFE * 2);
        assert_eq!(calls.len(), CALLS_KEPT);
    }

    #[test]
    fn a_home_s_file_that_cant_be_read_is_moved_aside_as_it_was() {
        let state = std::env::temp_dir().join(format!("gss-home-{}", crate::saved::new_id()));
        std::fs::create_dir_all(&state).unwrap();
        std::fs::write(home_file(&state), "{not json").unwrap();
        let links = Links::load(&state);
        links.home();
        let kept = (std::fs::read_dir(&state).unwrap().flatten())
            .filter(|entry| entry.file_name().to_string_lossy().contains("unreadable"))
            .map(|entry| std::fs::read_to_string(entry.path()).unwrap())
            .collect::<Vec<_>>();
        let _ = std::fs::remove_dir_all(&state);
        assert_eq!(kept, ["{not json"]);
    }
}
