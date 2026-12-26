//! The client end of a workflow stream (`workflows_open`):
//! the `gentle-workflows bridge` of the machine at the other end of a
//! [`Connection`] to its `gentle-shell-server`, used as the pipes of a
//! bridge run over `ssh` are: lines in, lines out, until it closes.
//!
//! Whoever reads the connection hands every message to
//! [`Workflows::deliver`] and calls [`Workflows::lost`] once the connection
//! ends, as for [`super::Execs`]. Ask only a server whose `hello` says it
//! relays workflows ([`super::plain::runs_workflows`]).
//!
//! What became of a line: [`WorkflowStream::send`]'s `Err` says it was not
//! sent. After `Ok` it may have reached the service whatever happens next,
//! and is never to be sent again by itself, here or over another path.

use std::collections::{HashMap, VecDeque};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::Duration;

use serde_json::Value;

use super::Connection;
use super::exec::LOST;
use super::relay::{self as wire, WORKFLOWS_LINE_LIMIT, WorkflowsClosed};

/// How long a server has to answer `workflows_open`.
const OPEN_WAIT: Duration = Duration::from_secs(30);

/// The most bytes of lines not read yet a stream keeps; past it, it closes.
const UNREAD_LIMIT: usize = 64 * 1024 * 1024;

/// What every stream's id starts with.
const PREFIX: &str = "workflows-";

/// Why a line was not sent.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NotSent {
    /// It is over [`WORKFLOWS_LINE_LIMIT`], or is more than one line.
    BadLine,
    /// The stream had closed.
    Closed(WorkflowsClosed),
}

/// The workflow streams one machine connection has.
#[derive(Default)]
pub struct Workflows {
    next: AtomicU64,
    streams: Arc<Mutex<Registry>>,
}

#[derive(Default)]
struct Registry {
    open: HashMap<String, Arc<Shared>>,
    /// The connection ended ([`Workflows::lost`]).
    lost: bool,
}

struct Shared {
    id: String,
    connection: Arc<Connection>,
    state: Mutex<State>,
    changed: Condvar,
}

#[derive(Default)]
struct State {
    opened: bool,
    /// Lines received and not read, and their bytes.
    lines: VecDeque<String>,
    unread: usize,
    /// Lines and bytes sent that the bridge has not taken.
    waiting: (usize, usize),
    closed: Option<WorkflowsClosed>,
}

/// One open stream. Share it between a thread that sends and one that reads;
/// dropping it closes it.
pub struct WorkflowStream {
    shared: Arc<Shared>,
    streams: Arc<Mutex<Registry>>,
}

impl Workflows {
    /// Start the workflow bridge of the machine `connection` reaches and
    /// wait, blocking, for it. An `Err` says why it didn't start: nothing
    /// can have been sent to it.
    pub fn open(&self, connection: &Arc<Connection>) -> Result<WorkflowStream, WorkflowsClosed> {
        self.open_within(connection, OPEN_WAIT)
    }

    fn open_within(
        &self,
        connection: &Arc<Connection>,
        wait: Duration,
    ) -> Result<WorkflowStream, WorkflowsClosed> {
        let shared = Arc::new(Shared {
            id: format!("{PREFIX}{}", self.next.fetch_add(1, Ordering::Relaxed) + 1),
            connection: connection.clone(),
            state: Mutex::default(),
            changed: Condvar::new(),
        });
        {
            let mut streams = self.streams.lock().unwrap();
            if streams.lost {
                return Err(WorkflowsClosed::new(LOST));
            }
            streams.open.insert(shared.id.clone(), shared.clone());
        }
        // Dropped on every failure below, which closes and forgets it.
        let stream = WorkflowStream {
            shared,
            streams: self.streams.clone(),
        };
        let shared = &stream.shared;
        if let Err(error) = connection.send(&wire::workflows_open(&shared.id)) {
            // Nothing to take back.
            shared.end(WorkflowsClosed::new("not asked"));
            return Err(WorkflowsClosed::new(format!(
                "could not ask for the workflow bridge: {error:#}"
            )));
        }
        let (state, _) = shared
            .changed
            .wait_timeout_while(shared.state.lock().unwrap(), wait, |state| {
                !state.opened && state.closed.is_none()
            })
            .unwrap();
        if state.opened {
            drop(state);
            return Ok(stream);
        }
        let closed = state.closed.clone().unwrap_or_else(|| {
            WorkflowsClosed::new(format!(
                "the machine didn't answer within {} ms",
                wait.as_millis()
            ))
        });
        drop(state);
        Err(closed)
    }

    /// Take `message` when it is about a workflow stream; whether it was.
    pub fn deliver(&self, message: &Value) -> bool {
        let id = message["id"].as_str().unwrap_or_default();
        let kind = message["type"].as_str().unwrap_or_default();
        match kind {
            "workflows_opened" | "workflows_output" | "workflows_taken" | "workflows_closed" => {}
            "error" if id.starts_with(PREFIX) => {}
            _ => return false,
        }
        // One nobody has any more is dropped.
        let Some(shared) = self.streams.lock().unwrap().open.get(id).cloned() else {
            return true;
        };
        let mut state = shared.state.lock().unwrap();
        match kind {
            "workflows_opened" => state.opened = true,
            "workflows_output" => {
                let Some(line) = message["line"].as_str() else {
                    return true;
                };
                if state.closed.is_some() {
                    return true;
                }
                if !state.lines.is_empty() && state.unread + line.len() > UNREAD_LIMIT {
                    drop(state);
                    shared.abandon("the workflow bridge's lines were not read");
                    return true;
                }
                state.unread += line.len();
                state.lines.push_back(line.to_string());
            }
            "workflows_taken" => {
                let bytes = message["bytes"].as_u64().unwrap_or(0) as usize;
                let (lines, waiting) = state.waiting;
                state.waiting = (lines.saturating_sub(1), waiting.saturating_sub(bytes));
            }
            "workflows_closed" => {
                state
                    .closed
                    .get_or_insert_with(|| WorkflowsClosed::parse(message));
            }
            // The server refused to open it, or a line: it is over. Once
            // over, an error asks nothing more (it would be answered by
            // another).
            _ if state.closed.is_none() => {
                let why = message["message"].as_str().unwrap_or("refused");
                state.closed = Some(WorkflowsClosed::new(why));
                if state.opened {
                    let _ = shared.connection.send(&wire::workflows_close(id));
                }
            }
            _ => {}
        }
        drop(state);
        shared.changed.notify_all();
        true
    }

    /// The connection ended: every stream closes now, and every later
    /// [`Self::open`] fails without asking.
    pub fn lost(&self) {
        let mut streams = self.streams.lock().unwrap();
        streams.lost = true;
        for shared in streams.open.values() {
            shared.end(WorkflowsClosed::new(LOST));
        }
    }
}

impl Shared {
    /// Close it here, when it is not closed yet; whether it was not.
    fn end(&self, closed: WorkflowsClosed) -> bool {
        let mut state = self.state.lock().unwrap();
        let ending = state.closed.is_none();
        state.closed.get_or_insert(closed);
        drop(state);
        self.changed.notify_all();
        ending
    }

    /// Close it here and tell the server, dropping the lines not read.
    fn abandon(&self, why: &str) {
        if self.end(WorkflowsClosed::new(why)) {
            let _ = self.connection.send(&wire::workflows_close(&self.id));
        }
        let mut state = self.state.lock().unwrap();
        state.lines.clear();
        state.unread = 0;
    }

    fn wait<'a>(&self, state: MutexGuard<'a, State>) -> MutexGuard<'a, State> {
        self.changed.wait(state).unwrap()
    }
}

impl WorkflowStream {
    /// Send `line` (with or without its new line) to the bridge, waiting
    /// while it has not taken what was sent before.
    pub fn send(&self, line: &str) -> Result<(), NotSent> {
        let line = line.strip_suffix('\n').unwrap_or(line);
        if line.len() > WORKFLOWS_LINE_LIMIT || line.contains('\n') {
            return Err(NotSent::BadLine);
        }
        let shared = &self.shared;
        let mut state = shared.state.lock().unwrap();
        loop {
            if let Some(closed) = &state.closed {
                return Err(NotSent::Closed(closed.clone()));
            }
            let (lines, bytes) = state.waiting;
            if wire::workflows_fits(lines, bytes, line.len()) {
                state.waiting = (lines + 1, bytes + line.len());
                break;
            }
            state = shared.wait(state);
        }
        // Still locked: lines leave in the order they were counted. Sending
        // never waits.
        shared
            .connection
            .send(&wire::workflows_input(&shared.id, line))
            .map_err(|_| NotSent::Closed(WorkflowsClosed::new(LOST)))
    }

    /// The bridge's next line, without its new line, waiting for one; once
    /// the stream closed and every line before was read, why it closed.
    pub fn recv(&self) -> Result<String, WorkflowsClosed> {
        let mut state = self.shared.state.lock().unwrap();
        loop {
            if let Some(line) = state.lines.pop_front() {
                state.unread -= line.len();
                return Ok(line);
            }
            if let Some(closed) = &state.closed {
                return Err(closed.clone());
            }
            state = self.shared.wait(state);
        }
    }

    /// Stop the bridge. A send or a read waiting ends at once.
    pub fn close(&self) {
        self.shared.abandon("closed by the client");
    }
}

impl Drop for WorkflowStream {
    fn drop(&mut self) {
        self.close();
        self.streams.lock().unwrap().open.remove(&self.shared.id);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::remote::Stream;
    use serde_json::json;
    use std::net::{TcpListener, TcpStream};

    /// A client's connection and the server's end of it.
    fn pair() -> (Arc<Connection>, Connection) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let client = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
        let (server, _) = listener.accept().unwrap();
        (
            Arc::new(Connection::plain(Stream::Tcp(client), "server".into()).unwrap()),
            Connection::plain(Stream::Tcp(server), "client".into()).unwrap(),
        )
    }

    /// The app's reader; the messages it did not take, once the connection
    /// closes.
    fn read(
        connection: &Connection,
        workflows: &Arc<Workflows>,
    ) -> std::thread::JoinHandle<Vec<Value>> {
        let (incoming, workflows) = (connection.incoming(), workflows.clone());
        std::thread::spawn(move || {
            let mut others = Vec::new();
            while let Ok(message) = incoming.recv_blocking() {
                if !workflows.deliver(&message) {
                    others.push(message);
                }
            }
            workflows.lost();
            others
        })
    }

    fn heard(server: &Connection) -> Value {
        crate::remote::plain::first_message(server, Duration::from_secs(10)).expect("a message")
    }

    fn silent(server: &Connection) {
        std::thread::sleep(Duration::from_millis(300));
        assert_eq!(server.incoming().try_recv().ok(), None);
    }

    /// A client with a stream the server said it opened.
    fn opened() -> (
        Arc<Connection>,
        Connection,
        Arc<Workflows>,
        Arc<WorkflowStream>,
        String,
    ) {
        let (client, server) = pair();
        let workflows = Arc::new(Workflows::default());
        let _reader = read(&client, &workflows);
        let opening = {
            let (client, workflows) = (client.clone(), workflows.clone());
            std::thread::spawn(move || workflows.open(&client))
        };
        let open = heard(&server);
        let id = open["id"].as_str().unwrap().to_string();
        assert_eq!(open, json!({"type": "workflows_open", "id": id}));
        server.send(&wire::workflows_opened(&id)).unwrap();
        let stream = Arc::new(opening.join().unwrap().unwrap());
        (client, server, workflows, stream, id)
    }

    fn output(id: &str, line: &str) -> Value {
        wire::workflows_output(id, line.into()).unwrap()
    }

    #[test]
    fn lines_go_both_ways_until_the_server_closes_the_stream() {
        let (_client, server, _workflows, stream, id) = opened();
        stream.send("{\"id\":1}\n").unwrap();
        stream.send("two").unwrap();
        for line in ["{\"id\":1}", "two"] {
            assert_eq!(
                heard(&server),
                json!({"type": "workflows_input", "id": id, "line": line})
            );
        }
        let closed = WorkflowsClosed {
            reason: "the workflow bridge ended with exit code 3".into(),
            stderr: vec!["boom".into()],
            not_installed: false,
        };
        server.send(&output(&id, "a")).unwrap();
        server.send(&output(&id, "b")).unwrap();
        server.send(&wire::workflows_closed(&id, &closed)).unwrap();
        assert_eq!(stream.recv(), Ok("a".into()));
        assert_eq!(stream.recv(), Ok("b".into()));
        assert_eq!(stream.recv(), Err(closed.clone()));
        assert_eq!(stream.send("late"), Err(NotSent::Closed(closed)));
        // A late error about it asks nothing more of the server.
        let late = json!({"type": "workflows_input", "id": id});
        server
            .send(&wire::error(&late, "there is no such workflow stream"))
            .unwrap();
        silent(&server);
    }

    #[test]
    fn a_line_over_the_limit_or_more_than_one_is_not_sent() {
        let (_client, server, _workflows, stream, _) = opened();
        for line in ["a\nb".to_string(), "x".repeat(WORKFLOWS_LINE_LIMIT + 1)] {
            assert_eq!(stream.send(&line), Err(NotSent::BadLine));
        }
        silent(&server);
        stream.send(&"x".repeat(WORKFLOWS_LINE_LIMIT)).unwrap();
        assert_eq!(heard(&server)["type"], "workflows_input");
    }

    /// Past what the server keeps for the bridge, a send waits for the
    /// bridge to take a line; closing ends the wait, and that line was not
    /// sent.
    #[test]
    fn a_send_waits_while_the_bridge_is_behind() {
        let (_client, server, _workflows, stream, id) = opened();
        let line = "x".repeat(500_000);
        let (sent, told) = std::sync::mpsc::channel();
        let sending = {
            let (stream, line) = (stream.clone(), line.clone());
            std::thread::spawn(move || {
                for _ in 0..4 {
                    let outcome = stream.send(&line);
                    let failed = outcome.is_err();
                    sent.send(outcome).unwrap();
                    if failed {
                        return;
                    }
                }
            })
        };
        let wait = Duration::from_secs(10);
        for _ in 0..2 {
            assert_eq!(told.recv_timeout(wait), Ok(Ok(())));
            heard(&server);
        }
        assert!(told.recv_timeout(Duration::from_millis(300)).is_err());
        silent(&server);
        server
            .send(&wire::workflows_taken(&id, line.len()))
            .unwrap();
        assert_eq!(told.recv_timeout(wait), Ok(Ok(())));
        heard(&server);
        assert!(told.recv_timeout(Duration::from_millis(300)).is_err());
        stream.close();
        assert_eq!(
            told.recv_timeout(wait),
            Ok(Err(NotSent::Closed(WorkflowsClosed::new(
                "closed by the client"
            ))))
        );
        assert_eq!(heard(&server), json!({"type": "workflows_close", "id": id}));
        silent(&server);
        sending.join().unwrap();
    }

    /// A server from before workflows, or one that refuses this client:
    /// the open fails in its words and nothing else is asked of it.
    #[test]
    fn an_older_server_or_a_refusal_fails_the_open() {
        let (client, server) = pair();
        let workflows = Arc::new(Workflows::default());
        let reader = read(&client, &workflows);
        for why in [
            "unknown message type \"workflows_open\"",
            "only this machine's owner may run its workflows",
        ] {
            let opening = {
                let (client, workflows) = (client.clone(), workflows.clone());
                std::thread::spawn(move || workflows.open(&client).map(drop))
            };
            let open = heard(&server);
            server.send(&wire::error(&open, why)).unwrap();
            assert_eq!(opening.join().unwrap(), Err(WorkflowsClosed::new(why)));
            silent(&server);
        }
        // Other messages, and others' errors, are the app's.
        let others = [
            json!({"type": "sessions", "sessions": []}),
            json!({"type": "error", "id": "exec-1", "message": "no"}),
        ];
        for message in &others {
            server.send(message).unwrap();
        }
        // In order, so they arrive before it closes.
        server.finish();
        assert_eq!(reader.join().unwrap(), others);
    }

    #[test]
    fn an_open_with_no_answer_in_time_is_taken_back() {
        let (client, server) = pair();
        let workflows = Arc::new(Workflows::default());
        let _reader = read(&client, &workflows);
        let failed = workflows
            .open_within(&client, Duration::from_millis(200))
            .map(drop);
        assert_eq!(
            failed,
            Err(WorkflowsClosed::new(
                "the machine didn't answer within 200 ms"
            ))
        );
        let open = heard(&server);
        assert_eq!(
            heard(&server),
            json!({"type": "workflows_close", "id": open["id"]})
        );
    }

    #[test]
    fn a_lost_connection_ends_every_wait_and_later_opens() {
        let (client, server, workflows, stream, _) = opened();
        let line = "x".repeat(WORKFLOWS_LINE_LIMIT);
        stream.send(&line).unwrap();
        let sending = {
            let stream = stream.clone();
            std::thread::spawn(move || (stream.send(&line), stream.send(&line)).1)
        };
        let reading = {
            let stream = stream.clone();
            std::thread::spawn(move || stream.recv())
        };
        std::thread::sleep(Duration::from_millis(200));
        drop(server);
        let lost = WorkflowsClosed::new(LOST);
        assert_eq!(reading.join().unwrap(), Err(lost.clone()));
        assert_eq!(sending.join().unwrap(), Err(NotSent::Closed(lost.clone())));
        assert_eq!(workflows.open(&client).map(drop), Err(lost));
    }

    #[test]
    fn a_line_on_a_closed_connection_is_not_sent() {
        let (client, server, _workflows, stream, _) = opened();
        drop(server);
        client.finish();
        assert!(matches!(stream.send("x"), Err(NotSent::Closed(_))));
    }

    #[test]
    fn dropping_a_stream_closes_it() {
        let (_client, server, workflows, stream, id) = opened();
        drop(stream);
        assert_eq!(heard(&server), json!({"type": "workflows_close", "id": id}));
        // What still comes for it is taken, and goes nowhere.
        assert!(workflows.deliver(&output(&id, "late")));
        assert!(workflows.deliver(&wire::error(
            &json!({"type": "workflows_input", "id": id}),
            "there is no such workflow stream"
        )));
    }

    /// Lines nobody reads don't pile up without end.
    #[test]
    fn a_stream_nobody_reads_closes_at_its_bound() {
        let (_client, server, workflows, stream, id) = opened();
        let line = "x".repeat(UNREAD_LIMIT / 4 + 1);
        for _ in 0..4 {
            assert!(workflows.deliver(&output(&id, &line)));
        }
        assert_eq!(heard(&server), json!({"type": "workflows_close", "id": id}));
        assert_eq!(
            stream.recv(),
            Err(WorkflowsClosed::new(
                "the workflow bridge's lines were not read"
            ))
        );
    }
}
