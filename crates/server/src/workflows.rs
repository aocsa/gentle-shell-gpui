//! `workflows_open`, `workflows_input` and `workflows_close`: a client
//! talks to this machine's workflow service through this machine's own
//! `gentle-workflows bridge`, started here as the app starts it over SSH
//! (`gentle_core::workflows::bridge::BRIDGE_COMMAND`), directly and with
//! nothing the client chooses. Its lines are passed on unchanged, both
//! ways, and never read. Ending it affects no workflow run.
//!
//! Each stream has a thread that starts the bridge, watches it and stops it,
//! one that writes its input, one that reads its output and one that keeps
//! the end of its stderr, so a slow bridge or a slow client holds up only
//! its own stream. Memory is bounded both ways: the input not yet written
//! (`wire::workflows_fits`), and the output, read only while the client is
//! within [`WINDOW`] of what was sent.

use std::ffi::OsString;
use std::io::{BufRead as _, BufReader, Read, Write as _};
use std::path::Path;
use std::process::{Child, ChildStdin, ChildStdout, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use pi_rpc::StderrTail;
use pi_rpc::remote::relay::{self as wire, WorkflowsClosed};
use pi_rpc::remote::{Connection, LINE_LIMIT};

use crate::host::{WAIT_STEP, WINDOW};

const NO_STREAM: &str = "there is no such workflow stream";

/// How often a bridge is checked for its end.
const POLL: Duration = Duration::from_millis(20);

/// How long what a bridge said may still come once it ended.
const DRAIN_GRACE: Duration = Duration::from_millis(500);

/// How long a bridge asked to stop has before it is killed.
const STOP_GRACE: Duration = Duration::from_secs(2);

/// The most bytes of one stderr line read before the rest is dropped.
const STDERR_LINE: usize = 4 * 1024;

/// The workflow bridges running for clients.
#[derive(Default)]
pub struct Streams {
    open: Mutex<Vec<Open>>,
    serial: AtomicU64,
    stopping: AtomicBool,
}

/// One stream, listed until its bridge is gone and its client told.
struct Open {
    client: u64,
    id: String,
    serial: u64,
    /// It was told to end: it no longer counts as the client's.
    ending: bool,
    link: Arc<Link>,
    /// The lines for the bridge's input.
    input: mpsc::Sender<String>,
}

impl Open {
    /// Whether its client has not been told yet that it closed.
    fn live(&self) -> bool {
        *self.link.live.lock().unwrap()
    }

    fn end(&mut self, why: &'static str) {
        self.ending = true;
        self.link.abandoned.store(true, Ordering::SeqCst);
        let _ = self.link.end.send(why);
    }
}

/// What a stream's threads share.
struct Link {
    id: String,
    connection: Arc<Connection>,
    /// The client's turn to be sent a large message (`Client::exec_turn`).
    turn: Arc<Mutex<()>>,
    /// Tells the thread watching the bridge to stop it, and why.
    end: mpsc::Sender<&'static str>,
    /// Whoever asked for the stream no longer wants what it says.
    abandoned: AtomicBool,
    /// The output reader waits for the client to catch up.
    holding: AtomicBool,
    /// Lines and bytes of input not yet written to the bridge.
    waiting: Mutex<(usize, usize)>,
    /// `false` once `workflows_closed` is sent: nothing follows it.
    live: Mutex<bool>,
}

impl Link {
    fn send(&self, message: &serde_json::Value) {
        let live = self.live.lock().unwrap();
        if *live {
            let _ = self.connection.send(message);
        }
    }

    fn close(&self, closed: &WorkflowsClosed) {
        let mut live = self.live.lock().unwrap();
        *live = false;
        let _ = self
            .connection
            .send(&wire::workflows_closed(&self.id, closed));
    }
}

impl Streams {
    /// Start this machine's workflow bridge as stream `id` of client
    /// `client`, answering on `connection`: `workflows_opened`, then each
    /// line it writes (`workflows_output`) and each line it took
    /// (`workflows_taken`), and `workflows_closed` last. Why not, when the
    /// client has a stream open or the server is stopping.
    pub fn open(
        self: &Arc<Self>,
        client: u64,
        id: &str,
        connection: Arc<Connection>,
        turn: Arc<Mutex<()>>,
    ) -> Result<(), String> {
        let mut open = self.open.lock().unwrap();
        if self.stopping.load(Ordering::SeqCst) {
            return Err("the server is stopping".into());
        }
        if open
            .iter()
            .any(|o| o.client == client && !o.ending && o.live())
        {
            return Err("a workflow stream is already open".into());
        }
        let serial = self.serial.fetch_add(1, Ordering::SeqCst);
        let (end, ended) = mpsc::channel();
        let (input, lines) = mpsc::channel();
        let link = Arc::new(Link {
            id: id.to_string(),
            connection,
            turn,
            end,
            abandoned: AtomicBool::new(false),
            holding: AtomicBool::new(false),
            waiting: Mutex::default(),
            live: Mutex::new(true),
        });
        let (streams, watched) = (self.clone(), link.clone());
        std::thread::Builder::new()
            .name("workflows".into())
            .spawn(move || {
                let closed = run(&watched, &ended, lines);
                watched.close(&closed);
                streams.open.lock().unwrap().retain(|o| o.serial != serial);
            })
            .map_err(|error| format!("could not start the workflow bridge: {error}"))?;
        open.push(Open {
            client,
            id: id.to_string(),
            serial,
            ending: false,
            link,
            input,
        });
        Ok(())
    }

    /// Give client `client`'s bridge `id` a line, never waiting for it: past
    /// what may wait for the bridge ([`wire::workflows_fits`]), the stream
    /// is closed instead. A line for a stream on its way out is dropped:
    /// `workflows_closed` says it ended.
    pub fn input(&self, client: u64, id: &str, line: String) -> Result<(), String> {
        self.with(client, id, |open| {
            let mut waiting = open.link.waiting.lock().unwrap();
            let (lines, bytes) = *waiting;
            if !wire::workflows_fits(lines, bytes, line.len()) {
                drop(waiting);
                open.end("the client sent more than the workflow bridge had taken");
                return;
            }
            *waiting = (lines + 1, bytes + line.len());
            drop(waiting);
            // Gone only with a bridge that is ending, which the client hears.
            let _ = open.input.send(line);
        })
    }

    /// Stop client `client`'s bridge `id` (`workflows_closed` follows).
    pub fn close(&self, client: u64, id: &str) -> Result<(), String> {
        self.with(client, id, |open| open.end("closed by the client"))
    }

    /// Act on client `client`'s stream `id`, unless it is ending; why not
    /// when it has none by that id it wasn't told had closed.
    fn with(&self, client: u64, id: &str, act: impl FnOnce(&mut Open)) -> Result<(), String> {
        let mut open = self.open.lock().unwrap();
        let found = open
            .iter_mut()
            .filter(|o| o.client == client && o.id == id && o.live())
            .min_by_key(|o| o.ending)
            .ok_or(NO_STREAM)?;
        if !found.ending {
            act(found);
        }
        Ok(())
    }

    /// Stop the bridge of client `client`: its connection closed.
    pub fn detach(&self, client: u64) {
        for open in self.open.lock().unwrap().iter_mut() {
            if open.client == client && !open.ending {
                open.end("the client left");
            }
        }
    }

    /// Stop every bridge and start no other, waiting for them to be gone:
    /// the server's process ends next.
    pub fn stop(&self) {
        {
            let mut open = self.open.lock().unwrap();
            self.stopping.store(true, Ordering::SeqCst);
            for open in open.iter_mut().filter(|o| !o.ending) {
                open.end("the server stopped");
            }
        }
        let deadline = Instant::now() + STOP_GRACE + DRAIN_GRACE * 2;
        while !self.open.lock().unwrap().is_empty() && Instant::now() < deadline {
            std::thread::sleep(POLL);
        }
    }
}

/// Run one stream's bridge until it ends or is told to, and say why.
fn run(
    link: &Arc<Link>,
    ended: &mpsc::Receiver<&'static str>,
    lines: mpsc::Receiver<String>,
) -> WorkflowsClosed {
    if let Ok(why) = ended.try_recv() {
        return WorkflowsClosed::new(why);
    }
    let mut child = match start() {
        Ok(child) => child,
        Err(closed) => return closed,
    };
    link.send(&wire::workflows_opened(&link.id));
    let tail = Arc::new(Mutex::new(StderrTail::new()));
    // Dropped by each thread reading the bridge once it has read it all.
    let (read, all_read) = mpsc::channel::<()>();
    let started = relay(link, &mut child, lines, &tail, read);
    let mut why = None;
    let mut status = None;
    if let Err(error) = started {
        pi_rpc::kill_tree(&mut child);
        return WorkflowsClosed::new(format!("could not start the workflow bridge: {error}"));
    }
    while why.is_none() && status.is_none() {
        match ended.recv_timeout(POLL) {
            Ok(told) => why = Some(told),
            Err(_) => status = child.try_wait().ok().flatten(),
        }
    }
    if status.is_none() {
        link.abandoned.store(true, Ordering::SeqCst);
        pi_rpc::stop_tree(&mut child, STOP_GRACE);
    } else {
        // What it started still holds its pipes.
        pi_rpc::kill_tree(&mut child);
    }
    // All it said goes out before why it ended, however slow the client; a
    // process that left its group and holds a pipe isn't waited for.
    let mut quiet = Instant::now();
    while all_read.recv_timeout(POLL) != Err(RecvTimeoutError::Disconnected) {
        if let Ok(told) = ended.try_recv() {
            why = Some(told);
            link.abandoned.store(true, Ordering::SeqCst);
        }
        if link.holding.load(Ordering::SeqCst) && !link.abandoned.load(Ordering::SeqCst) {
            quiet = Instant::now();
        } else if quiet.elapsed() >= DRAIN_GRACE {
            break;
        }
    }
    match why.or_else(|| ended.try_recv().ok()) {
        Some(why) => WorkflowsClosed::new(why),
        None => WorkflowsClosed {
            reason: match status.and_then(|status| status.code()) {
                Some(code) => format!("the workflow bridge ended with exit code {code}"),
                None => "the workflow bridge was ended by a signal".into(),
            },
            stderr: tail.lock().unwrap().lines(),
            not_installed: false,
        },
    }
}

/// Start the engine's bridge as installed for this account, with what the
/// app's SSH command gives it, without a shell.
fn start() -> Result<Child, WorkflowsClosed> {
    let not_installed = || WorkflowsClosed {
        not_installed: true,
        ..WorkflowsClosed::new("gentle-workflows is not installed on this machine")
    };
    let home = crate::paths::home().ok_or_else(not_installed)?;
    let engine = home.join(".local/share/gentle-workflows/current");
    let program = engine.join("bin/gentle-workflows");
    if !executable(&program) {
        return Err(not_installed());
    }
    let mut path = OsString::from(engine.join("node/bin"));
    path.push(":");
    path.push(pi_rpc::child_path());
    let mut command = pi_rpc::command(&program);
    command
        .arg("bridge")
        .current_dir(&home)
        .env_remove("GENTLE_WORKFLOWS_HOST")
        .env("GENTLE_WORKFLOWS_HOME", home.join(".gentle-workflows"))
        .env("PATH", path)
        .env("NODE_NO_WARNINGS", "1")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    // Its own process group, so stopping it reaches what it started.
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt as _;
        command.process_group(0);
    }
    let child = command.spawn().map_err(|error| {
        WorkflowsClosed::new(format!("could not start gentle-workflows: {error}"))
    })?;
    pi_rpc::contain(&child);
    Ok(child)
}

#[cfg(unix)]
fn executable(program: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt as _;
    program
        .metadata()
        .is_ok_and(|file| file.is_file() && file.permissions().mode() & 0o111 != 0)
}

#[cfg(not(unix))]
fn executable(program: &Path) -> bool {
    program.is_file()
}

/// Start the threads that write and read `child`'s pipes.
fn relay(
    link: &Arc<Link>,
    child: &mut Child,
    lines: mpsc::Receiver<String>,
    tail: &Arc<Mutex<StderrTail>>,
    read: mpsc::Sender<()>,
) -> std::io::Result<()> {
    let (Some(stdin), Some(stdout), Some(stderr)) =
        (child.stdin.take(), child.stdout.take(), child.stderr.take())
    else {
        return Err(std::io::Error::other("its pipes are missing"));
    };
    let writing = link.clone();
    std::thread::Builder::new()
        .name("workflows-input".into())
        .spawn(move || write(&writing, stdin, &lines))?;
    let (reading, output_read) = (link.clone(), read.clone());
    std::thread::Builder::new()
        .name("workflows-output".into())
        .spawn(move || {
            output(&reading, stdout);
            drop(output_read);
        })?;
    let tail = tail.clone();
    std::thread::Builder::new()
        .name("workflows-errors".into())
        .spawn(move || {
            errors(stderr, &tail);
            drop(read);
        })?;
    Ok(())
}

/// Write each line to the bridge, saying when it took it, until the stream
/// ends or the bridge stops reading.
fn write(link: &Link, mut stdin: ChildStdin, lines: &mpsc::Receiver<String>) {
    for mut line in lines {
        let bytes = line.len();
        line.push('\n');
        if link.abandoned.load(Ordering::SeqCst) || stdin.write_all(line.as_bytes()).is_err() {
            return;
        }
        {
            let mut waiting = link.waiting.lock().unwrap();
            *waiting = (waiting.0 - 1, waiting.1 - bytes);
        }
        link.send(&wire::workflows_taken(&link.id, bytes));
    }
}

/// Pass on each line the bridge writes, reading the next only once the
/// client has caught up, until its output ends or a line can't be passed on.
fn output(link: &Link, stdout: ChildStdout) {
    let mut out = BufReader::new(stdout);
    let too_long = "the workflow bridge wrote a line too long to pass on";
    loop {
        let mut line = Vec::new();
        let read = (&mut out)
            .take(LINE_LIMIT as u64 + 1)
            .read_until(b'\n', &mut line);
        let Ok(read) = read else { return };
        if read > LINE_LIMIT {
            let _ = link.end.send(too_long);
            return;
        }
        // A last line without its end is not one.
        if line.pop() != Some(b'\n') {
            return;
        }
        let Ok(line) = String::from_utf8(line) else {
            let _ = link
                .end
                .send("the workflow bridge wrote a line that isn't UTF-8");
            return;
        };
        let Some(message) = wire::workflows_output(&link.id, line) else {
            let _ = link.end.send(too_long);
            return;
        };
        // One large message at a time, once the client caught up, as an
        // exec's answer goes: never past the connection's bound.
        link.holding.store(true, Ordering::SeqCst);
        {
            let _turn = link.turn.lock().unwrap();
            while link.connection.unsent() > WINDOW
                && !link.abandoned.load(Ordering::SeqCst)
                && !link.connection.incoming().is_closed()
            {
                std::thread::sleep(WAIT_STEP);
            }
            if link.abandoned.load(Ordering::SeqCst) {
                return;
            }
            link.send(&message);
        }
        link.holding.store(false, Ordering::SeqCst);
    }
}

/// Keep the end of what the bridge writes to stderr, cleaned, so it never
/// waits writing it.
fn errors(mut stderr: impl Read, tail: &Mutex<StderrTail>) {
    let mut chunk = [0; 4096];
    let mut line = Vec::new();
    let keep = |line: &mut Vec<u8>| {
        tail.lock()
            .unwrap()
            .push(&clean(&String::from_utf8_lossy(line)));
        line.clear();
    };
    while let Ok(read @ 1..) = stderr.read(&mut chunk) {
        for &byte in &chunk[..read] {
            if byte == b'\n' {
                keep(&mut line);
            } else if line.len() < STDERR_LINE {
                line.push(byte);
            }
        }
    }
    keep(&mut line);
}

/// `line` without characters that could rewrite a terminal or reorder text.
fn clean(line: &str) -> String {
    line.chars()
        .map(|c| match c {
            '\u{61c}' | '\u{200e}' | '\u{200f}' | '\u{202a}'..='\u{202e}' => ' ',
            '\u{2066}'..='\u{2069}' => ' ',
            c if c.is_control() => ' ',
            c => c,
        })
        .collect()
}
