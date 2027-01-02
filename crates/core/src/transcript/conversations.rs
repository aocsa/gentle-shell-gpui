//! Project a session snapshot into timestamped user and assistant messages.
//! Tools belong to the message that requested them, even if their results
//! arrive out of order or the last call is still running.

use super::{Item, ToolStatus, Transcript, content_text, is_agent_wake};
use crate::projects::chat::DELIVER;
use serde_json::Value;
use std::{collections::HashMap, sync::Arc};

impl Transcript {
    /// Replace the history and restore pending calls only for an active turn.
    pub fn load_snapshot(&mut self, messages: &[Value], running: bool) {
        self.load_messages(messages);
        self.running = running;
        if running {
            self.resume(messages);
        }
    }
}

#[derive(Debug)]
pub struct Message {
    pub role: &'static str,
    /// Position in the snapshot, for clients that also read provider metadata.
    pub source_index: usize,
    pub text: String,
    pub timestamp: Option<u64>,
    /// Repeated call IDs share the last recorded call, including its arguments.
    pub tools: Vec<Arc<Tool>>,
}

#[derive(Debug)]
pub struct Tool {
    pub id: String,
    pub name: String,
    pub args: Value,
    pub status: ToolStatus,
}

/// A text timeline without hidden thinking, tool output or agent wake prompts.
pub fn history(messages: &[Value], running: bool) -> Vec<Message> {
    let mut transcript = Transcript::default();
    transcript.load_snapshot(messages, running);
    let mut calls = HashMap::new();
    for item in transcript.items {
        if let Item::Tool {
            call_id,
            name,
            args,
            status,
            ..
        } = item
        {
            calls.insert(
                call_id.clone(),
                Arc::new(Tool {
                    id: call_id,
                    name,
                    args,
                    status,
                }),
            );
        }
    }
    let mut rows = Vec::new();
    for (source_index, msg) in messages.iter().enumerate() {
        let content = &msg["content"];
        let mut tools = Vec::new();
        let (role, text) = match msg["role"].as_str() {
            Some("user") => {
                let text = content_text(content);
                if is_agent_wake(&text) || text.trim_start().starts_with(DELIVER) {
                    continue;
                }
                ("user", text)
            }
            Some("assistant") => {
                let mut parts: Vec<_> = content.as_str().into_iter().collect();
                for block in content.as_array().into_iter().flatten() {
                    if block["type"] == "text" {
                        parts.extend(block["text"].as_str());
                    } else if block["type"] == "toolCall"
                        && let Some(id) = block["id"].as_str()
                        && let Some(tool) = calls.get(id)
                    {
                        tools.push(Arc::clone(tool));
                    }
                }
                let text = parts.join("\n");
                if text.is_empty()
                    && tools.is_empty()
                    && !matches!(msg["stopReason"].as_str(), Some("error" | "aborted"))
                {
                    continue;
                }
                ("assistant", text)
            }
            _ => continue,
        };
        rows.push(Message {
            role,
            source_index,
            text,
            timestamp: msg["timestamp"].as_u64(),
            tools,
        });
    }
    rows
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn only_the_active_turn_keeps_unanswered_calls_running() {
        let messages = [
            json!({"role":"assistant","content":[{"type":"toolCall","id":"a","name":"read"}]}),
            json!({"role":"assistant","content":[
                {"type":"thinking","text":"hidden"},
                {"type":"toolCall","id":"b","name":"write","arguments":{"path":"a"}},
                {"type":"toolCall","id":"c","name":"edit"}]}),
            json!({"role":"toolResult","toolCallId":"b","content":"tool output"}),
        ];
        let rows = history(&messages, true);
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].tools[0].status, ToolStatus::Failed);
        assert_eq!(rows[1].text, "");
        assert_eq!(rows[1].tools[0].status, ToolStatus::Done);
        assert_eq!(rows[1].tools[1].status, ToolStatus::Running);
        assert_eq!(
            history(&messages, false)[1].tools[1].status,
            ToolStatus::Failed
        );
    }

    #[test]
    fn repeated_call_ids_share_the_last_record_without_copying_its_payload() {
        let messages = [
            json!({"role":"assistant","content":[{"type":"toolCall","id":"a","name":"write","arguments":{"path":"first"}}]}),
            json!({"role":"assistant","content":[{"type":"toolCall","id":"a","name":"write","arguments":{"path":"last"}}]}),
            json!({"role":"toolResult","toolCallId":"a"}),
        ];
        let rows = history(&messages, false);
        let call = &rows[0].tools[0];
        assert!(Arc::ptr_eq(call, &rows[1].tools[0]));
        assert_eq!(call.args["path"], "last");
        assert_eq!(call.status, ToolStatus::Done);
    }

    #[test]
    fn visible_messages_preserve_timestamps_and_provider_errors() {
        let messages = [
            json!({"role":"user","content":super::super::AGENT_WAKE}),
            json!({"role":"user","content":" /gentle-projects:deliver {}"}),
            json!({"role":"user","content":"hello","timestamp":123}),
            json!({"role":"assistant","content":[{"type":"thinking","text":"hidden"}]}),
            json!({"role":"assistant","content":"hello back"}),
            json!({"role":"assistant","stopReason":"error","errorMessage":"problem"}),
            json!({"role":"assistant","stopReason":"aborted"}),
        ];
        let rows = history(&messages, false);
        assert_eq!(rows.len(), 4);
        assert_eq!(rows[0].timestamp, Some(123));
        assert_eq!(rows[1].timestamp, None);
        assert_eq!(rows[1].text, "hello back");
        assert!(rows[2].text.is_empty());
        assert_eq!(messages[rows[2].source_index]["errorMessage"], "problem");
        assert_eq!(messages[rows[3].source_index]["stopReason"], "aborted");
    }
}
