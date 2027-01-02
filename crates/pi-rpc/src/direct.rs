//! One turn with the user's Codex or Claude Code CLI, including session resumption.
//! Unlike the long-lived agent RPC bridge, these noninteractive calls take an
//! explicit permission policy and return the provider's native session ID.
mod events;
#[cfg(test)]
mod tests;

use crate::{OneShot, StderrTail};
use anyhow::{Context, Result, bail, ensure};
use base64::{Engine, engine::general_purpose::STANDARD};
use gentle_core::transcript::ToolStatus;
use serde::Deserialize;
use serde_json::{Value, json};
use std::fs;
use std::io::{self, BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Provider {
    Codex,
    Claude,
}

impl Provider {
    pub fn id(self) -> &'static str {
        match self {
            Self::Codex => "codex",
            Self::Claude => "claude",
        }
    }
    pub fn name(self) -> &'static str {
        match self {
            Self::Codex => "Codex",
            Self::Claude => "Claude Code",
        }
    }

    fn command(self) -> Command {
        let mut cmd = crate::command(self.id());
        cmd.env("NO_COLOR", "1");
        for key in [
            "CODEX_THREAD_ID",
            "CODEX_INTERNAL_ORIGINATOR_OVERRIDE",
            "CLAUDECODE",
            "CLAUDE_CODE_ENTRYPOINT",
        ] {
            cmd.env_remove(key);
        }
        cmd
    }

    /// Probe the installed executable and its own sign-in status without reading credentials.
    pub fn probe(self) -> Availability {
        let probe = |args: &[&str]| match crate::run_once(
            self.command().args(args),
            "",
            Duration::from_secs(6),
            &AtomicBool::new(false),
        ) {
            Ok(OneShot::Exited {
                success: true,
                stdout,
                ..
            }) => Some(stdout),
            _ => None,
        };
        let available = probe(&["--version"]).is_some();
        let authenticated = available
            && match self {
                Self::Codex => probe(&["login", "status"]).is_some(),
                Self::Claude => probe(&["auth", "status", "--json"])
                    .and_then(|s| serde_json::from_str::<Value>(&s).ok())
                    .is_some_and(|info| info["loggedIn"] == true),
            };
        Availability {
            available,
            authenticated,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Availability {
    pub available: bool,
    pub authenticated: bool,
}

/// A model, reasoning effort or session ID that can be passed as a CLI argument.
pub fn valid_identifier(s: &str) -> bool {
    s.len() <= 151
        && s.as_bytes().first().is_some_and(u8::is_ascii_alphanumeric)
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"._:/-".contains(&b))
}

/// The caller must authorize the requested access before starting a turn.
/// Claude's workspace mode allows edits, while Codex also allows sandboxed commands.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Permissions {
    ReadOnly,
    WorkspaceWrite,
    FullAccess,
}

pub struct Request<'a> {
    pub provider: Provider,
    pub cwd: &'a Path,
    pub permissions: Permissions,
    pub model: Option<&'a str>,
    pub effort: Option<&'a str>,
    pub session_id: Option<&'a str>,
    pub prompt: &'a str,
    pub images: Vec<&'a Path>,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Event {
    Starting(Provider),
    /// A delta that can be appended to the response so far.
    Text(String),
    Tool {
        id: String,
        label: String,
        status: ToolStatus,
    },
}

#[derive(Debug)]
pub struct Completion {
    pub text: String,
    pub files: Vec<PathBuf>,
    pub session_id: Option<String>,
    /// The provider's usage record, when one was returned.
    pub usage: Option<Value>,
}

pub(crate) fn claude_stream_json(command: &mut Command) {
    command.args(["--verbose", "--input-format", "stream-json"]);
    command.args([
        "--output-format",
        "stream-json",
        "--include-partial-messages",
    ]);
}

pub(crate) fn claude_errors(record: &Value) -> String {
    record["errors"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .collect::<Vec<_>>()
        .join("\n")
}

impl Request<'_> {
    fn prepare(&self, cmd: &mut Command) -> Result<Vec<u8>> {
        ensure!(
            self.cwd.is_absolute() && self.cwd.is_dir(),
            "Choose an existing project directory."
        );
        ensure!(
            [self.model, self.effort, self.session_id]
                .into_iter()
                .flatten()
                .all(|s| s.is_empty() || valid_identifier(s)),
            "Invalid model, effort or session identifier."
        );
        ensure!(
            self.images.len() <= 16 && self.images.iter().all(|p| p.is_absolute()),
            "Choose up to 16 local images."
        );
        ensure!(
            !self.prompt.trim().is_empty() || !self.images.is_empty(),
            "Enter a message or choose an image."
        );
        cmd.current_dir(self.cwd);
        match self.provider {
            Provider::Codex => {
                let sandbox = match self.permissions {
                    Permissions::ReadOnly => "read-only",
                    Permissions::WorkspaceWrite => "workspace-write",
                    Permissions::FullAccess => "danger-full-access",
                };
                cmd.args(["exec", "--sandbox", sandbox, "--skip-git-repo-check"]);
                if self.permissions != Permissions::FullAccess {
                    cmd.args(["--ignore-user-config", "--ignore-rules"]);
                }
                if let Some(id) = self.session_id.filter(|s| !s.is_empty()) {
                    cmd.args(["resume", id]);
                }
                for p in &self.images {
                    cmd.arg("--image").arg(p);
                }
                // Terminate the variadic --image flag before the stdin marker.
                cmd.arg("--json");
            }
            Provider::Claude => {
                cmd.arg("--print");
                claude_stream_json(cmd);
                cmd.args(["--permission-prompts", "none"]);
                if let Some(id) = self.session_id.filter(|s| !s.is_empty()) {
                    cmd.args(["--resume", id]);
                }
                if self.permissions == Permissions::FullAccess {
                    cmd.args(["--permission-mode", "bypassPermissions"]);
                } else {
                    let (tools, mode) = if self.permissions == Permissions::ReadOnly {
                        ("Read,Grep,Glob", "dontAsk")
                    } else {
                        ("Read,Grep,Glob,Edit,Write", "acceptEdits")
                    };
                    cmd.args([
                        "--restricted",
                        "--strict-mcp-config",
                        "--tools",
                        tools,
                        "--permission-mode",
                        mode,
                    ]);
                }
            }
        }
        for (flag, value) in [("--model", self.model), ("--effort", self.effort)] {
            if let Some(value) = value.filter(|v| !v.is_empty()) {
                cmd.args([flag, value]);
            }
        }
        match self.provider {
            Provider::Codex => {
                cmd.arg("-");
                Ok(self.prompt.as_bytes().to_vec())
            }
            Provider::Claude => self.claude_input(),
        }
    }

    fn claude_input(&self) -> Result<Vec<u8>> {
        let mut remaining = 20 * 1024 * 1024;
        let mut content = Vec::new();
        for path in &self.images {
            let ext = path
                .extension()
                .and_then(|s| s.to_str())
                .unwrap_or_default()
                .to_lowercase();
            let format = match ext.as_str() {
                "jpg" | "jpeg" => "jpeg",
                "png" | "gif" | "webp" => &ext,
                _ => bail!("Claude accepts JPEG, PNG, GIF and WebP images."),
            };
            let info = fs::metadata(path)?;
            ensure!(
                info.is_file() && info.len() <= remaining,
                "Choose image files totaling 20 MB or less."
            );
            let mut data = Vec::new();
            fs::File::open(path)?
                .take(remaining + 1)
                .read_to_end(&mut data)?;
            ensure!(
                data.len() as u64 <= remaining,
                "Choose image files totaling 20 MB or less."
            );
            remaining -= data.len() as u64;
            content.push(json!({"type":"image","source":{"type":"base64","media_type":format!("image/{format}"),"data":STANDARD.encode(data)}}));
        }
        if !self.prompt.trim().is_empty() {
            content.push(json!({"type":"text","text":self.prompt}));
        }
        let mut bytes = serde_json::to_vec(
            &json!({"type":"user","message":{"role":"user","content":content}}),
        )?;
        bytes.push(b'\n');
        Ok(bytes)
    }
}

/// Run a turn synchronously. Set `cancelled` from another thread or the event
/// callback to stop the CLI and its subprocesses.
pub fn run_agent(
    request: &Request<'_>,
    cancelled: &AtomicBool,
    on_event: impl FnMut(Event),
) -> Result<Completion> {
    run(request, request.provider.command(), cancelled, on_event)
}

enum Output {
    Event(Value),
    Diagnostic(String),
    Error(io::Error),
}

fn run(
    req: &Request<'_>,
    mut cmd: Command,
    cancelled: &AtomicBool,
    mut emit: impl FnMut(Event),
) -> Result<Completion> {
    ensure!(!cancelled.load(Ordering::Relaxed), "Stopped.");
    let input = req.prepare(&mut cmd)?;
    let provider = req.provider;
    ensure!(!cancelled.load(Ordering::Relaxed), "Stopped.");
    emit(Event::Starting(provider));
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt as _;
        cmd.process_group(0);
    }
    let mut child = cmd
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .with_context(|| {
            format!(
                "Could not start {}. Check the CLI installation and project directory.",
                provider.name()
            )
        })?;
    crate::contain(&child);
    let mut stdin = child.stdin.take().unwrap();
    let stdout = child.stdout.take().unwrap();
    let stderr = child.stderr.take().unwrap();

    // Drain both pipes while sending input, including large image requests.
    // A bounded channel applies backpressure without blocking cancellation.
    let (send, recv) = mpsc::sync_channel(32);
    let writer = send.clone();
    thread::spawn(move || {
        if let Err(e) = stdin.write_all(&input)
            && e.kind() != io::ErrorKind::BrokenPipe
        {
            let _ = writer.send(Output::Error(e));
        }
    });
    let diagnostics = send.clone();
    thread::spawn(move || {
        for line in BufReader::new(stderr).split(b'\n').map_while(Result::ok) {
            if diagnostics
                .send(Output::Diagnostic(
                    String::from_utf8_lossy(&line).into_owned(),
                ))
                .is_err()
            {
                break;
            }
        }
    });
    thread::spawn(move || {
        for line in BufReader::new(stdout).split(b'\n') {
            let packet = match line {
                Ok(line) => match serde_json::from_slice(&line) {
                    Ok(event) => Output::Event(event),
                    Err(_) => continue,
                },
                Err(e) => Output::Error(e),
            };
            if send.send(packet).is_err() {
                break;
            }
        }
    });

    let mut turn = events::Turn::new(req.session_id.map(str::to_owned));
    let mut tail = StderrTail::new();
    let mut exited = None;
    let poll = Duration::from_millis(25);
    loop {
        if cancelled.load(Ordering::Relaxed) {
            if exited.is_none() {
                crate::stop_tree(&mut child, Duration::from_millis(500));
            }
            bail!("Stopped.");
        }
        match recv.recv_timeout(poll) {
            Ok(Output::Event(event)) => turn.read(provider, req.cwd, &event, &mut emit),
            Ok(Output::Diagnostic(line)) => tail.push(&line),
            Ok(Output::Error(error)) => {
                if exited.is_none() {
                    crate::kill_tree(&mut child);
                }
                return Err(error.into());
            }
            Err(mpsc::RecvTimeoutError::Disconnected) if exited.is_some() => break,
            Err(mpsc::RecvTimeoutError::Disconnected) => thread::sleep(poll),
            Err(mpsc::RecvTimeoutError::Timeout) => {}
        }
        // A tool started by a CLI can inherit a pipe. Stop waiting for it
        // once the CLI has exited and its own output has been drained.
        if exited.is_none() {
            match child.try_wait() {
                Ok(Some(status)) => exited = Some((status, Instant::now())),
                Ok(None) => {}
                Err(error) => {
                    crate::kill_tree(&mut child);
                    return Err(error.into());
                }
            }
        }
        if let Some((_, at)) = exited
            && at.elapsed() >= Duration::from_millis(500)
        {
            break;
        }
    }
    turn.finish(
        provider,
        exited.unwrap().0.success(),
        &tail.lines().join("\n"),
    )
}
