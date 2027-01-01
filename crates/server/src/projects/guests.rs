//! Threads of another machine's projects that run here (`docs/projects.md`,
//! "Other machines"): **guests**. The project lives on its **home**, whose
//! engine decides everything; this server runs the guest's session with the
//! Projects extension it carries itself, passes its agent's calls to the
//! home, and keeps a **journal** of what happened to it for the home.
//!
//! - Only a connection that follows a home (`project_guest_follow`) may
//!   start, act on or answer for that home's guests, and it reaches only
//!   them; the host lets only the machine's owner send these at all.
//! - The journal is saved before an entry is sent, and kept until the home
//!   says it has it (`after`), so what happened while the link was down
//!   reaches the home once, in order, when it is back. It keeps at most
//!   [`JOURNAL_MAX`] entries; a home gone that long loses the oldest.
//! - An agent's call waits up to [`CALL_WAIT`] for the link, then fails
//!   with words it can read. `hello`, `check`, `delivered` and the worktree
//!   tools are answered here: they are about this machine.
//! - A home that goes away leaves its guests as they are: their sessions,
//!   conversations and files stay.
//!
//! Saved in `<state>/project-guests/<home>.json`, owner-only.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, mpsc};
use std::time::{Duration, Instant};

use pi_rpc::extensions::PROJECT_DELIVER;
use pi_rpc::remote::relay::project_guests::{
    GuestAct, GuestDelivery, GuestRequest, GuestState, answer_json, guest_call, guest_done,
    guest_event, guest_following, guest_started,
};
use pi_rpc::remote::relay::projects::QuestionView;
use pi_rpc::{UiAnswer, UiMethod, UiRequest};
use serde_json::{Value, json};

use super::store::Member;
use super::{Projects, apart, calls, runs, worktrees};
use crate::host::Server;

/// How long an agent's call waits for its home's link.
pub const CALL_WAIT: Duration = Duration::from_secs(25);

/// How long a project tool may take at the home once asked: as the
/// extension waits for one.
const TOOL_WAIT: Duration = Duration::from_secs(590);

/// How long after a failed save of a journal it is tried again.
const SAVE_AGAIN: Duration = Duration::from_secs(5);

/// The most entries a journal keeps while its home doesn't take them.
pub const JOURNAL_MAX: usize = 10_000;

/// How many delivered ids a guest keeps, so one sent again lands once.
const DELIVERED_KEPT: usize = 200;

/// What an agent reads when its home can't be reached.
pub const UNREACHED: &str = "projects: this thread's project lives on another machine, which can't be reached now. Go on with your work, and try again in a while.";

/// What it reads when the link went after the home had been asked.
pub const UNANSWERED: &str = "projects: this thread's project lives on another machine, which was asked but can't be reached now, so this call may have taken effect. Go on with your work, and check before you ask again.";

const NOT_FOLLOWED: &str = "follow that home first";
const NO_GUEST: &str = "there is no such guest";

/// A thread of another machine's project, run here.
#[derive(Clone, Debug, Default, PartialEq)]
struct Guest {
    thread: String,
    name: String,
    folder: String,
    model: Option<String>,
    effort: Option<String>,
    /// Its agent is still to be given both (`store::Member::model_due`).
    model_due: bool,
    /// The permission mode its home's orchestrator had when it started.
    mode: Option<String>,
    worktree: Option<String>,
    file: Option<String>,
    /// Its run is going.
    busy: bool,
    /// Deliveries its agent hasn't taken yet, in order.
    queue: Vec<GuestDelivery>,
    /// The last deliveries it took.
    delivered: Vec<String>,
}

/// One entry of a home's journal.
#[derive(Clone, Debug, PartialEq)]
struct Entry {
    entry: u64,
    thread: String,
    event: Value,
}

/// A home whose threads run here.
#[derive(Clone, Debug, Default)]
struct Home {
    id: String,
    /// The number of the last entry.
    next: u64,
    journal: Vec<Entry>,
    guests: Vec<Guest>,
}

/// A call of an agent, waiting for its home's answer.
struct Waiting {
    home: String,
    message: Value,
    sent: bool,
    /// It went over a link that is gone: the home may have taken it.
    asked: bool,
    /// Since when it waits for a link.
    unsent: Instant,
    answer: mpsc::Sender<Value>,
}

#[derive(Default)]
struct Inner {
    homes: Vec<Home>,
    /// The home each client follows.
    bound: HashMap<u64, String>,
    /// The client following each home, and the last entry sent it.
    followers: HashMap<String, (u64, u64)>,
    calls: HashMap<String, Waiting>,
    /// The questions each guest's agent waits on, in order.
    questions: HashMap<String, Vec<QuestionView>>,
    /// Deliveries sent to each guest's agent now running.
    sent: HashMap<String, HashSet<String>>,
    /// Guests whose conversation was looked at for deliveries since their
    /// agent started.
    scanned: HashSet<String>,
}

impl Inner {
    fn home_of(&self, thread: &str) -> Option<usize> {
        self.homes
            .iter()
            .position(|home| home.guests.iter().any(|guest| guest.thread == thread))
    }

    fn guest(&mut self, thread: &str) -> Option<&mut Guest> {
        self.homes
            .iter_mut()
            .flat_map(|home| home.guests.iter_mut())
            .find(|guest| guest.thread == thread)
    }

    /// Adds `event` of guest `thread` to its home's journal: that home.
    fn journal(&mut self, thread: &str, event: Value) -> Option<String> {
        let at = self.home_of(thread)?;
        let home = &mut self.homes[at];
        home.next += 1;
        home.journal.push(Entry {
            entry: home.next,
            thread: thread.to_string(),
            event,
        });
        if home.journal.len() > JOURNAL_MAX {
            let extra = home.journal.len() - JOURNAL_MAX;
            home.journal.drain(..extra);
        }
        Some(home.id.clone())
    }
}

/// The guests of every home, and the calls of their agents.
#[derive(Default)]
pub(crate) struct Guests {
    state: PathBuf,
    inner: Mutex<Inner>,
    /// Held while a home's journal is saved and sent, so entries go in order.
    flushing: Mutex<HashMap<String, Arc<Mutex<()>>>>,
    /// Held while a home is saved, so an older state is never written last.
    saving: Mutex<HashMap<String, Arc<Mutex<()>>>>,
    /// Held while deliveries go to a guest, one sender at a time.
    sending: Mutex<HashMap<String, Arc<Mutex<()>>>>,
    /// Homes whose journal is to be saved and sent by a flush not begun yet.
    due: Mutex<HashSet<String>>,
}

fn folder(state: &Path) -> PathBuf {
    state.join("project-guests")
}

fn file(state: &Path, home: &str) -> PathBuf {
    folder(state).join(format!("{home}.json"))
}

fn guest_json(guest: &Guest) -> Value {
    json!({"thread": guest.thread, "name": guest.name, "folder": guest.folder,
        "model": guest.model, "effort": guest.effort, "modelDue": guest.model_due, "mode": guest.mode, "worktree": guest.worktree, "file": guest.file,
        "busy": guest.busy,
        "queue": guest.queue.iter().map(GuestDelivery::to_json).collect::<Vec<_>>(),
        "delivered": guest.delivered})
}

fn guest_of(value: &Value) -> Option<Guest> {
    let text = |field: &str| value[field].as_str().map(str::to_string);
    Some(Guest {
        thread: text("thread").filter(|id| pi_rpc::remote::relay::saved_id(id))?,
        name: text("name").unwrap_or_default(),
        folder: text("folder").unwrap_or_default(),
        model: text("model"),
        effort: text("effort"),
        model_due: value["modelDue"] == true,
        mode: text("mode")
            .filter(|mode| mode.parse::<pi_rpc::desktop_rpc::PermissionMode>().is_ok()),
        worktree: text("worktree"),
        file: text("file"),
        busy: value["busy"] == true,
        queue: serde_json::from_value(value["queue"].clone()).unwrap_or_default(),
        delivered: serde_json::from_value(value["delivered"].clone()).unwrap_or_default(),
    })
}

fn home_json(home: &Home) -> Value {
    json!({"version": 1, "home": home.id, "next": home.next,
        "guests": home.guests.iter().map(guest_json).collect::<Vec<_>>(),
        "journal": home.journal.iter()
            .map(|one| json!({"entry": one.entry, "thread": one.thread, "event": one.event}))
            .collect::<Vec<_>>()})
}

fn home_of(value: &Value) -> Option<Home> {
    if value["version"] != 1 {
        return None;
    }
    let id = value["home"]
        .as_str()
        .filter(|id| pi_rpc::remote::relay::saved_id(id))?;
    Some(Home {
        id: id.to_string(),
        next: value["next"].as_u64().unwrap_or(0),
        journal: value["journal"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|one| {
                Some(Entry {
                    entry: one["entry"].as_u64()?,
                    thread: one["thread"].as_str()?.to_string(),
                    event: one["event"].clone(),
                })
            })
            .collect(),
        guests: value["guests"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(guest_of)
            .collect(),
    })
}

impl Guests {
    /// The guests saved in `state`. One whose run a stop of this server cut
    /// short tells its home so, as the first entry since ([`runs::Cut`]).
    pub fn load(state: &Path) -> Self {
        let mut homes = Vec::new();
        if let Ok(entries) = std::fs::read_dir(folder(state)) {
            let mut files: Vec<PathBuf> = entries
                .flatten()
                .map(|entry| entry.path())
                .filter(|path| path.extension().is_some_and(|ext| ext == "json"))
                .collect();
            files.sort();
            for path in files {
                let read = std::fs::read_to_string(&path)
                    .ok()
                    .and_then(|text| serde_json::from_str::<Value>(&text).ok())
                    .and_then(|value| home_of(&value));
                match read {
                    Some(home) => homes.push(home),
                    None => {
                        // Moved aside, so nothing saved later writes over it.
                        let aside = path
                            .with_extension(format!("json.unreadable-{}", crate::saved::new_id()));
                        match std::fs::rename(&path, &aside) {
                            Ok(()) => eprintln!(
                                "guests of {} can't be read, kept as {}",
                                path.display(),
                                aside.display()
                            ),
                            Err(error) => eprintln!(
                                "guests of {} can't be read, nor moved aside: {error}",
                                path.display()
                            ),
                        }
                    }
                }
            }
        }
        let guests = Self {
            state: state.to_path_buf(),
            ..Self::default()
        };
        let mut cut = Vec::new();
        {
            let mut inner = guests.inner.lock().unwrap();
            inner.homes = homes;
            let busy: Vec<(String, Option<String>)> = inner
                .homes
                .iter()
                .flat_map(|home| &home.guests)
                .filter(|guest| guest.busy)
                .map(|guest| (guest.thread.clone(), guest.file.clone()))
                .collect();
            for (thread, file) in busy {
                let event = match runs::cut_in(file.as_deref()) {
                    runs::Cut::Answered(answer) => json!({"type": "cut", "answered": true,
                        "answer": answer}),
                    runs::Cut::Stopped { entries } => {
                        json!({"type": "cut", "stopped": true, "entries": entries})
                    }
                    runs::Cut::Going { entries } => json!({"type": "cut", "entries": entries}),
                    runs::Cut::Nothing => json!({"type": "cut", "nothing": true}),
                };
                if let Some(guest) = inner.guest(&thread) {
                    guest.busy = false;
                }
                if let Some(home) = inner.journal(&thread, event) {
                    cut.push(home);
                }
            }
        }
        for home in cut {
            guests.save(&home);
        }
        guests
    }

    fn lock_of(map: &Mutex<HashMap<String, Arc<Mutex<()>>>>, key: &str) -> Arc<Mutex<()>> {
        map.lock()
            .unwrap()
            .entry(key.to_string())
            .or_default()
            .clone()
    }

    /// Save home `home`'s guests and journal as they are now. Answers the
    /// last entry the file covers; none when it couldn't be written.
    fn save(&self, home: &str) -> Option<u64> {
        let turn = Self::lock_of(&self.saving, home);
        let _saving = turn.lock().unwrap();
        let (text, last) = {
            let inner = self.inner.lock().unwrap();
            let Some(found) = inner.homes.iter().find(|one| one.id == home) else {
                return Some(0);
            };
            // A home that only followed leaves nothing behind.
            if found.guests.is_empty()
                && found.journal.is_empty()
                && !file(&self.state, home).exists()
            {
                return Some(found.next);
            }
            (home_json(found).to_string(), found.next)
        };
        let folder = folder(&self.state);
        let written = std::fs::create_dir_all(&folder)
            .map_err(anyhow::Error::from)
            .and_then(|()| {
                #[cfg(unix)]
                {
                    use std::os::unix::fs::PermissionsExt as _;
                    let _ =
                        std::fs::set_permissions(&folder, std::fs::Permissions::from_mode(0o700));
                }
                let path = file(&self.state, home);
                crate::saved::write_private(&path, &text)?;
                crate::saved::sync_parent(&path)
            });
        if let Err(error) = written {
            eprintln!("guests of {home}: could not save them: {error:#}");
            return None;
        }
        Some(last)
    }

    /// Whether `thread` is a guest here.
    pub fn is_guest(&self, thread: &str) -> bool {
        self.inner.lock().unwrap().home_of(thread).is_some()
    }

    /// The permission mode guest `thread` starts in.
    pub fn mode_of(&self, thread: &str) -> Option<String> {
        self.inner.lock().unwrap().guest(thread)?.mode.clone()
    }

    pub fn file_of(&self, thread: &str) -> Option<String> {
        self.inner.lock().unwrap().guest(thread)?.file.clone()
    }

    /// Whether guest `thread` must stay awake: its run goes, or something
    /// waits for it.
    pub fn holds_awake(&self, thread: &str) -> bool {
        let mut inner = self.inner.lock().unwrap();
        inner
            .guest(thread)
            .is_some_and(|guest| guest.busy || !guest.queue.is_empty())
    }

    /// Guest `thread`'s conversation is in `file` now.
    pub fn file_learned(&self, thread: &str, file: &str) -> Option<String> {
        let mut inner = self.inner.lock().unwrap();
        let home = inner.home_of(thread)?;
        let guest = inner.guest(thread)?;
        if guest.file.as_deref() == Some(file) {
            return None;
        }
        guest.file = Some(file.to_string());
        Some(inner.homes[home].id.clone())
    }

    /// A client is gone: it follows no home any more.
    pub fn client_left(&self, number: u64) {
        let mut inner = self.inner.lock().unwrap();
        if let Some(home) = inner.bound.remove(&number)
            && inner
                .followers
                .get(&home)
                .is_some_and(|(client, _)| *client == number)
        {
            inner.followers.remove(&home);
            // Its calls wait for the next link, as any call waits for one.
            for waiting in inner.calls.values_mut().filter(|one| one.home == home) {
                waiting.asked |= waiting.sent;
                waiting.sent = false;
                waiting.unsent = Instant::now();
            }
        }
    }
}

/// Save home `home`'s journal, then send its follower what it wasn't sent:
/// only entries that are saved. What can't be saved is tried again.
pub fn flush(server: &Arc<Server>, home: &str) {
    let guests = &server.projects.guests;
    let turn = Guests::lock_of(&guests.flushing, home);
    let _flushing = turn.lock().unwrap();
    guests.due.lock().unwrap().remove(home);
    let Some(saved) = guests.save(home) else {
        if guests.due.lock().unwrap().insert(home.to_string()) {
            let (server, home) = (server.clone(), home.to_string());
            apart("project-guest-journal", move || {
                std::thread::sleep(SAVE_AGAIN);
                flush(&server, &home);
            });
        }
        return;
    };
    let (client, entries) = {
        let mut inner = guests.inner.lock().unwrap();
        let Some(&(client, sent)) = inner.followers.get(home) else {
            return;
        };
        let Some(found) = inner.homes.iter().find(|one| one.id == home) else {
            return;
        };
        let entries: Vec<Entry> = found
            .journal
            .iter()
            .filter(|one| one.entry > sent && one.entry <= saved)
            .cloned()
            .collect();
        if let Some(last) = entries.last() {
            inner
                .followers
                .insert(home.to_string(), (client, last.entry));
        }
        (client, entries)
    };
    for one in entries {
        if !server.send_to_client(client, &guest_event(one.entry, &one.thread, &one.event)) {
            guests.client_left(client);
            return;
        }
    }
}

/// [`flush`] on a thread of its own: for hooks that hold the host's lock.
/// One already due and not begun does for this one too.
fn flush_later(projects: &Projects, home: Option<String>) {
    let (Some(home), Some(server)) = (home, projects.server()) else {
        return;
    };
    if !projects.guests.due.lock().unwrap().insert(home.clone()) {
        return;
    }
    apart("project-guest-journal", move || flush(&server, &home));
}

/// Adds `event` of guest `thread` to its home's journal, saved and sent on
/// a thread of its own.
fn journal(projects: &Projects, thread: &str, event: Value) {
    let home = projects.guests.inner.lock().unwrap().journal(thread, event);
    flush_later(projects, home);
}

/// `project_guest_follow` of client `number`: it follows home `home`, which
/// has the journal up to `after`.
fn follow(server: &Arc<Server>, number: u64, id: &str, home: &str, after: u64) -> Value {
    let guests = &server.projects.guests;
    let (resend, new) = {
        let mut inner = guests.inner.lock().unwrap();
        inner.bound.insert(number, home.to_string());
        if !inner.homes.iter().any(|one| one.id == home) {
            inner.homes.push(Home {
                id: home.to_string(),
                ..Home::default()
            });
        }
        let at = inner
            .homes
            .iter()
            .position(|one| one.id == home)
            .expect("a home");
        // Numbered behind what the home took (this machine lost its saved
        // guests, or has an older copy): it numbers on from there before
        // anything new is numbered, and what it journalled meanwhile goes as
        // new entries, never under a number the home took already.
        let found = &mut inner.homes[at];
        if found.next < after {
            for (entry, one) in (after + 1..).zip(found.journal.iter_mut()) {
                one.entry = entry;
            }
            found.next = after + found.journal.len() as u64;
        }
        found.journal.retain(|one| one.entry > after);
        let new = inner
            .followers
            .get(home)
            .is_none_or(|(client, _)| *client != number);
        let sent = match inner.followers.get(home) {
            Some(&(client, sent)) if client == number => sent.max(after),
            _ => after,
        };
        inner.followers.insert(home.to_string(), (number, sent));
        // A new link: the calls that waited for one go now.
        let mut resend = Vec::new();
        if new {
            for waiting in inner.calls.values_mut().filter(|one| one.home == home) {
                waiting.sent = true;
                resend.push(waiting.message.clone());
            }
        }
        (resend, new)
    };
    for message in resend {
        server.send_to_client(number, &message);
    }
    // A new link is sent the journal before this answer, so the home takes
    // the guests' states after the entries that led to them.
    if new {
        flush(server, home);
    } else {
        flush_later(&server.projects, Some(home.to_string()));
    }
    let inner = guests.inner.lock().unwrap();
    let states: Vec<GuestState> = (inner.homes.iter().filter(|one| one.id == home))
        .flat_map(|one| &one.guests)
        .map(|guest| GuestState {
            thread: guest.thread.clone(),
            busy: guest.busy,
            questions: (inner.questions.get(&guest.thread).cloned()).unwrap_or_default(),
        })
        .collect();
    guest_following(id, &states)
}

/// The home client `number` follows, when it follows one.
fn bound(guests: &Guests, number: u64) -> Result<String, String> {
    guests
        .inner
        .lock()
        .unwrap()
        .bound
        .get(&number)
        .cloned()
        .ok_or_else(|| NOT_FOLLOWED.to_string())
}

/// Client `number`'s request: its answer, if it has one.
pub fn request(server: &Arc<Server>, number: u64, request: GuestRequest) -> Option<Value> {
    let (id, done) = match request {
        GuestRequest::Follow { id, home, after } => {
            return Some(follow(server, number, &id, &home, after));
        }
        GuestRequest::Start { ref id, .. } => (id.clone(), start(server, number, &request)),
        GuestRequest::Do { id, thread, act } => {
            let done = self::act(server, number, &id, &thread, act);
            (id, done)
        }
        GuestRequest::Answer {
            call,
            ok,
            result,
            error,
        } => {
            let answer = json!({"ok": ok, "result": result, "error": error});
            answered_call(&server.projects.guests, number, &call, answer);
            return None;
        }
    };
    Some(match done {
        Ok(answer) => answer,
        Err(why) => json!({"type": "error", "id": id, "message": why}),
    })
}

/// `project_guest_start` of client `number`.
fn start(server: &Arc<Server>, number: u64, request: &GuestRequest) -> Result<Value, String> {
    let GuestRequest::Start {
        id,
        home,
        thread,
        name,
        folder: asked,
        model,
        effort,
        mode,
    } = request
    else {
        return Err("not a start".into());
    };
    let (id, home, thread, name) = (id.as_str(), home.as_str(), thread.as_str(), name.as_str());
    let (asked, model) = (asked.as_deref(), model.as_deref());
    let guests = &server.projects.guests;
    if bound(guests, number)? != home {
        return Err(NOT_FOLLOWED.into());
    }
    if server.projects.inner.lock().unwrap().of(thread).is_some() {
        return Err("that thread is one of this machine's own projects".into());
    }
    let had = {
        let mut inner = guests.inner.lock().unwrap();
        match inner.home_of(thread) {
            Some(at) if inner.homes[at].id != home => {
                return Err("that thread is another home's".into());
            }
            Some(_) => inner.guest(thread).map(|guest| guest.folder.clone()),
            None => None,
        }
    };
    if let Some(folder) = had {
        // Its session may have gone (this machine's list lost it): it starts
        // again on its conversation.
        if server.project_session(thread).is_none()
            && let Err(why) = server.start_project_session(thread, name, Path::new(&folder), None)
        {
            return Err(why);
        }
        return Ok(guest_started(id, thread, &folder));
    }
    let folder = server.project_folder(asked.unwrap_or("~"))?;
    let shown = folder.display().to_string();
    {
        let mut inner = guests.inner.lock().unwrap();
        let at = inner
            .homes
            .iter()
            .position(|one| one.id == home)
            .ok_or(NOT_FOLLOWED)?;
        inner.homes[at].guests.push(Guest {
            thread: thread.into(),
            name: name.into(),
            folder: shown.clone(),
            model: model.map(str::to_string),
            effort: effort.clone(),
            model_due: true,
            mode: mode.clone(),
            ..Guest::default()
        });
    }
    guests.save(home);
    // A session this machine kept when it lost its guests runs as an ordinary
    // one: it starts again on its conversation, as a guest's.
    let started = if server.project_session(thread).is_some() {
        server.restart_project_session(thread, Some(&folder), None)
    } else {
        server.start_project_session(thread, name, &folder, None)
    };
    if let Err(why) = started {
        let mut inner = guests.inner.lock().unwrap();
        for one in inner.homes.iter_mut() {
            one.guests.retain(|guest| guest.thread != thread);
        }
        drop(inner);
        guests.save(home);
        return Err(why);
    }
    Ok(guest_started(id, thread, &shown))
}

/// `project_guest_do` of client `number`: `act` on guest `thread`.
fn act(
    server: &Arc<Server>,
    number: u64,
    id: &str,
    thread: &str,
    act: GuestAct,
) -> Result<Value, String> {
    let guests = &server.projects.guests;
    let home = bound(guests, number)?;
    let mine = {
        let inner = guests.inner.lock().unwrap();
        inner
            .home_of(thread)
            .is_some_and(|at| inner.homes[at].id == home)
    };
    if !mine {
        return Err(NO_GUEST.into());
    }
    match act {
        GuestAct::Deliver { delivery } => {
            let new = {
                let mut inner = guests.inner.lock().unwrap();
                let guest = inner.guest(thread).ok_or(NO_GUEST)?;
                let known = guest.delivered.contains(&delivery.id)
                    || guest.queue.iter().any(|one| one.id == delivery.id);
                if !known {
                    guest.queue.push(delivery.clone());
                }
                !known
            };
            if new {
                // Its home gives it again when it isn't kept here.
                if guests.save(&home).is_none() {
                    if let Some(guest) = guests.inner.lock().unwrap().guest(thread) {
                        guest.queue.retain(|one| one.id != delivery.id);
                    }
                    return Err("that machine could not save it".into());
                }
                let (server, thread) = (server.clone(), thread.to_string());
                apart("project-guest-send", move || send(&server, &thread, false));
            }
        }
        GuestAct::Stop => server.abort_project_session(thread),
        GuestAct::Rename { name } => {
            if let Some(guest) = guests.inner.lock().unwrap().guest(thread) {
                guest.name = name.clone();
            }
            guests.save(&home);
            server.rename_project_session(thread, &name);
        }
        GuestAct::Close => {
            {
                let mut inner = guests.inner.lock().unwrap();
                for one in inner.homes.iter_mut() {
                    one.guests.retain(|guest| guest.thread != thread);
                }
            }
            guests.save(&home);
            server.close_project_session(thread);
        }
        GuestAct::Answer { dialog, answer } => {
            server.answer_project_question(thread, &dialog, answer)?;
        }
        GuestAct::SetModel { model } => {
            // The one it has, named again (as over a new link): what it runs
            // with stays, a choice made here since too.
            if let Some(guest) = guests.inner.lock().unwrap().guest(thread) {
                if guest.model.as_deref() == Some(model.as_str()) {
                    return Ok(guest_done(id));
                }
                guest.model = Some(model.clone());
                guest.model_due = true;
            }
            guests.save(&home);
            if let (Some((provider, id)), Some(process)) = (
                model.split_once('/'),
                server.project_session(thread).and_then(|look| look.process),
            ) {
                let _ = process
                    .relay(json!({"type": "set_model", "provider": provider, "modelId": id}));
            }
        }
        GuestAct::Move { folder } => {
            let folder = server.project_folder(&folder)?;
            if let Some(guest) = guests.inner.lock().unwrap().guest(thread) {
                guest.folder = folder.display().to_string();
                guest.worktree = None;
            }
            guests.save(&home);
            if let Err(why) = server.restart_project_session(thread, Some(&folder), None) {
                eprintln!(
                    "guest {thread}: moves to {} at its next start: {why}",
                    folder.display()
                );
            }
        }
    }
    Ok(guest_done(id))
}

/// `project_guest_answer` of client `number`: its home's answer to call
/// `call`. One of another home's is ignored.
fn answered_call(guests: &Guests, number: u64, call: &str, answer: Value) {
    let mut inner = guests.inner.lock().unwrap();
    let Some(home) = inner.bound.get(&number).cloned() else {
        return;
    };
    if inner.calls.get(call).is_some_and(|one| one.home == home)
        && let Some(waiting) = inner.calls.remove(call)
    {
        let _ = waiting.answer.send(answer);
    }
}

/// The tools a thread has, as `hello` says them.
fn thread_tools() -> Vec<&'static str> {
    calls::ORCHESTRATOR_TOOLS
        .iter()
        .copied()
        .filter(|tool| !calls::ORCHESTRATORS_ONLY.contains(tool))
        .collect()
}

/// Answers `request`, a call of guest `thread`'s agent: here, or by its home.
pub fn call(server: &Arc<Server>, thread: &str, request: &UiRequest) {
    let UiMethod::Input { placeholder, .. } = &request.method else {
        return;
    };
    let call: Value = placeholder
        .as_deref()
        .and_then(|text| serde_json::from_str(text).ok())
        .unwrap_or_default();
    let op = call["op"].as_str().unwrap_or_default();
    let args = &call["args"];
    let tool = args["tool"].as_str().unwrap_or_default();
    let here = match op {
        _ if call["v"] != 1 => Some(Err("projects: this call's version is not known here".into())),
        "hello" => Some(Ok(
            json!({"role": "thread", "tools": thread_tools(), "off": calls::OFF_FOR_THREAD}),
        )),
        "check" => Some(Ok(check(server, thread, args))),
        "delivered" => {
            if let Some(id) = args["id"].as_str() {
                delivered(server, thread, id);
            }
            Some(Ok(json!({})))
        }
        "tool" if tool == "project_make_worktree" || tool == "project_remove_worktree" => {
            Some(worktree(server, thread, tool, &args["input"]).map(|text| json!({"text": text})))
        }
        _ => None,
    };
    // An artifact is checked here, where its file is, and the home told
    // what was read.
    let mut args = args.clone();
    let here = match here {
        None if op == "tool" && tool == "project_show_artifact" => {
            let thing = args["input"]["artifact"].as_str().unwrap_or_default();
            match super::engine::check_artifact(thing) {
                Ok(version) => {
                    args["input"]["checked"] = json!({"version": version});
                    None
                }
                Err(why) => Some(Err(why)),
            }
        }
        here => here,
    };
    let value = match here {
        Some(Ok(result)) => json!({"ok": true, "result": result}),
        Some(Err(error)) => json!({"ok": false, "error": error}),
        None => ask_home(server, thread, op, &args),
    };
    if let Some(process) = server.project_session(thread).and_then(|look| look.process)
        && let Err(error) = process.respond_ui(&request.id, UiAnswer::Value(value.to_string()))
    {
        eprintln!("guest {thread}: could not answer its call {op}: {error:#}");
    }
}

/// The home's answer to call `op` of guest `thread`: it waits for the link
/// up to [`CALL_WAIT`], then for the answer as long as the extension does.
fn ask_home(server: &Arc<Server>, thread: &str, op: &str, args: &Value) -> Value {
    let guests = &server.projects.guests;
    let id = format!("g-{}", crate::saved::new_id());
    let message = guest_call(&id, thread, op, args);
    let (answer, answered) = mpsc::channel();
    let home;
    let follower = {
        let mut inner = guests.inner.lock().unwrap();
        let Some(at) = inner.home_of(thread) else {
            return json!({"ok": false, "error": calls::NOT_OURS});
        };
        home = inner.homes[at].id.clone();
        let follower = inner.followers.get(&home).map(|(client, _)| *client);
        inner.calls.insert(
            id.clone(),
            Waiting {
                home: home.clone(),
                message: message.clone(),
                sent: follower.is_some(),
                asked: false,
                unsent: Instant::now(),
                answer,
            },
        );
        follower
    };
    if let Some(client) = follower
        && !server.send_to_client(client, &message)
    {
        // Unless a new link took it meanwhile.
        let mut inner = guests.inner.lock().unwrap();
        let gone = (inner.followers.get(&home)).is_none_or(|(now, _)| *now == client);
        if let Some(waiting) = inner.calls.get_mut(&id).filter(|_| gone) {
            waiting.sent = false;
        }
    }
    let asked = Instant::now();
    let limit = if op == "tool" { TOOL_WAIT } else { CALL_WAIT };
    let reply = loop {
        match answered.recv_timeout(Duration::from_millis(100)) {
            Ok(reply) => break Some(reply),
            Err(mpsc::RecvTimeoutError::Disconnected) => break None,
            Err(mpsc::RecvTimeoutError::Timeout) => {}
        }
        let unsent = guests
            .inner
            .lock()
            .unwrap()
            .calls
            .get(&id)
            .and_then(|one| (!one.sent).then_some(one.unsent));
        if unsent.is_some_and(|since| since.elapsed() >= CALL_WAIT) || asked.elapsed() >= limit {
            break None;
        }
    };
    // One no longer waiting was answered at this very moment.
    let left = guests.inner.lock().unwrap().calls.remove(&id);
    let asked = left.is_none_or(|one| one.asked || one.sent);
    let reply = reply.or_else(|| answered.try_recv().ok());
    match reply {
        Some(reply) if reply["ok"] == true => {
            json!({"ok": true, "result": reply.get("result").cloned().unwrap_or(json!({}))})
        }
        Some(reply) => json!({"ok": false,
            "error": reply["error"].as_str().unwrap_or("projects: the home refused")}),
        None if asked => json!({"ok": false, "error": UNANSWERED}),
        None => json!({"ok": false, "error": UNREACHED}),
    }
}

/// Why a guest's `edit` or `write` into the copy of a repository somebody
/// has here is refused. The person decides at home, so none of their picks
/// opens it here.
const GUESTS_COPY: &str = "projects: this file is in the copy of a repository that somebody works in on this machine, and it stays as it is: call project_make_worktree and work there.";

/// `check` of guest `thread`: an orchestrator's tool is refused, a call goes
/// into its worktree, and its edits stay out of anyone's own copy.
fn check(server: &Server, thread: &str, args: &Value) -> Value {
    let tool = args["tool"].as_str().unwrap_or_default();
    if calls::ORCHESTRATORS_ONLY.contains(&tool) {
        return json!({"block": calls::thread_refusal(tool)});
    }
    let (worktree, folder) = server
        .projects
        .guests
        .inner
        .lock()
        .unwrap()
        .guest(thread)
        .map(|guest| (guest.worktree.clone(), guest.folder.clone()))
        .unwrap_or_default();
    let mut member = Member::new(thread, "", "", "", 0);
    member.worktree = worktree;
    let moved = worktrees::moved_input(&member, tool, &args["input"]);
    let path = moved.as_ref().unwrap_or(&args["input"])["path"].as_str();
    if matches!(tool, "edit" | "write") && path.is_some_and(|path| calls::in_copy(&folder, path)) {
        return json!({"block": GUESTS_COPY});
    }
    match moved {
        Some(input) => json!({"input": input}),
        None => json!({}),
    }
}

/// `project_make_worktree` or `project_remove_worktree` of guest `thread`,
/// made here: the home is told the folder it works in.
fn worktree(
    server: &Arc<Server>,
    thread: &str,
    tool: &str,
    input: &Value,
) -> Result<String, String> {
    let guests = &server.projects.guests;
    let (folder, worktree) = {
        let mut inner = guests.inner.lock().unwrap();
        let guest = inner.guest(thread).ok_or(calls::NOT_OURS)?;
        (guest.folder.clone(), guest.worktree.clone())
    };
    let cwd = worktree
        .map(PathBuf::from)
        .filter(|path| path.is_dir())
        .unwrap_or_else(|| PathBuf::from(&folder));
    let home = worktrees::home()?;
    let (text, now) = if tool == "project_make_worktree" {
        let (repo, branch) = worktrees::asked(input)?;
        let made = worktrees::make_at(&home, &cwd, &repo, &branch)?;
        let text = worktrees::made_answer(&home, &cwd, &repo, &made);
        (text.to_string(), made.folder)
    } else {
        let asked = input["folder"]
            .as_str()
            .filter(|folder| !folder.is_empty())
            .ok_or("projects: `folder` is the worktree's folder")?;
        let repo = worktrees::remove_at(&home, &cwd, asked)?;
        ("{}".to_string(), repo)
    };
    {
        let mut inner = guests.inner.lock().unwrap();
        if let Some(guest) = inner.guest(thread) {
            guest.worktree = (now != guest.folder).then(|| now.clone());
        }
    }
    journal(
        &server.projects,
        thread,
        json!({"type": "worktree", "folder": now}),
    );
    Ok(text)
}

/// Guest `thread`'s agent took delivery `id`: its home is told.
fn delivered(server: &Arc<Server>, thread: &str, id: &str) {
    let guests = &server.projects.guests;
    let home = {
        let mut inner = guests.inner.lock().unwrap();
        if let Some(sent) = inner.sent.get_mut(thread) {
            sent.remove(id);
        }
        let Some(guest) = inner.guest(thread) else {
            return;
        };
        let was = guest.queue.len();
        guest.queue.retain(|one| one.id != id);
        if guest.queue.len() == was && guest.delivered.iter().any(|one| one == id) {
            return;
        }
        if !guest.delivered.iter().any(|one| one == id) {
            guest.delivered.push(id.to_string());
            let extra = guest.delivered.len().saturating_sub(DELIVERED_KEPT);
            guest.delivered.drain(..extra);
        }
        inner.journal(thread, json!({"type": "delivered", "id": id}))
    };
    if let Some(home) = home {
        flush(server, &home);
    }
}

/// Sends guest `thread`'s agent what waits for it, in order; `started`: its
/// agent just started, so its model is set again. One asleep is woken.
pub fn send(server: &Arc<Server>, thread: &str, started: bool) {
    let guests = &server.projects.guests;
    let turn = Guests::lock_of(&guests.sending, thread);
    let _sending = turn.lock().unwrap();
    let look = server.project_session(thread);
    let (pending, scanned, (model, effort)) = {
        let mut inner = guests.inner.lock().unwrap();
        let sent = inner.sent.get(thread).cloned().unwrap_or_default();
        let scanned = inner.scanned.contains(thread);
        let Some(guest) = inner.guest(thread) else {
            return;
        };
        if let Some(file) = look.as_ref().and_then(|look| look.file.clone()) {
            guest.file = Some(file);
        }
        let pending: Vec<GuestDelivery> = guest
            .queue
            .iter()
            .filter(|one| !sent.contains(&one.id))
            .cloned()
            .collect();
        let given =
            (started && guest.model_due).then(|| (guest.model.clone(), guest.effort.clone()));
        (pending, scanned, given.unwrap_or_default())
    };
    let Some(look) = look else {
        return;
    };
    let Some(process) = look.process else {
        if !pending.is_empty() && look.available {
            let (server, thread) = (server.clone(), thread.to_string());
            apart("project-guest-wake", move || {
                if let Err(why) = server.wake_project_session(&thread) {
                    eprintln!("guest {thread}: could not wake it: {why}");
                    agent_ended(&server, &thread, &why);
                }
            });
        }
        return;
    };
    if started && !has_a_model(&process, model.as_deref()) {
        // Nothing it could run with: its home says so, and nothing is sent.
        let home = {
            let mut inner = guests.inner.lock().unwrap();
            if let Some(guest) = inner.guest(thread) {
                guest.queue.clear();
            }
            inner.journal(thread, json!({"type": "unstartable", "why": "no_model"}))
        };
        if let Some(home) = home {
            flush(server, &home);
        }
        return;
    }
    if started {
        super::remote::give(&process, None, effort.as_deref());
    }
    if pending.is_empty() {
        return;
    }
    let mut landed = HashSet::new();
    if !scanned {
        let ids: Vec<String> = pending.iter().map(|one| one.id.clone()).collect();
        if let Some(file) = &look.file {
            landed = runs::landed(file, &ids);
        }
        guests
            .inner
            .lock()
            .unwrap()
            .scanned
            .insert(thread.to_string());
        for id in &landed {
            delivered(server, thread, id);
        }
    }
    for delivery in pending.into_iter().filter(|one| !landed.contains(&one.id)) {
        {
            let mut inner = guests.inner.lock().unwrap();
            let still = inner
                .guest(thread)
                .is_some_and(|guest| guest.queue.iter().any(|one| one.id == delivery.id));
            if !still {
                continue;
            }
            inner
                .sent
                .entry(thread.to_string())
                .or_default()
                .insert(delivery.id.clone());
        }
        let prompt = format!("{PROJECT_DELIVER} {}", delivery.to_json());
        if let Err(error) = process.relay(json!({"type": "prompt", "message": prompt})) {
            eprintln!(
                "guest {thread}: could not send it {}: {error:#}",
                delivery.id
            );
            if let Some(sent) = guests.inner.lock().unwrap().sent.get_mut(thread) {
                sent.remove(&delivery.id);
            }
            return;
        }
    }
}

/// After the server started: what waits for a guest wakes it.
pub fn resume(server: &Arc<Server>) {
    let waiting: Vec<String> = {
        let inner = server.projects.guests.inner.lock().unwrap();
        inner
            .homes
            .iter()
            .flat_map(|home| &home.guests)
            .filter(|guest| !guest.queue.is_empty())
            .map(|guest| guest.thread.clone())
            .collect()
    };
    for thread in waiting {
        let server = server.clone();
        apart("project-guest-send", move || send(&server, &thread, false));
    }
}

/// How long the agent has to say which models it has.
const MODELS_WAIT: Duration = Duration::from_secs(15);

/// Sets `model` (`provider/id`), the one its home names, when this machine
/// has it; else the agent keeps this machine's own default. False when this
/// machine has no model at all.
fn has_a_model(process: &pi_rpc::PiProcess, model: Option<&str>) -> bool {
    if let Some((provider, id)) = model.and_then(|model| model.split_once('/')) {
        let set = json!({"type": "set_model", "provider": provider, "modelId": id});
        if process.request_blocking(set, MODELS_WAIT).is_ok() {
            return true;
        }
    }
    let asked = json!({"type": "get_available_models"});
    match process.request_blocking(asked, MODELS_WAIT) {
        Ok(answer) => answer.data["models"]
            .as_array()
            .is_none_or(|models| !models.is_empty()),
        // Not known: it is tried.
        Err(_) => true,
    }
}

/// Guest `thread`'s agent started: what waits for it goes now.
pub fn agent_started(server: &Arc<Server>, thread: &str) {
    {
        let mut inner = server.projects.guests.inner.lock().unwrap();
        inner.sent.remove(thread);
        inner.scanned.remove(thread);
        inner.questions.remove(thread);
    }
    let (server, thread) = (server.clone(), thread.to_string());
    apart("project-guest-send", move || send(&server, &thread, true));
}

/// The text parts of an assistant message, as the home reads them.
fn trimmed(message: &Value) -> Value {
    let content: Vec<Value> = match &message["content"] {
        Value::String(text) => vec![json!({"type": "text", "text": text})],
        Value::Array(parts) => parts
            .iter()
            .filter(|part| part["type"] == "text")
            .map(|part| json!({"type": "text", "text": part["text"]}))
            .collect(),
        _ => Vec::new(),
    };
    let mut kept = json!({"role": message["role"], "stopReason": message["stopReason"],
        "content": content});
    if let Some(error) = message["errorMessage"].as_str() {
        kept["errorMessage"] = json!(error);
    }
    kept
}

/// An event of guest `thread`'s agent: its runs and answers go to the
/// journal.
pub fn heard_event(server: &Arc<Server>, thread: &str, event: &Value) {
    let guests = &server.projects.guests;
    let kept = match event["type"].as_str() {
        Some("agent_start") => {
            if let Some(guest) = guests.inner.lock().unwrap().guest(thread) {
                guest.busy = true;
            }
            json!({"type": "agent_start"})
        }
        Some("message_end") if event["message"]["role"] == "assistant" => {
            // Its conversation has its model and effort from here on.
            if let Some(guest) = guests.inner.lock().unwrap().guest(thread) {
                guest.model_due = false;
            }
            json!({"type": "message_end", "message": trimmed(&event["message"])})
        }
        // It takes words it queued: the home ends the run that answered.
        Some("message_end")
            if matches!(event["message"]["role"].as_str(), Some("user" | "custom")) =>
        {
            json!({"type": "message_end", "message": {"role": event["message"]["role"]}})
        }
        // When its agent last asked the model: the home orders threads by it.
        Some("turn_start") => json!({"type": "turn_start"}),
        Some("agent_settled") => {
            if let Some(guest) = guests.inner.lock().unwrap().guest(thread) {
                guest.busy = false;
            }
            json!({"type": "agent_settled", "aborted": event["aborted"] == true})
        }
        Some("extension_ui_response") => {
            let mut inner = guests.inner.lock().unwrap();
            let open = inner.questions.get_mut(thread).and_then(|questions| {
                let at = questions
                    .iter()
                    .position(|question| event["id"] == question.dialog.as_str())?;
                Some(questions.remove(at))
            });
            if open.is_none() {
                return;
            }
            json!({"type": "extension_ui_response", "id": event["id"]})
        }
        _ => return,
    };
    journal(&server.projects, thread, kept);
}

/// A dialog guest `thread`'s agent opened: a question to a person. The host
/// holds its state lock.
pub fn heard_dialog(projects: &Projects, thread: &str, request: &UiRequest) {
    let (method, mut asked) = match &request.method {
        UiMethod::Select { title, options } => {
            ("select", json!({"title": title, "options": options}))
        }
        UiMethod::Input { title, .. } => ("input", json!({"title": title})),
        UiMethod::Confirm { title, message, .. } => {
            ("confirm", json!({"title": title, "message": message}))
        }
        UiMethod::Editor { title, .. } => ("editor", json!({"title": title})),
        _ => return,
    };
    asked["id"] = json!(request.id);
    asked["method"] = json!(method);
    if let Some(timeout) = request.timeout {
        asked["timeout"] = json!(timeout);
    }
    let question = QuestionView {
        dialog: request.id.clone(),
        text: asked["title"].as_str().unwrap_or_default().to_string(),
        method: Some(method.into()),
        message: asked["message"]
            .as_str()
            .filter(|message| !message.is_empty())
            .map(str::to_string),
        options: asked["options"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|one| one.as_str().map(str::to_string))
            .collect(),
        why: None,
    };
    projects
        .guests
        .inner
        .lock()
        .unwrap()
        .questions
        .entry(thread.to_string())
        .or_default()
        .push(question);
    journal(
        projects,
        thread,
        json!({"type": "dialog", "request": asked}),
    );
}

/// What a client wrote to guest `thread`'s agent: a person's words, or a
/// person's stop. The host holds its state lock.
pub fn client_wrote(projects: &Projects, thread: &str, command: &Value) {
    let kept = match command["type"].as_str() {
        Some(kind @ ("prompt" | "steer" | "follow_up")) => {
            let Some(words) = command["message"].as_str() else {
                return;
            };
            if words.starts_with(PROJECT_DELIVER)
                || words.starts_with("/gentle:desktop")
                || words.starts_with("/gentle-ui:event")
            {
                return;
            }
            let mut kept = json!({"type": kind, "message": words});
            if let Some(how) = command["streamingBehavior"].as_str() {
                kept["streamingBehavior"] = json!(how);
            }
            kept
        }
        Some("abort") => json!({"type": "abort"}),
        _ => return,
    };
    journal(projects, thread, json!({"type": "wrote", "command": kept}));
}

/// Guest `thread`'s dialog `dialog` was answered, or went unanswered in its
/// time (none). The host holds its state lock.
pub fn answered(projects: &Projects, thread: &str, dialog: &str, answer: Option<&UiAnswer>) {
    if let Some(questions) = projects
        .guests
        .inner
        .lock()
        .unwrap()
        .questions
        .get_mut(thread)
    {
        questions.retain(|question| question.dialog != dialog);
    }
    journal(
        projects,
        thread,
        json!({"type": "answered", "dialog": dialog, "answer": answer.map(answer_json)}),
    );
}

/// Guest `thread`'s agent stopped failing, for `why`: what waited for it is
/// dropped here; the home's report names it.
pub fn agent_ended(server: &Arc<Server>, thread: &str, why: &str) {
    let home = {
        let mut inner = server.projects.guests.inner.lock().unwrap();
        inner.questions.remove(thread);
        if let Some(guest) = inner.guest(thread) {
            guest.busy = false;
            guest.queue.clear();
        }
        inner.journal(thread, json!({"type": "ended", "why": why}))
    };
    if let Some(home) = home {
        flush(server, &home);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_home_reads_back_as_it_was_saved() {
        let home = Home {
            id: "0123456789abcdef".into(),
            next: 3,
            journal: vec![Entry {
                entry: 3,
                thread: "fedcba9876543210".into(),
                event: json!({"type": "agent_start"}),
            }],
            guests: vec![Guest {
                thread: "fedcba9876543210".into(),
                name: "Docs".into(),
                folder: "/w".into(),
                model: Some("p/m".into()),
                effort: Some("high".into()),
                model_due: true,
                mode: Some("auto".into()),
                worktree: None,
                file: Some("/w/c.jsonl".into()),
                busy: true,
                queue: vec![GuestDelivery {
                    id: "d1".into(),
                    kind: "task".into(),
                    from: "main".into(),
                    session: None,
                    text: "go".into(),
                    outcome: None,
                    when: "steer".into(),
                    turn: true,
                }],
                delivered: vec!["d0".into()],
            }],
        };
        let back = home_of(&home_json(&home)).unwrap();
        assert_eq!(back.guests, home.guests);
        assert_eq!(back.journal, home.journal);
        assert_eq!(back.next, 3);
        assert!(home_of(&json!({"version": 1, "home": "../x"})).is_none());
    }

    #[test]
    fn a_file_of_guests_that_cant_be_read_is_moved_aside_as_it_was() {
        let state = std::env::temp_dir().join(format!("gss-guests-{}", crate::saved::new_id()));
        let saved = file(&state, "0123456789abcdef");
        std::fs::create_dir_all(saved.parent().unwrap()).unwrap();
        std::fs::write(&saved, "{not json").unwrap();
        let guests = Guests::load(&state);
        let names: Vec<String> = std::fs::read_dir(folder(&state))
            .unwrap()
            .flatten()
            .map(|entry| entry.file_name().to_string_lossy().into_owned())
            .collect();
        let kept = names
            .first()
            .and_then(|name| std::fs::read_to_string(folder(&state).join(name)).ok());
        let _ = std::fs::remove_dir_all(&state);
        assert_eq!(kept.as_deref(), Some("{not json"));
        assert!(guests.inner.lock().unwrap().homes.is_empty());
        assert_eq!(names.len(), 1, "{names:?}");
        assert!(
            names[0].starts_with("0123456789abcdef.json.unreadable-"),
            "{names:?}"
        );
    }

    #[test]
    fn a_save_never_puts_an_older_state_over_a_newer_one() {
        let state = std::env::temp_dir().join(format!("gss-guests-{}", crate::saved::new_id()));
        let guests = Arc::new(Guests::load(&state));
        let (home, thread) = ("0123456789abcdef", "fedcba9876543210");
        guests.inner.lock().unwrap().homes.push(Home {
            id: home.into(),
            guests: vec![Guest {
                thread: thread.into(),
                ..Guest::default()
            }],
            ..Home::default()
        });
        let done = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let others: Vec<_> = (0..4)
            .map(|_| {
                let (guests, done) = (guests.clone(), done.clone());
                std::thread::spawn(move || {
                    while !done.load(std::sync::atomic::Ordering::SeqCst) {
                        guests.save(home);
                        // Lets the others in.
                        std::thread::sleep(Duration::from_micros(100));
                    }
                })
            })
            .collect();
        let mut lost = Vec::new();
        for n in 0..200 {
            let name = format!("Docs {n}");
            let of = |home: Home| home.guests[0].name.clone();
            guests.inner.lock().unwrap().guest(thread).unwrap().name = name.clone();
            guests.save(home);
            let text = std::fs::read_to_string(file(&state, home)).unwrap();
            let saved = home_of(&serde_json::from_str(&text).unwrap()).unwrap();
            if of(saved) != name {
                lost.push(n);
            }
        }
        done.store(true, std::sync::atomic::Ordering::SeqCst);
        for other in others {
            other.join().unwrap();
        }
        let _ = std::fs::remove_dir_all(&state);
        assert!(lost.is_empty(), "older again after its save: {lost:?}");
    }

    #[test]
    fn what_cannot_be_saved_is_said() {
        let state = std::env::temp_dir().join(format!("gss-guests-{}", crate::saved::new_id()));
        std::fs::create_dir_all(&state).unwrap();
        // No folder can be made where a file is.
        std::fs::write(folder(&state), "").unwrap();
        let mut inner = Inner::default();
        inner.homes.push(Home {
            id: "0123456789abcdef".into(),
            next: 3,
            guests: vec![Guest::default()],
            ..Home::default()
        });
        let guests = Guests {
            state: state.clone(),
            inner: Mutex::new(inner),
            ..Guests::default()
        };
        assert_eq!(guests.save("0123456789abcdef"), None);
        std::fs::remove_file(folder(&state)).unwrap();
        let saved = guests.save("0123456789abcdef");
        let _ = std::fs::remove_dir_all(&state);
        assert_eq!(saved, Some(3), "up to the last entry");
    }

    #[test]
    fn a_journal_numbers_its_entries_and_keeps_the_newest() {
        let mut inner = Inner::default();
        inner.homes.push(Home {
            id: "0123456789abcdef".into(),
            guests: vec![Guest {
                thread: "t".into(),
                ..Guest::default()
            }],
            ..Home::default()
        });
        for _ in 0..JOURNAL_MAX + 5 {
            inner.journal("t", json!({}));
        }
        let journal = &inner.homes[0].journal;
        assert_eq!(journal.len(), JOURNAL_MAX);
        assert_eq!(journal.first().unwrap().entry, 6);
        assert_eq!(journal.last().unwrap().entry, (JOURNAL_MAX + 5) as u64);
        assert_eq!(inner.journal("nobody", json!({})), None);
    }
}
