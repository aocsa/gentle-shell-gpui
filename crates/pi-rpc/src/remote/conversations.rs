//! Blocking requests on a dedicated relay connection. Use one reader per
//! connection. Membership checks and their following actions use the same
//! server. Listing sessions never attaches to them or wakes sleeping agents.

use super::{Connection, LINE_LIMIT, relay};
use crate::UiAnswer;
use anyhow::{Context, Result, bail, ensure};
use relay::{
    Activity, SessionInfo,
    projects::{ProjectRequest, ProjectSummary, ProjectView, ThreadAct, ThreadAnswer, ThreadView},
};
use serde_json::{Value, json};
use std::{
    collections::HashSet,
    sync::atomic::{AtomicU64, Ordering},
    time::{Duration, Instant},
};

const TIMEOUT: Duration = Duration::from_secs(20);

pub(super) fn request_id() -> String {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    format!("conversation-{}", NEXT.fetch_add(1, Ordering::Relaxed))
}

/// Return the raw matching reply, including protocol errors. For a project
/// watch, wait for a change after subscribing and return null on idle expiry.
pub fn receive(conn: &Connection, id: &str, watch: bool, timeout: Duration) -> Result<Value> {
    let mut subscribed = false;
    let reply = wait_for(conn, timeout, |reply| {
        if watch && reply["type"] == "projects_changed" {
            return true;
        }
        if reply["id"] != id {
            return false;
        }
        // A list request subscribes this connection to later changes.
        if watch && reply["type"] == "projects" {
            subscribed = true;
            return false;
        }
        true
    })?;
    if let Some(reply) = reply {
        return Ok(reply);
    }
    if subscribed {
        return Ok(Value::Null);
    }
    bail!("Gentle Shell did not answer. Refresh Projects before retrying.")
}

fn wait_for(
    conn: &Connection,
    timeout: Duration,
    mut accepts: impl FnMut(&Value) -> bool,
) -> Result<Option<Value>> {
    let incoming = conn.incoming();
    let deadline = Instant::now() + timeout;
    while Instant::now() < deadline {
        let reply = match incoming.try_recv() {
            Ok(reply) => reply,
            Err(e) if e.is_closed() => bail!("Gentle Shell disconnected during a project request."),
            Err(_) => {
                std::thread::sleep(Duration::from_millis(20));
                continue;
            }
        };
        if accepts(&reply) {
            return Ok(Some(reply));
        }
    }
    Ok(None)
}

fn check(reply: Value) -> Result<Value> {
    ensure!(
        reply["type"] != "error" && reply["type"] != "detached",
        "Gentle Shell: {}",
        reply["message"]
            .as_str()
            .or_else(|| reply["reason"].as_str())
            .unwrap_or("Session disconnected.")
    );
    Ok(reply)
}

fn exchange(conn: &Connection, id: &str, packet: &Value) -> Result<Value> {
    conn.send(packet)?;
    check(receive(conn, id, false, TIMEOUT)?)
}

/// Exclude closed, transient and project sessions, including resolved
/// threads. An incomplete list cannot establish membership.
pub fn ordinary(list: &Value, projects: &Value) -> Result<Vec<SessionInfo>> {
    ensure!(
        list["sessions"].is_array() && projects["type"] == "projects",
        "Cannot verify shared session membership."
    );
    let projects: Vec<ProjectSummary> =
        serde_json::from_value(projects["projects"].clone()).context("Invalid project list.")?;
    let mut members = HashSet::new();
    for project in projects {
        ensure!(
            project.threads <= project.sessions.len(),
            "Update Gentle Shell to identify all project sessions."
        );
        members.insert(project.session);
        members.extend(project.sessions);
    }
    let mut sessions = relay::parse_sessions(list);
    sessions.retain(|s| !s.closed && relay::saved_id(&s.id) && !members.contains(&s.id));
    Ok(sessions)
}

/// Read the latest session list and verify its project membership.
pub fn list(conn: &Connection, hello: &Value) -> Result<Vec<SessionInfo>> {
    // A version-one server with no Projects capability has no project members.
    // An unrecognized capability must never expose workers as ordinary sessions.
    if !relay::projects::supports_projects(hello) {
        ensure!(
            hello["version"] == 1 && hello.get("projects").is_none(),
            "Cannot verify shared session membership."
        );
        conn.send(&json!({"type":"list"}))?;
        let sessions = wait_for(conn, TIMEOUT, |packet| packet["type"] == "sessions")?
            .context("Gentle Shell did not list its sessions.")?;
        return ordinary(&sessions, &json!({"type":"projects","projects":[]}));
    }
    // The list has no request ID. A subsequent project_list is our barrier.
    // Keep the newest list received before the matching project response.
    let id = request_id();
    conn.send(&json!({"type":"list"}))?;
    conn.send(&ProjectRequest::List.to_json(&id))?;
    let mut list = None;
    let projects = wait_for(conn, TIMEOUT, |message| {
        if message["type"] == "sessions" {
            list = Some(message.clone());
        }
        message["id"] == id
    })?
    .context("Timed out checking shared sessions.")?;
    let projects = check(projects)?;
    ordinary(
        &list.context("Gentle Shell did not list its sessions.")?,
        &projects,
    )
}

/// Create a session in the given server-side directory.
pub fn open(conn: &Connection, cwd: &str) -> Result<String> {
    let id = request_id();
    let reply = exchange(conn, &id, &relay::open(&id, cwd))?;
    ensure!(
        reply["type"] == "opened",
        "Gentle Shell did not open a session."
    );
    reply["session"]
        .as_str()
        .filter(|s| relay::saved_id(s))
        .map(str::to_owned)
        .context("Invalid Gentle Shell session.")
}

/// Requests on a single conversation. A project may route stop and answer
/// to a different machine. Reading and prompting require a local attachment.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    History,
    Prompt,
    Answer,
    Stop,
    FollowUp,
    Compact,
}

impl std::str::FromStr for Action {
    type Err = anyhow::Error;

    fn from_str(value: &str) -> Result<Self> {
        match value {
            "history" => Ok(Self::History),
            "prompt" => Ok(Self::Prompt),
            "answer" => Ok(Self::Answer),
            "stop" => Ok(Self::Stop),
            "followUp" => Ok(Self::FollowUp),
            "compact" => Ok(Self::Compact),
            _ => bail!("Unknown chat action."),
        }
    }
}

/// Check a non-project session's existence and whether it accepts this action.
pub fn check_session(
    conn: &Connection,
    hello: &Value,
    session: &str,
    action: Action,
) -> Result<()> {
    session_for_action(conn, hello, session, action).map(|_| ())
}

/// Return the verified session so clients can resolve file paths without
/// another list request. Some agents omit the directory from their snapshot.
pub fn session_for_action(
    conn: &Connection,
    hello: &Value,
    session: &str,
    action: Action,
) -> Result<SessionInfo> {
    let current = list(conn, hello)?
        .into_iter()
        .find(|s| s.id == session)
        .context("This shared session is closed, missing or belongs to a project.")?;
    match action {
        Action::Answer => {
            ensure!(
                super::plain::answers_listed(hello),
                "Answer this question in Gentle Shell."
            );
            ensure!(
                current.activity == Some(Activity::Waiting),
                "This session is not waiting for an answer."
            );
        }
        Action::FollowUp | Action::Compact => bail!("Unknown chat action."),
        Action::Prompt => ensure!(
            current.activity == Some(Activity::Idle) && current.question.is_none(),
            "Wait for this turn to finish or answer its question."
        ),
        Action::Stop => ensure!(
            !current.hibernated
                && matches!(
                    current.activity,
                    Some(Activity::Working | Activity::Waiting)
                ),
            "This session is no longer working."
        ),
        Action::History => {}
    }
    Ok(current)
}

/// Answer an unattached session. The server matches the dialog against the
/// complete pending queue. A successful reply must name this session.
pub fn answer(conn: &Connection, session: &str, dialog: &str, answer: &UiAnswer) -> Result<()> {
    let result = exchange(conn, dialog, &relay::answer_to(session, dialog, answer))?;
    ensure!(
        result["type"] == "resolved" && result["session"] == session,
        "Gentle Shell did not acknowledge the answer."
    );
    Ok(())
}

fn project_request(conn: &Connection, request: ProjectRequest) -> Result<Value> {
    let id = request_id();
    let packet = request.to_json(&id);
    ProjectRequest::parse(packet["type"].as_str().unwrap_or_default(), &packet)
        .map_err(anyhow::Error::msg)?;
    exchange(conn, &id, &packet)
}

fn writable(view: &ProjectView, thread: Option<&ThreadView>) -> Result<()> {
    let waiting = if let Some(thread) = thread {
        ensure!(
            !thread.archived && thread.offline.is_none(),
            "Reopen this thread or reconnect its machine."
        );
        thread.question.is_some() || !thread.questions.is_empty()
    } else {
        !view.questions.is_empty()
    };
    ensure!(!waiting, "Answer the pending question first.");
    Ok(())
}

/// Check membership on the server that will handle the action.
pub fn project_member(
    conn: &Connection,
    project: &str,
    session: &str,
    action: Action,
) -> Result<ProjectView> {
    let reply = project_request(
        conn,
        ProjectRequest::Get {
            project: project.to_owned(),
        },
    )?;
    let view = ProjectView::parse(&reply).context("Invalid project record.")?;
    let thread = view.threads.iter().find(|t| t.session == session);
    ensure!(
        view.id == project && (session == view.session || thread.is_some()),
        "This session does not belong to the selected project."
    );
    if let Some(t) = thread
        && !matches!(action, Action::Answer | Action::Stop)
    {
        ensure!(
            t.machine == view.machine,
            "Open this conversation on the thread’s machine."
        );
    }
    if matches!(action, Action::Prompt | Action::FollowUp | Action::Compact) {
        writable(&view, thread)?;
    }
    Ok(view)
}

/// Route a stop through the project engine so its orchestrator is notified.
pub fn stop_thread(conn: &Connection, project: &str, session: &str) -> Result<Value> {
    project_request(
        conn,
        ProjectRequest::Thread {
            project: project.to_owned(),
            thread: session.to_owned(),
            act: ThreadAct::Stop,
        },
    )
}

/// Route an answer through the project that owns the session.
pub fn answer_thread(conn: &Connection, answer: &ThreadAnswer) -> Result<Value> {
    let id = request_id();
    exchange(conn, &id, &answer.to_json(&id))
}

/// Whether the session is producing a response or has work queued.
pub fn busy(state: &Value) -> bool {
    state["isStreaming"] == true
        || state["isCompacting"] == true
        || state["pendingMessageCount"].as_u64().unwrap_or_default() > 0
}

/// A snapshot without a state cannot establish that the agent is idle.
pub fn can_prompt(snapshot: &Value) -> bool {
    let state = &snapshot["state"];
    state.is_object()
        && !busy(state)
        && !snapshot["questions"]
            .as_array()
            .is_some_and(|q| !q.is_empty())
}

// Only queue and compact on snapshots that affirmatively report the current
// turn and an empty dialog queue. Legacy prompt checks remain more permissive.
fn ready(snapshot: &Value) -> bool {
    let state = &snapshot["state"];
    state.get("isCompacting").is_none_or(|v| v == false)
        && state.get("pendingMessageCount").is_none_or(Value::is_u64)
        && snapshot["interrupted"] != true
        && snapshot["questions"].as_array().is_some_and(Vec::is_empty)
}

/// Queue behind a streaming turn only while the project member is writable.
pub fn can_follow_up(snapshot: &Value, view: &ProjectView, thread: Option<&ThreadView>) -> bool {
    snapshot["state"]["isStreaming"] == true && ready(snapshot) && writable(view, thread).is_ok()
}

/// Manual compaction requires an idle agent with no queued prompts.
pub fn can_compact(snapshot: &Value) -> bool {
    let state = &snapshot["state"];
    state["isStreaming"] == false
        && ready(snapshot)
        && state["pendingMessageCount"].as_u64().unwrap_or_default() == 0
}

/// Attach and wait for this session's snapshot. This can wake a sleeping agent.
pub fn attach(conn: &Connection, session: &str, timeout: Duration) -> Result<Value> {
    conn.send(&relay::attach(session))?;
    check(
        wait_for(conn, timeout, |msg| {
            msg["session"] == session
                && matches!(
                    msg["type"].as_str(),
                    Some("snapshot" | "error" | "detached")
                )
        })?
        .context("Timed out opening this conversation.")?,
    )
}

/// Send a command after attachment. A reply on another session is never an acknowledgement.
pub fn command(conn: &Connection, session: &str, command: Value) -> Result<()> {
    send_command(conn, session, command, None).map(drop)
}

fn send_command(
    conn: &Connection,
    session: &str,
    command: Value,
    observe: Option<&mut dyn FnMut(&Value)>,
) -> Result<Value> {
    let id = request_id();
    let packet = relay::request(session, &id, command);
    ensure!(
        relay::compact_len(&packet, LINE_LIMIT).is_some(),
        "The message is too large."
    );
    conn.send(&packet)?;
    let response = if packet["command"]["type"] == "compact" {
        compact_reply(conn, session, &id)?
    } else if let Some(observe) = observe {
        let reply = wait_for(conn, TIMEOUT, |msg| {
            if msg["id"] == id {
                return true;
            }
            if msg["session"] == session {
                observe(msg);
            }
            false
        })?
        .context(
            "Gentle Shell did not acknowledge the command. Check the session before retrying.",
        )?;
        check(reply)?
    } else {
        check(receive(conn, &id, false, TIMEOUT)?)?
    };
    ensure!(
        response["session"] == session && response["record"]["success"] == true,
        "Gentle Shell: {}",
        response["record"]["error"]
            .as_str()
            .unwrap_or("Command refused.")
    );
    Ok(response)
}

/// The acknowledged prompt owns its attachment. Dropping this reader leaves
/// the agent running. The saved conversation remains the source of truth.
pub struct PromptPreview {
    conn: Connection,
    session: String,
    text: PreviewText,
    done: bool,
}

/// Send a prompt on a dedicated, already checked and attached connection.
/// Do not publish speculative text until the server accepts the request.
pub fn prompt_preview(conn: Connection, session: &str, command: Value) -> Result<PromptPreview> {
    ensure!(command["type"] == "prompt", "Expected a prompt command.");
    let mut text = PreviewText::default();
    let mut done = false;
    let response = send_command(
        &conn,
        session,
        command,
        Some(&mut |msg| {
            if !done {
                done = text.record(msg);
            } else if text.tools && turn_ended(msg) {
                // A fast tool can finish before the acknowledgement.
                text.tools = false;
            }
        }),
    )?;
    // Extension commands may succeed without starting an assistant turn.
    if response["record"]["data"]["disposition"] == "handled" {
        text = PreviewText::default();
        done = true;
    }
    Ok(PromptPreview {
        conn,
        session: session.to_owned(),
        text,
        done,
    })
}

impl PromptPreview {
    /// Emit only new text from the first assistant message. A timeout, disconnect or
    /// tool boundary ends the preview without changing the accepted command.
    pub fn follow(mut self, show: impl FnMut(&str)) {
        self.read_text(show);
    }

    /// End the text preview with `None` and keep watching a tool-using turn
    /// on its original attachment. Each change is a hint to reread history.
    /// Neither callback receives tool inputs, results or later messages.
    pub fn follow_with_activity(
        mut self,
        mut preview: impl FnMut(Option<&str>),
        mut changed: impl FnMut(),
    ) {
        self.read_text(|text| preview(Some(text)));
        preview(None);
        if !self.text.tools {
            return;
        }
        let _ = wait_for(&self.conn, Duration::from_secs(120), |msg| {
            if msg["session"] != self.session {
                return false;
            }
            if turn_ended(msg) {
                return true;
            }
            if msg["type"] == "event"
                && matches!(
                    msg["record"]["type"].as_str(),
                    Some("tool_execution_start" | "tool_execution_end" | "message_end")
                )
            {
                changed();
            }
            false
        });
        changed();
    }

    fn read_text(&mut self, mut show: impl FnMut(&str)) {
        if !self.text.body.is_empty() {
            show(&self.text.body);
        }
        if self.done {
            return;
        }
        let _ = wait_for(&self.conn, Duration::from_secs(120), |msg| {
            if msg["session"] != self.session {
                return false;
            }
            let before = self.text.body.len();
            let done = self.text.record(msg);
            if self.text.body.len() > before {
                show(&self.text.body[before..]);
            }
            done
        });
    }
}

fn turn_ended(msg: &Value) -> bool {
    match msg["type"].as_str() {
        Some("detached" | "agent_replaced" | "error" | "snapshot") => true,
        Some("event") => {
            // Older agents omit willRetry and never emit agent_settled.
            let record = &msg["record"];
            record["type"] == "agent_settled"
                || (record["type"] == "agent_end" && record["willRetry"].is_null())
        }
        _ => false,
    }
}

#[derive(Default)]
struct PreviewText {
    body: String,
    block: Option<u64>,
    tools: bool,
}

impl PreviewText {
    // Return true at the first boundary where saved history should take over.
    fn record(&mut self, msg: &Value) -> bool {
        if turn_ended(msg) {
            return true;
        }
        if msg["type"] != "event" {
            return false;
        }
        let record = &msg["record"];
        match record["type"].as_str() {
            Some("tool_execution_start") => {
                self.tools = true;
                true
            }
            Some("message_end") if record["message"]["role"] == "assistant" => {
                let message = &record["message"];
                self.tools = message["stopReason"] == "toolUse"
                    || message["content"].as_array().is_some_and(|blocks| {
                        blocks.iter().any(|block| block["type"] == "toolCall")
                    });
                true
            }
            Some("message_update") => {
                let update = &record["assistantMessageEvent"];
                if update["type"] == "text_delta"
                    && let Some(delta) = update["delta"].as_str()
                {
                    let index = update["contentIndex"].as_u64().unwrap_or(0);
                    let separate = self.block.is_some_and(|previous| previous != index);
                    if self.body.len() + usize::from(separate) + delta.len() > 256 * 1024 {
                        return true;
                    }
                    if separate {
                        self.body.push('\n');
                    }
                    self.block = Some(index);
                    self.body.push_str(delta);
                }
                false
            }
            _ => false,
        }
    }
}

// A summary may take longer than a regular acknowledgement. A failing
// compaction can also report its error in an event before the RPC reply.
fn compact_reply(conn: &Connection, session: &str, id: &str) -> Result<Value> {
    let reply = wait_for(conn, Duration::from_secs(120), |msg| {
        let record = &msg["record"];
        let failed = msg["type"] == "event"
            && record["type"] == "compaction_end"
            && (record["aborted"] == true || record["errorMessage"].is_string());
        msg["id"] == id || (msg["session"] == session && (msg["type"] == "detached" || failed))
    })?
    .context("Compaction timed out. Refresh the conversation before retrying.")?;
    let reply = check(reply)?;
    ensure!(
        reply["type"] != "event",
        "Gentle Shell: {}",
        reply["record"]["errorMessage"]
            .as_str()
            .unwrap_or("Compaction stopped.")
    );
    Ok(reply)
}

#[cfg(test)]
mod tests;
