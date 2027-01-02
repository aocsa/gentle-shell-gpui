//! Run one noninteractive prompt over a dedicated server connection.
//! Interactive tabs that keep a session attached use [`super::RemoteSession`].

use super::{Connection, LINE_LIMIT, conversations, relay};
use crate::{UiAnswer, UiRequest};
use anyhow::{Context, Result, bail, ensure};
use gentle_core::transcript::Transcript;
use serde_json::{Value, json};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

/// A relay prompt. When resuming a session its folder must still match.
pub struct Prompt<'a> {
    pub cwd: &'a str,
    pub session: Option<&'a str>,
    /// The agent's `prompt` command, including any images.
    pub command: Value,
}

/// Only the messages and token counts from this turn.
pub struct Completed {
    pub session: String,
    pub transcript: Transcript,
    pub input_tokens: u64,
    pub output_tokens: u64,
}

/// Attach or open, prompt, then detach after the agent settles. Each agent
/// record arrives with the transcript updated through that record. A dialog
/// is declined and stops the turn, returning `Ok(None)`. Cancellation never
/// aborts a session before this client has sent its prompt.
pub fn run(
    conn: Connection,
    prompt: Prompt<'_>,
    cancel: &AtomicBool,
    on_record: impl FnMut(&Value, &Transcript),
) -> Result<Option<Completed>> {
    let result = exchange(&conn, prompt, cancel, on_record);
    // Dropping immediately could discard the final abort or detach.
    conn.finish();
    result
}

fn exchange(
    conn: &Connection,
    Prompt {
        cwd,
        session: saved,
        command,
    }: Prompt<'_>,
    cancel: &AtomicBool,
    mut on_record: impl FnMut(&Value, &Transcript),
) -> Result<Option<Completed>> {
    let incoming = conn.incoming();
    let id = conversations::request_id();
    let mut session = saved.unwrap_or_default().to_owned();
    let mut deadline = Some(Instant::now() + Duration::from_secs(60));
    let mut transcript = Transcript::default();
    let mut input_tokens = 0;
    let mut output_tokens = 0;
    ensure!(command["type"] == "prompt", "Expected a prompt command.");
    ensure!(saved.is_none_or(relay::saved_id), "Invalid server session.");
    ensure!(!cancel.load(Ordering::Relaxed), "Stopped.");
    if saved.is_some() {
        conn.send(&relay::attach(&session))?;
    } else {
        conn.send(&relay::open(&id, cwd))?;
    }
    let mut command = Some(command);
    loop {
        if cancel.load(Ordering::Relaxed) || deadline.is_some_and(|d| Instant::now() >= d) {
            if command.is_none() {
                abort(conn, &session)?;
            }
            if cancel.load(Ordering::Relaxed) {
                bail!("Stopped.");
            }
            bail!("Gentle Shell timed out starting this turn.");
        }
        let envelope = match incoming.try_recv() {
            Ok(v) => v,
            Err(e) if e.is_closed() => {
                bail!("The Gentle Shell connection closed. Check the session before retrying.")
            }
            Err(_) => {
                std::thread::sleep(Duration::from_millis(20));
                continue;
            }
        };
        let kind = envelope["type"].as_str().unwrap_or("");
        if kind == "error"
            && (envelope["id"] == id || (!session.is_empty() && envelope["session"] == session))
        {
            bail!(
                "Gentle Shell: {}",
                envelope["message"].as_str().unwrap_or("Request refused.")
            );
        }
        if kind == "opened" && session.is_empty() && envelope["id"] == id {
            session = envelope["session"]
                .as_str()
                .filter(|s| relay::saved_id(s))
                .context("Invalid server session.")?
                .to_owned();
            conn.send(&relay::attach(&session))?;
            continue;
        }
        if session.is_empty() || envelope["session"] != session {
            continue;
        }
        let record = &envelope["record"];
        match kind {
            "snapshot" if command.is_some() => {
                let state = &envelope["state"];
                ensure!(
                    conversations::can_prompt(&envelope),
                    "This Gentle Shell session is busy or awaiting input. Check it in Gentle Shell."
                );
                ensure!(
                    state["cwd"].as_str().is_none_or(|dir| dir == cwd),
                    "The server session changed folders. Start a new thread."
                );
                let request = relay::request(
                    &session,
                    &id,
                    command.take().context("Prompt already sent.")?,
                );
                ensure!(
                    relay::compact_len(&request, LINE_LIMIT).is_some(),
                    "This message exceeds Gentle Shell’s size limit."
                );
                conn.send(&request)?;
            }
            "response" if envelope["id"] == id => {
                ensure!(
                    record["success"] == true,
                    "Gentle Shell: {}",
                    record["error"].as_str().unwrap_or("Prompt refused.")
                );
                if record["data"]["disposition"] == "handled" {
                    bail!(
                        "Gentle Shell handled this as a command. Use its desktop app for interactive commands."
                    );
                }
            }
            "event" if command.is_none() => {
                if record["type"] == "extension_ui_request" {
                    let ui: UiRequest = serde_json::from_value(record.clone())?;
                    if ui.method.is_dialog() {
                        conn.send(&relay::answer_to(&session, &ui.id, &UiAnswer::Cancelled))?;
                        abort(conn, &session)?;
                        return Ok(None);
                    }
                    continue;
                }
                if record["type"] == "agent_start" || record["type"] == "message_start" {
                    deadline = None;
                }
                let settled = transcript.apply(record).settled;
                let message = &record["message"];
                if record["type"] == "message_end"
                    && message["role"] == "assistant"
                    && message["usage"]["input"].is_u64()
                    && let Some(usage) = transcript.last_usage
                {
                    input_tokens += usage.input;
                    output_tokens += usage.output;
                }
                on_record(record, &transcript);
                // Older Pi agents finish with agent_end; retries continue the same request.
                if settled || (record["type"] == "agent_end" && record["willRetry"].is_null()) {
                    conn.send(&relay::detach(&session))?;
                    ensure!(record["aborted"] != true, "Gentle Shell stopped the turn.");
                    return Ok(Some(Completed {
                        session,
                        transcript,
                        input_tokens,
                        output_tokens,
                    }));
                }
            }
            "detached" | "agent_replaced" | "snapshot" => bail!(
                "Gentle Shell session changed or disconnected. Check the session before retrying."
            ),
            _ => {}
        }
    }
}

fn abort(conn: &Connection, session: &str) -> Result<()> {
    conn.send(&relay::request(session, "stop", json!({"type":"abort"})))?;
    conn.send(&relay::detach(session))
}

#[cfg(test)]
mod tests;
