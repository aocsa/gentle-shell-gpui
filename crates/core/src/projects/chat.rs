//! Which parts of a project conversation are for the agent alone, and
//! which name a thread or a request for the person reading it.

use crate::transcript::{Item, ToolStatus};
use serde_json::Value;

/// The custom message a delivery is.
pub const DELIVERY: &str = "gentle-projects";
/// The engine's news to an agent: never shown.
pub const NEWS: &str = "gentle-projects.news";
/// The engine's marker of a written section: never shown.
pub const BEGUN: &str = "gentle-projects.begun";
/// The command that carries a delivery: never shown as the person's.
pub const DELIVER: &str = "/gentle-projects:deliver";

/// The tools that hand work to a thread, and the field naming it.
pub const START: &str = "project_start_thread";
pub const MESSAGE: &str = "project_message_thread";
/// The orchestrator's own name in the tools: a message to it is no work for
/// a thread.
const MAIN: &str = "main";

/// Whether `item` is the engine's and never shows.
pub fn hides(item: &Item) -> bool {
    match item {
        Item::User { text, .. } => text.trim_start().starts_with(DELIVER),
        Item::Custom { kind, details, .. } if kind == DELIVERY => engine_note(details),
        Item::Custom { kind, .. } => kind == NEWS || kind == BEGUN,
        _ => false,
    }
}

/// Who signs what the engine itself tells an agent.
pub const ENGINE: &str = "Projects";

/// Whether a delivery is a note of the engine's for the agent alone, which
/// the original never draws: what came in while a thread ran without the
/// orchestrator asking (`heard`), and the word to go on after a restart (a
/// `task`). News of a pull request is shown, as the original shows it.
fn engine_note(details: &Value) -> bool {
    details["from"] == ENGINE && matches!(details["kind"].as_str(), Some("heard" | "task"))
}

/// The thread a call hands work to; none for other calls and for the
/// orchestrator itself.
pub fn handed(item: &Item) -> Option<String> {
    let Item::Tool {
        name, args, status, ..
    } = item
    else {
        return None;
    };
    // A call the engine refused (a start with `wait`) handed nothing.
    if *status == ToolStatus::Failed {
        return None;
    }
    let field = match name.as_str() {
        START => "name",
        MESSAGE => "to",
        _ => return None,
    };
    let named = args[field].as_str()?.trim();
    (!named.is_empty() && named != MAIN).then(|| named.to_string())
}

/// The Projects engine can prepend news to the result of a question.
/// A matching answer may also have text after the JSON record.
pub fn request_data(text: &str) -> Option<Value> {
    let at = text.rfind("{\"request\"")?;
    serde_json::Deserializer::from_str(&text[at..])
        .into_iter()
        .next()?
        .ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_last_request_can_follow_news_or_precede_a_note() {
        let message =
            r#"{"request":"before"} news: {"request":"after","answer":{"text":"ok"}} note"#;
        let request = request_data(message).unwrap();
        assert_eq!(request["request"], "after");
        assert_eq!(request["answer"]["text"], "ok");
        assert!(request_data("no request").is_none());
        assert!(request_data(r#"{"request":"x"} {"request":"y""#).is_none());
    }
}
