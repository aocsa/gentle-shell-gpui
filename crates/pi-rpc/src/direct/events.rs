//! Reduce CLI records to one turn, without replaying previously streamed text.
use anyhow::{Result, bail};
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use super::{Completion, Event, Provider, ToolStatus, claude_errors};

#[derive(Default)]
struct Tool {
    label: String,
    status: Option<ToolStatus>,
    path: Option<String>,
}

#[derive(Default)]
pub(super) struct Turn {
    session: Option<String>,
    text: String,
    usage: Option<Value>,
    files: Vec<PathBuf>,
    tools: HashMap<String, Tool>,
    completed: HashSet<String>,
    streamed: bool,
    success: bool,
    failure: Option<String>,
}

fn string<'a>(value: &'a Value, key: &str) -> &'a str {
    value[key].as_str().unwrap_or_default()
}

impl Turn {
    pub fn new(session: Option<String>) -> Self {
        Self {
            session,
            ..Self::default()
        }
    }

    fn message(&mut self, text: &str, separate: bool, emit: &mut impl FnMut(Event)) {
        if text.is_empty() {
            return;
        }
        let start = self.text.len();
        if separate && start != 0 {
            self.text.push_str("\n\n");
        }
        self.text.push_str(text);
        emit(Event::Text(self.text[start..].to_owned()));
    }

    fn tool(&mut self, id: &str, label: &str, status: ToolStatus, emit: &mut impl FnMut(Event)) {
        if id.is_empty() || label.is_empty() {
            return;
        }
        let tool = self.tools.entry(id.into()).or_default();
        if tool.status == Some(status) {
            return;
        }
        tool.label = label.chars().take(600).collect();
        tool.status = Some(status);
        emit(Event::Tool {
            id: id.to_owned(),
            label: tool.label.clone(),
            status,
        });
    }

    fn file(&mut self, cwd: &Path, path: &str) {
        if path.is_empty() {
            return;
        }
        let file = cwd.join(path).components().collect();
        if !self.files.contains(&file) {
            self.files.push(file);
        }
    }

    fn finish_turn(&mut self, event: &Value) {
        self.success = true;
        let usage = &event["usage"];
        if usage.is_object() {
            self.usage = Some(usage.clone());
        }
    }

    fn codex(&mut self, event: &Value, cwd: &Path, emit: &mut impl FnMut(Event)) {
        let kind = string(event, "type");
        match kind {
            "thread.started" => self.session = event["thread_id"].as_str().map(str::to_owned),
            "turn.completed" => self.finish_turn(event),
            "error" | "turn.failed" => {
                self.failure = Some(
                    event["error"]["message"]
                        .as_str()
                        .or_else(|| event["message"].as_str())
                        .unwrap_or("Codex turn failed.")
                        .into(),
                );
            }
            _ => {}
        }
        let item = &event["item"];
        let id = string(item, "id");
        let done = kind == "item.completed";
        let failed =
            item["status"] == "failed" || item["exit_code"].as_i64().is_some_and(|code| code != 0);
        let label = match string(item, "type") {
            "agent_message" => {
                if done && self.completed.insert(id.into()) {
                    self.message(string(item, "text"), true, emit);
                }
                return;
            }
            "error" => {
                self.failure = item["message"].as_str().map(str::to_owned);
                return;
            }
            "command_execution" => string(item, "command").to_owned(),
            "file_change" => {
                let mut labels = Vec::new();
                for change in item["changes"].as_array().into_iter().flatten() {
                    let kind = string(change, "kind");
                    let path = string(change, "path");
                    labels.push(format!("{kind} {path}"));
                    if done && !failed && kind != "delete" {
                        self.file(cwd, path);
                    }
                }
                labels.join(", ")
            }
            "mcp_tool_call" => format!("{} · {}", string(item, "server"), string(item, "tool")),
            "web_search" => format!("Search · {}", string(item, "query")),
            "collab_tool_call" => format!("Agent · {}", string(item, "tool")),
            _ => return,
        };
        let state = if !done {
            ToolStatus::Running
        } else if failed {
            ToolStatus::Failed
        } else {
            ToolStatus::Done
        };
        self.tool(id, &label, state, emit);
    }

    fn claude(&mut self, event: &Value, cwd: &Path, emit: &mut impl FnMut(Event)) {
        if !event["parent_tool_use_id"].is_null() {
            return;
        }
        if let Some(session) = event["session_id"].as_str() {
            self.session = Some(session.into());
        }
        match string(event, "type") {
            "stream_event" => {
                let update = &event["event"];
                if update["type"] == "message_start" {
                    self.streamed = false;
                }
                if update["delta"]["type"] == "text_delta" {
                    let text = string(&update["delta"], "text");
                    self.message(text, !self.streamed, emit);
                    self.streamed |= !text.is_empty();
                }
            }
            "assistant" | "user" => {
                for block in event["message"]["content"].as_array().into_iter().flatten() {
                    match string(block, "type") {
                        // Claude repeats streamed text as a complete assistant message.
                        "text" if event["type"] == "assistant" && !self.streamed => {
                            self.message(string(block, "text"), true, emit)
                        }
                        "tool_use" => {
                            let input = &block["input"];
                            let detail = ["file_path", "command", "pattern"]
                                .into_iter()
                                .map(|key| string(input, key))
                                .find(|s| !s.is_empty())
                                .unwrap_or_default();
                            let name = string(block, "name");
                            let id = string(block, "id");
                            self.tool(
                                id,
                                format!("{name} {detail}").trim(),
                                ToolStatus::Running,
                                emit,
                            );
                            if matches!(name, "Edit" | "Write")
                                && let Some(tool) = self.tools.get_mut(id)
                            {
                                tool.path = input["file_path"].as_str().map(str::to_owned);
                            }
                        }
                        "tool_result" => {
                            let id = string(block, "tool_use_id");
                            let Some(tool) = self.tools.get_mut(id) else {
                                continue;
                            };
                            let label = tool.label.clone();
                            let failed = block["is_error"] == true;
                            if let Some(path) = tool.path.take()
                                && !failed
                            {
                                self.file(cwd, &path);
                            }
                            self.tool(
                                id,
                                &label,
                                if failed {
                                    ToolStatus::Failed
                                } else {
                                    ToolStatus::Done
                                },
                                emit,
                            );
                        }
                        _ => {}
                    }
                }
            }
            "result" if event["is_error"] == true => {
                let errors = claude_errors(event);
                self.failure = Some(
                    event["result"]
                        .as_str()
                        .filter(|s| !s.is_empty())
                        .unwrap_or(&errors)
                        .into(),
                );
            }
            "result" => {
                self.finish_turn(event);
                if self.text.is_empty() {
                    self.message(string(event, "result"), false, emit);
                }
            }
            _ => {}
        }
    }

    pub fn read(
        &mut self,
        provider: Provider,
        cwd: &Path,
        event: &Value,
        emit: &mut impl FnMut(Event),
    ) {
        match provider {
            Provider::Codex => self.codex(event, cwd, emit),
            Provider::Claude => self.claude(event, cwd, emit),
        }
    }

    pub fn finish(
        self,
        provider: Provider,
        exited_ok: bool,
        diagnostics: &str,
    ) -> Result<Completion> {
        if !exited_ok || !self.success {
            let error = self
                .failure
                .as_deref()
                .filter(|s| !s.trim().is_empty())
                .unwrap_or(diagnostics.trim());
            if error.is_empty() {
                bail!("{} exited before completing a turn.", provider.name());
            }
            bail!("{}", error.chars().take(1800).collect::<String>());
        }
        Ok(Completion {
            text: self.text,
            files: self.files,
            session_id: self.session,
            usage: self.usage,
        })
    }
}
