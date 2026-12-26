//! One bridge per machine, kept open and shared by calls: over the app's
//! connection to the machine's server where it relays workflows, else the
//! system `ssh`. A request is written at most once: what happens to it
//! afterwards is told to its caller, never retried.

use super::{AT_ONCE, CallError, Failure, Target, call, unix::patience};
use gentle_core::workflows::bridge::{
    Note, SshTarget, answer, ended_before_greeting, greeting, note, offers_watch, request_line,
    ssh_arguments,
};
use pi_rpc::remote::relay::WorkflowsClosed;
use pi_rpc::remote::{Connection, WorkflowStream, Workflows};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::os::unix::process::CommandExt as _;
use std::path::PathBuf;
use std::process::{Child, ChildStderr, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, SyncSender, sync_channel};
use std::sync::{Arc, LazyLock, Mutex, MutexGuard, Weak};
use std::time::{Duration, Instant};

/// The most of ssh's stderr kept, its end, to say why it failed.
const STDERR_TAIL: usize = 8 * 1024;
/// How often a connection is looked at while nothing is being sent.
const TICK: Duration = Duration::from_millis(250);

/// The id of the next request, the bridge's and the service's.
fn next_id() -> u64 {
    static ID: AtomicU64 = AtomicU64::new(1);
    ID.fetch_add(1, Ordering::Relaxed)
}

/// Who is told what one machine's bridge says by itself, over whichever
/// connection is up.
#[derive(Default)]
struct Watchers {
    /// A watch is on. Read on the UI thread: it takes no connection's lock.
    on: AtomicBool,
    views: Mutex<Vec<async_channel::Sender<Note>>>,
}

impl Watchers {
    fn tell(&self, note: &Note) {
        let mut views = self.views.lock().unwrap();
        views.retain(|view| view.try_send(note.clone()).is_ok());
    }

    /// Whether any view still listens.
    fn wanted(&self) -> bool {
        let mut views = self.views.lock().unwrap();
        views.retain(|view| !view.is_closed());
        !views.is_empty()
    }
}

/// A server's way to its machine's workflow bridge, while this lives: links
/// opened meanwhile go through it.
pub struct ServerRoute {
    key: String,
    routes: Routes,
    workflows: Arc<Workflows>,
}

impl Drop for ServerRoute {
    /// The connection ended: its streams do too.
    fn drop(&mut self) {
        let mut routes = self.routes.lock().unwrap();
        let ours = routes
            .get(&self.key)
            .is_some_and(|route| Arc::ptr_eq(&route.workflows, &self.workflows));
        if ours {
            routes.remove(&self.key);
        }
        drop(routes);
        self.workflows.lost();
    }
}

impl ServerRoute {
    /// Take `message` of the server's connection when it is about a workflow
    /// stream; whether it was.
    pub fn deliver(&self, message: &Value) -> bool {
        self.workflows.deliver(message)
    }
}

/// The one watch of a link.
#[derive(Clone, Copy, PartialEq)]
enum Watch {
    /// Its bridge offers none, or has not said its hello.
    Unoffered,
    Off,
    /// Asked with this id, not answered.
    Asked(u64),
    On(u64),
    /// An error answered it: this link is only asked.
    Refused,
}

#[derive(Clone, Copy)]
pub(super) struct Limits {
    /// Logging in and the bridge's hello.
    pub hello: Duration,
    /// How long a connection nothing waits on is kept.
    pub idle: Duration,
    /// A cap on each request's wait, under the local rule.
    pub answer: Duration,
    /// How long a server is tried where ssh would answer too.
    pub server: Duration,
    /// The longest answer line, as for the local socket.
    pub line: usize,
    /// The most a login may print before the hello.
    pub noise: usize,
    /// Requests waiting on one machine at once.
    pub waiting: usize,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            hello: Duration::from_secs(30),
            idle: Duration::from_secs(60),
            answer: Duration::MAX,
            server: Duration::from_secs(5),
            line: 64 << 20,
            noise: 64 * 1024,
            waiting: 64,
        }
    }
}

pub(super) type Answer = Result<Value, Failure>;

struct Pending {
    written: bool,
    /// How long its caller waits, and since when.
    wait: Duration,
    queued: Instant,
    answer: SyncSender<Answer>,
}

struct State {
    /// The writer's queue; `None` once the connection ended.
    queue: Option<SyncSender<(u64, String)>>,
    /// Told once how the hello went.
    greeting: Option<SyncSender<Result<(), Failure>>>,
    pending: HashMap<u64, Pending>,
    end: Option<End>,
    said: Vec<u8>,
    /// Lines read since the hello, notes apart.
    received: u64,
    used: Instant,
    watch: Watch,
    watchers: Arc<Watchers>,
}

impl State {
    /// Ask for the watch, where the bridge offers one, a view wants it and
    /// none is on or asked.
    fn ask_watch(&mut self) {
        if self.watch != Watch::Off || !self.watchers.wanted() {
            return;
        }
        let id = next_id();
        if let Some(queue) = &self.queue
            && let Ok(line) = request_line(id, "runs.watch", &json!({}))
            && queue.try_send((id, line)).is_ok()
        {
            self.watch = Watch::Asked(id);
        }
    }

    /// The watch of this link is over: its views go back to asking.
    fn end_watch(&mut self, then: Watch) {
        if matches!(self.watch, Watch::On(_)) {
            self.watchers.on.store(false, Ordering::SeqCst);
            self.watchers.tell(&Note::Ended);
        }
        self.watch = then;
    }
}

/// A request queued on a link, and what waiting for it takes.
struct Sent {
    link: Arc<Link>,
    id: u64,
    answered: Receiver<Answer>,
    received: u64,
    wait: Duration,
    asked: Instant,
}

impl Sent {
    fn answer(self) -> Answer {
        let left = self.wait.saturating_sub(self.asked.elapsed());
        match self.answered.recv_timeout(left) {
            Ok(answer) => answer,
            Err(_) => self.link.give_up(self.id, self.received, &self.answered),
        }
    }
}

/// What a link talks through: its lines both ways, and how it is ended.
struct Pipes {
    input: Box<dyn Write + Send>,
    output: Box<dyn Read + Send>,
    /// Where ssh says why it failed.
    errors: Option<ChildStderr>,
    end: End,
}

/// The other end of a link.
enum End {
    Ssh(Child),
    Server(Arc<WorkflowStream>),
}

impl End {
    fn end(self) {
        match self {
            Self::Ssh(mut child) => {
                let _ = child.kill();
                let _ = child.wait();
            }
            Self::Server(stream) => stream.close(),
        }
    }
}

/// A server's workflow stream as the input of a bridge: a line each write.
struct Input(Arc<WorkflowStream>);

impl Write for Input {
    fn write(&mut self, line: &[u8]) -> std::io::Result<usize> {
        let text = std::str::from_utf8(line).map_err(std::io::Error::other)?;
        self.0
            .send(text)
            .map_err(|_| std::io::ErrorKind::BrokenPipe)?;
        Ok(line.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

/// The same as its output. Once closed, the error says why as ssh's stderr
/// would.
struct Output {
    stream: Arc<WorkflowStream>,
    line: Vec<u8>,
    read: usize,
}

impl Read for Output {
    fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
        if self.read == self.line.len() {
            let line = self
                .stream
                .recv()
                .map_err(|closed| std::io::Error::other(said(&closed)))?;
            self.line = (line + "\n").into_bytes();
            self.read = 0;
        }
        let count = (&self.line[self.read..]).read(buffer)?;
        self.read += count;
        Ok(count)
    }
}

/// Why a server's stream closed, as [`ended_before_greeting`] reads it.
fn said(closed: &WorkflowsClosed) -> String {
    if closed.not_installed {
        return "gw-not-installed".into();
    }
    let mut said = vec![closed.reason.clone()];
    said.extend(closed.stderr.iter().cloned());
    said.join("\n")
}

/// A server's way to its machine's workflows.
struct Route {
    connection: Weak<Connection>,
    workflows: Arc<Workflows>,
}

type Routes = Arc<Mutex<HashMap<String, Route>>>;

/// One ssh process or server stream and who waits on it.
struct Link(Mutex<State>);

impl Link {
    fn state(&self) -> MutexGuard<'_, State> {
        self.0.lock().unwrap()
    }

    /// Ends the other end and tells everyone waiting. A request already written may
    /// have been done; one still queued was not, for the reason `why`, or
    /// else what ssh said.
    fn end(&self, why: Option<Failure>) {
        Self::end_locked(self.state(), why);
    }

    fn end_locked(mut state: MutexGuard<'_, State>, why: Option<Failure>) {
        if state.queue.take().is_none() {
            return;
        }
        state.end_watch(Watch::Unoffered);
        let why =
            why.unwrap_or_else(|| ended_before_greeting(&String::from_utf8_lossy(&state.said)));
        if let Some(greeting) = state.greeting.take() {
            let _ = greeting.try_send(Err(why.clone()));
        }
        for (_, pending) in state.pending.drain() {
            let failure = match pending.written {
                true => Failure::Lost,
                false => why.clone(),
            };
            let _ = pending.answer.try_send(Err(failure));
        }
        let end = state.end.take();
        drop(state);
        if let Some(end) = end {
            end.end();
        }
    }

    /// Queues a request. `None`: the connection had ended, nothing was sent.
    fn send(
        &self,
        id: u64,
        line: &str,
        wait: Duration,
        waiting: usize,
    ) -> Option<Result<(Receiver<Answer>, u64), Failure>> {
        let mut state = self.state();
        let queue = state.queue.clone()?;
        let (sender, answered) = sync_channel(1);
        if state.pending.len() >= waiting || queue.try_send((id, line.into())).is_err() {
            return Some(Err(Failure::Busy));
        }
        let pending = Pending {
            written: false,
            wait,
            queued: Instant::now(),
            answer: sender,
        };
        state.pending.insert(id, pending);
        state.used = Instant::now();
        Some(Ok((answered, state.received)))
    }

    /// No answer in time.
    fn give_up(&self, id: u64, received: u64, answered: &Receiver<Answer>) -> Answer {
        let mut state = self.state();
        let Some(pending) = state.pending.remove(&id) else {
            // Answered, or the connection ended, just now.
            drop(state);
            return answered.try_recv().unwrap_or(Err(Failure::Lost));
        };
        // Not a line for its whole wait: a link that may be dead is not used
        // again, also while calls overlap on it. Only one still waiting for
        // longer work keeps it.
        if state.received == received
            && pending.queued.elapsed() >= pending.wait / 2
            && !state
                .pending
                .values()
                .any(|other| other.wait > pending.wait)
        {
            Self::end_locked(state, None);
        }
        Err(match pending.written {
            true => Failure::Lost,
            false => Failure::Unreachable(String::new()),
        })
    }
}

/// Reads the hello, past what a login prints, then the answers.
fn read(link: Arc<Link>, output: Box<dyn Read + Send>, limits: Limits, said: Receiver<()>) {
    let mut out = BufReader::new(output);
    let mut line = Vec::new();
    let mut greeted = false;
    let mut noise = 0;
    loop {
        line.clear();
        let bound = match greeted {
            true => limits.line,
            false => limits.noise - noise,
        };
        let read = match (&mut out)
            .take(bound as u64 + 1)
            .read_until(b'\n', &mut line)
        {
            Ok(read) => read,
            Err(error) => {
                let why = error.to_string();
                link.state().said.extend_from_slice(why.as_bytes());
                break;
            }
        };
        if read > bound {
            return link.end(Some(Failure::Incompatible(None)));
        }
        if line.last() != Some(&b'\n') {
            break;
        }
        if !greeted {
            match greeting(&line) {
                Some(Ok(())) => {
                    greeted = true;
                    let mut state = link.state();
                    state.used = Instant::now();
                    // Asked before any request: nothing read after it is
                    // older than the watch.
                    if offers_watch(&line) {
                        state.watch = Watch::Off;
                        state.ask_watch();
                    }
                    if let Some(greeting) = state.greeting.take() {
                        let _ = greeting.try_send(Ok(()));
                    }
                }
                Some(Err(failure)) => return link.end(Some(failure)),
                None => noise += read,
            }
            continue;
        }
        // A note answers nothing: it is no sign that requests are.
        if let Some((id, note)) = note(&line) {
            let mut state = link.state();
            if let Some(note) = note
                && state.watch == Watch::On(id)
            {
                match note {
                    Note::Ended => state.end_watch(Watch::Off),
                    note => state.watchers.tell(&note),
                }
            }
            continue;
        }
        let answer = answer(&line);
        let mut state = link.state();
        // The watch's own answer is no more a sign than its notes.
        if let Some((id, result)) = &answer
            && state.watch == Watch::Asked(*id)
        {
            let id = *id;
            if result
                .as_ref()
                .is_ok_and(|result| result["watching"] == true)
            {
                state.watch = Watch::On(id);
                state.watchers.on.store(true, Ordering::SeqCst);
                state.watchers.tell(&Note::Watching);
            } else {
                // A service that is not running may be started later.
                state.watch = match result {
                    Err(Failure::NotRunning(_)) => Watch::Off,
                    _ => Watch::Refused,
                };
            }
            continue;
        }
        state.received += 1;
        let Some((id, result)) = answer else {
            continue;
        };
        if let Some(pending) = state.pending.remove(&id) {
            state.used = Instant::now();
            let answered = matches!(result, Ok(_) | Err(Failure::Service(_)));
            let _ = pending.answer.try_send(result);
            // A service that was away is watched again once it answers.
            if answered {
                state.ask_watch();
            }
        }
    }
    // What ssh said last may still be on its way.
    let _ = said.recv_timeout(Duration::from_millis(500));
    link.end(None);
}

/// Writes the queued requests, and ends a connection that is unused or whose
/// ssh has gone while something it left behind holds its pipes open.
fn keep(
    link: Arc<Link>,
    queue: Receiver<(u64, String)>,
    mut input: Box<dyn Write + Send>,
    idle: Duration,
) {
    let mut gone = 0;
    loop {
        match queue.recv_timeout(TICK.min(idle)) {
            Ok((id, line)) => {
                // One given up on while queued is not sent after all.
                let mut state = link.state();
                let watch = state.watch == Watch::Asked(id);
                match state.pending.get_mut(&id) {
                    Some(pending) => pending.written = true,
                    None if watch => {}
                    None => continue,
                }
                drop(state);
                if input.write_all(line.as_bytes()).is_err() {
                    return link.end(None);
                }
            }
            Err(RecvTimeoutError::Disconnected) => return,
            Err(RecvTimeoutError::Timeout) => {
                let mut state = link.state();
                let exited = match &mut state.end {
                    Some(End::Ssh(child)) => matches!(child.try_wait(), Ok(Some(_))),
                    _ => false,
                };
                if exited {
                    // A moment's grace for what is still to be read.
                    gone += 1;
                    if gone > 2 {
                        return Link::end_locked(state, None);
                    }
                } else if state.greeting.is_none()
                    && state.pending.is_empty()
                    && state.used.elapsed() >= idle
                    // A watched link waits for notes while a view does.
                    && !(matches!(state.watch, Watch::On(_)) && state.watchers.wanted())
                {
                    return Link::end_locked(state, None);
                }
            }
        }
    }
}

/// Keeps the end of stderr, so that ssh never blocks writing it.
fn drain(link: Arc<Link>, mut stderr: ChildStderr, _done: SyncSender<()>) {
    let mut chunk = [0; 4096];
    while let Ok(read @ 1..) = stderr.read(&mut chunk) {
        let mut state = link.state();
        state.said.extend_from_slice(&chunk[..read]);
        let extra = state.said.len().saturating_sub(STDERR_TAIL);
        state.said.drain(..extra);
    }
}

/// The connection to one machine, and how the last try at it went.
#[derive(Default)]
struct Slot {
    tries: AtomicU64,
    last: Mutex<Option<Result<Arc<Link>, Failure>>>,
}

pub(super) struct Bridges {
    /// The ssh to run; `None`: the system's, looked for at each start.
    pub program: Option<PathBuf>,
    pub limits: Limits,
    slots: Mutex<HashMap<Target, Arc<Slot>>>,
    watchers: Mutex<HashMap<Target, Arc<Watchers>>>,
    live: Mutex<Live>,
    routes: Routes,
}

/// The connections that exist, and whether more may.
#[derive(Default)]
struct Live {
    closed: bool,
    links: Vec<Weak<Link>>,
}

impl Bridges {
    pub fn new(program: Option<PathBuf>) -> Self {
        Self {
            program,
            limits: Limits::default(),
            slots: Mutex::default(),
            watchers: Mutex::default(),
            live: Mutex::default(),
            routes: Routes::default(),
        }
    }

    /// As long as the local call waits for the same request.
    pub fn wait(&self, method: &str, params: &Value) -> Duration {
        patience(method, params).min(self.limits.answer)
    }

    pub fn call_on<T: serde::de::DeserializeOwned>(
        &self,
        target: &Target,
        method: &str,
        params: Value,
    ) -> Result<T, CallError> {
        match target {
            Target::Local => call(method, params).map_err(CallError::Local),
            _ => self
                .request(target, method, &params)
                .and_then(|value| serde_json::from_value(value).map_err(|_| Failure::Invalid))
                .map_err(CallError::Remote),
        }
    }

    /// Several requests of one machine, answered in the order asked: each
    /// batch of [`AT_ONCE`] is queued before any of it is waited for. Once the
    /// connection fails, what is left is not sent.
    pub fn call_all(&self, target: &Target, calls: &[(&str, Value)]) -> Vec<Answer> {
        let mut down: Option<Failure> = None;
        // Why what comes after `failure` is not sent, unless it was of its
        // own request alone.
        let ends = |failure: &Failure| match failure {
            Failure::Busy | Failure::TooLarge | Failure::Service(_) | Failure::Invalid => None,
            Failure::Lost => Some(Failure::Unreachable(String::new())),
            failure => Some(failure.clone()),
        };
        let mut answers = Vec::with_capacity(calls.len());
        for batch in calls.chunks(AT_ONCE) {
            let sent: Vec<_> = batch
                .iter()
                .map(|(method, params)| {
                    if let Some(failure) = &down {
                        return Err(failure.clone());
                    }
                    let sent = self.send(target, method, params);
                    sent.inspect_err(|failure| down = ends(failure))
                })
                .collect();
            for sent in sent {
                let answer = sent.and_then(Sent::answer);
                if let Err(failure) = &answer {
                    down = ends(failure).or(down);
                }
                answers.push(answer);
            }
        }
        answers
    }

    /// Let the workflows of the machine `key` names go over `connection`, to
    /// its server, for as long as the route lives.
    pub fn offer(&self, key: &str, connection: &Arc<Connection>) -> ServerRoute {
        let workflows = Arc::new(Workflows::default());
        let route = Route {
            connection: Arc::downgrade(connection),
            workflows: workflows.clone(),
        };
        self.routes.lock().unwrap().insert(key.into(), route);
        ServerRoute {
            key: key.into(),
            routes: self.routes.clone(),
            workflows,
        }
    }

    /// The notes of `target`'s runs, while its bridge watches them. The watch
    /// is asked for on whichever connection is up while anything receives.
    pub fn subscribe(&self, target: &Target) -> async_channel::Receiver<Note> {
        let (view, notes) = async_channel::unbounded();
        self.watchers_of(target).views.lock().unwrap().push(view);
        notes
    }

    /// Whether `target`'s bridge tells of its changes now.
    pub fn watching(&self, target: &Target) -> bool {
        self.watchers_of(target).on.load(Ordering::SeqCst)
    }

    fn watchers_of(&self, target: &Target) -> Arc<Watchers> {
        let mut all = self.watchers.lock().unwrap();
        all.entry(target.clone()).or_default().clone()
    }

    /// Which connection to `target` this is; 0 before the first.
    pub fn connection(&self, target: &Target) -> u64 {
        let slots = self.slots.lock().unwrap();
        slots
            .get(target)
            .map_or(0, |slot| slot.tries.load(Ordering::SeqCst))
    }

    /// End every ssh, also one still logging in, and start no other.
    pub fn close(&self) {
        let links = {
            let mut live = self.live.lock().unwrap();
            live.closed = true;
            std::mem::take(&mut live.links)
        };
        for link in links.iter().filter_map(Weak::upgrade) {
            link.end(None);
        }
    }

    fn request(&self, target: &Target, method: &str, params: &Value) -> Answer {
        self.send(target, method, params)?.answer()
    }

    /// Queues one request, connecting when needed.
    fn send(&self, target: &Target, method: &str, params: &Value) -> Result<Sent, Failure> {
        let id = next_id();
        let line = request_line(id, method, params)?;
        // Connecting counts in the request's patience.
        let wait = self.wait(method, params);
        let asked = Instant::now();
        // A connection can end between being found and being used. Nothing
        // was sent then, so one more is tried.
        for _ in 0..2 {
            let link = self.link(target)?;
            let left = wait.saturating_sub(asked.elapsed());
            if left.is_zero() {
                break;
            }
            let Some(sent) = link.send(id, &line, wait, self.limits.waiting) else {
                continue;
            };
            let (answered, received) = sent?;
            return Ok(Sent {
                link,
                id,
                answered,
                received,
                wait,
                asked,
            });
        }
        Err(Failure::Unreachable(String::new()))
    }

    /// The open connection to `login`, made when there is none.
    fn link(&self, target: &Target) -> Result<Arc<Link>, Failure> {
        let slot = self
            .slots
            .lock()
            .unwrap()
            .entry(target.clone())
            .or_default()
            .clone();
        let tries = slot.tries.load(Ordering::SeqCst);
        let mut last = slot.last.lock().unwrap();
        match &*last {
            Some(Ok(link)) if link.state().queue.is_some() => return Ok(link.clone()),
            // The try this call waited for failed: it failed for it too.
            Some(Err(failure)) if slot.tries.load(Ordering::SeqCst) != tries => {
                return Err(failure.clone());
            }
            _ => {}
        }
        let opened = self.open(target);
        slot.tries.fetch_add(1, Ordering::SeqCst);
        *last = Some(opened.clone());
        opened
    }

    /// Opens a link and waits for the bridge's hello: through the machine's
    /// server where one is offered now, else over ssh. A server that fails
    /// before the hello was sent nothing, so ssh may still answer.
    fn open(&self, target: &Target) -> Result<Arc<Link>, Failure> {
        if self.live.lock().unwrap().closed {
            return Err(Failure::Unreachable(String::new()));
        }
        let server = target.machine_key().and_then(|key| {
            let routes = self.routes.lock().unwrap();
            let route = routes.get(&key)?;
            Some((route.connection.upgrade()?, route.workflows.clone()))
        });
        let server =
            server.map(|(connection, workflows)| self.through(target, connection, workflows));
        match (server, target) {
            (Some(Ok(link)), _) => Ok(link),
            (_, Target::Ssh(login)) => {
                let pipes = self.ssh(login)?;
                self.start(target, pipes, self.limits.hello)
            }
            (Some(Err(failure)), _) => Err(failure),
            (None, _) => Err(Failure::NoServer),
        }
    }

    /// A link over a workflow stream of the server at the end of
    /// `connection`.
    fn through(
        &self,
        target: &Target,
        connection: Arc<Connection>,
        workflows: Arc<Workflows>,
    ) -> Result<Arc<Link>, Failure> {
        // Where ssh would answer, a server is not waited for long.
        let wait = match target {
            Target::Ssh(_) => self.limits.server,
            _ => self.limits.hello,
        };
        let asked = Instant::now();
        let (opened, stream) = sync_channel(1);
        // A stream that opens too late is dropped, which closes it.
        std::thread::spawn(move || opened.send(workflows.open(&connection)));
        let stream = stream
            .recv_timeout(wait)
            .map_err(|_| Failure::Unreachable(String::new()))?
            .map_err(|closed| ended_before_greeting(&said(&closed)))?;
        let stream = Arc::new(stream);
        let pipes = Pipes {
            input: Box::new(Input(stream.clone())),
            output: Box::new(Output {
                stream: stream.clone(),
                line: Vec::new(),
                read: 0,
            }),
            errors: None,
            end: End::Server(stream),
        };
        self.start(target, pipes, wait.saturating_sub(asked.elapsed()))
    }

    /// Starts the system's ssh.
    fn ssh(&self, login: &SshTarget) -> Result<Pipes, Failure> {
        let program = self
            .program
            .clone()
            .or_else(|| pi_rpc::find_program("ssh"))
            .unwrap_or_else(|| "ssh".into());
        let mut command = pi_rpc::command(program);
        command
            .args(ssh_arguments(login))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            // Out of the terminal's process group, as the app's other ssh.
            .process_group(0);
        let mut child = command
            .spawn()
            .map_err(|error| Failure::Unreachable(format!("ssh could not be started: {error}")))?;
        Ok(Pipes {
            input: Box::new(child.stdin.take().expect("piped")),
            output: Box::new(child.stdout.take().expect("piped")),
            errors: child.stderr.take(),
            end: End::Ssh(child),
        })
    }

    /// Runs a link over `pipes` and waits for its hello.
    fn start(&self, target: &Target, pipes: Pipes, hello: Duration) -> Result<Arc<Link>, Failure> {
        let closed = || Failure::Unreachable(String::new());
        let Pipes {
            input,
            output,
            errors,
            end,
        } = pipes;
        let (queue, queued) = sync_channel(self.limits.waiting);
        let (greeting, greeted) = sync_channel(1);
        let (said, all_said) = sync_channel(0);
        let link = Arc::new(Link(Mutex::new(State {
            queue: Some(queue),
            greeting: Some(greeting),
            pending: HashMap::new(),
            end: Some(end),
            said: Vec::new(),
            received: 0,
            used: Instant::now(),
            watch: Watch::Unoffered,
            watchers: self.watchers_of(target),
        })));
        {
            let mut live = self.live.lock().unwrap();
            if live.closed {
                drop(live);
                link.end(None);
                return Err(closed());
            }
            live.links.retain(|link| link.strong_count() > 0);
            live.links.push(Arc::downgrade(&link));
        }
        let limits = self.limits;
        match errors {
            Some(errors) => {
                let shared = link.clone();
                std::thread::spawn(move || drain(shared, errors, said));
            }
            // Nothing else will be said: the reader need not wait for it.
            None => drop(said),
        }
        let shared = link.clone();
        std::thread::spawn(move || read(shared, output, limits, all_said));
        let shared = link.clone();
        std::thread::spawn(move || keep(shared, queued, input, limits.idle));
        let hello = greeted.recv_timeout(hello).or_else(|_| {
            // Ending it tells why, unless it was greeted or ended just now.
            link.end(None);
            greeted.recv()
        });
        match hello {
            Ok(Ok(())) => Ok(link),
            Ok(Err(failure)) => Err(failure),
            Err(_) => Err(closed()),
        }
    }
}

impl Drop for Bridges {
    fn drop(&mut self) {
        self.close();
    }
}

/// The app's connections. ssh also ends with the app: its input closes.
pub(super) fn shared() -> Arc<Bridges> {
    // Unit tests never reach another machine.
    static SHARED: LazyLock<Arc<Bridges>> = LazyLock::new(|| {
        let ssh = cfg!(test).then(|| "/nonexistent-ssh".into());
        Arc::new(Bridges::new(ssh))
    });
    SHARED.clone()
}
