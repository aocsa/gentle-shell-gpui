//! Threads of a project that run on another machine (contract:
//! `docs/projects.md`, "Other machines"): the project's home keeps one
//! connection to that machine's server as any of its owner's clients, and
//! asks it to run the thread's session there, a **guest**.
//!
//! Behind `"project_guests": 1` in the server's `hello`
//! ([`supports_project_guests`]), for the machine's owner only, as the
//! `project_*` requests are.
//!
//! | From the home | Answer |
//! | --- | --- |
//! | `project_guest_follow {id, home, after}` | `project_guest_following {id, guests:[GuestState]}`, then each entry of the journal after `after` |
//! | `project_guest_start {id, home, thread, name, folder?, model?, effort?}` | `project_guest_started {id, session, folder}` |
//! | `project_guest_do {id, thread, do, …}` | `project_guest_done {id}` |
//! | `project_guest_answer {call, ok, result?, error?}` | none |
//!
//! | To the home | What |
//! | --- | --- |
//! | `project_guest_call {call, thread, op, args}` | an agent's call, for the home's engine to decide |
//! | `project_guest_event {entry, thread, event}` | one entry of the guest machine's journal |
//!
//! A connection must follow a home (`project_guest_follow`) before it may
//! start, act on or answer for that home's guests, and it reaches only them.
//! Every text is bounded: ids as the relay's, a name as a project's, a
//! folder as a path, and a delivery's text, a call's arguments and an
//! answer's result at [`GUEST_TEXT_LIMIT`].

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::projects::{NAME_LIMIT, QuestionView};
use super::{ID_LIMIT, PATH_LIMIT, answer, id, saved_id};
use crate::UiAnswer;

/// Whether a server's `hello` says it runs threads of another machine's
/// projects.
pub fn supports_project_guests(hello: &Value) -> bool {
    hello["project_guests"]
        .as_u64()
        .is_some_and(|version| version >= 1)
}

/// The request types of this module, for the relay's parser.
pub const GUEST_REQUESTS: [&str; 4] = [
    "project_guest_follow",
    "project_guest_start",
    "project_guest_do",
    "project_guest_answer",
];

/// The longest delivery text, call arguments or call result, as JSON.
pub const GUEST_TEXT_LIMIT: usize = 4 * 1024 * 1024;

/// What a home asks of a machine that runs its threads.
#[derive(Debug, Clone)]
pub enum GuestRequest {
    /// Follow the journal of home `home` after entry `after`; a home
    /// following again only says what it has (`after`).
    Follow {
        id: String,
        home: String,
        after: u64,
    },
    /// Start the session of thread `thread`, or answer with the one it has.
    Start {
        id: String,
        home: String,
        thread: String,
        name: String,
        folder: Option<String>,
        model: Option<String>,
        /// The thinking effort its orchestrator has.
        effort: Option<String>,
        /// The permission mode its orchestrator's session has: it starts in
        /// it, as far as its machine allows.
        mode: Option<String>,
    },
    /// Act on guest `thread`.
    Do {
        id: String,
        thread: String,
        act: GuestAct,
    },
    /// The answer to agent call `call`.
    Answer {
        call: String,
        ok: bool,
        result: Option<Value>,
        error: Option<String>,
    },
}

/// What a home does to one of its guests, tagged by `do`.
#[derive(Debug, Clone)]
pub enum GuestAct {
    /// `deliver {delivery}`: a message for its agent, once.
    Deliver { delivery: GuestDelivery },
    /// `stop`: its run stops.
    Stop,
    /// `rename {name}`.
    Rename { name: String },
    /// `close`: its agent ends; its conversation stays.
    Close,
    /// `answer {dialog, value|confirmed|cancelled}`: a question of its agent.
    Answer { dialog: String, answer: UiAnswer },
    /// `set_model {model}`: `provider/id`, from its next run on.
    SetModel { model: String },
    /// `move {folder}`: it starts again there, on its conversation.
    Move { folder: String },
}

/// A message for a guest's agent, as the engine gives it
/// (`/gentle-projects:deliver`).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct GuestDelivery {
    pub id: String,
    pub kind: String,
    pub from: String,
    /// The sender's session, when a member sent it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session: Option<String>,
    pub text: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub outcome: Option<String>,
    pub when: String,
    pub turn: bool,
}

impl GuestDelivery {
    fn parse(value: &Value) -> Result<Self, String> {
        let delivery: Self =
            serde_json::from_value(value.clone()).map_err(|error| format!("delivery: {error}"))?;
        let bad = |what: &str| Err(format!("delivery: {what}"));
        if delivery.id.is_empty() || delivery.id.len() > ID_LIMIT {
            return bad("its id must be text of 1 to 256 bytes");
        }
        if !matches!(
            delivery.kind.as_str(),
            "task" | "heard" | "report" | "pull" | "answer"
        ) {
            return bad("its kind is task, heard, report, pull or answer");
        }
        if !matches!(delivery.when.as_str(), "steer" | "followUp") {
            return bad("its when is steer or followUp");
        }
        if delivery.from.len() > ID_LIMIT * 4
            || delivery.text.len() > GUEST_TEXT_LIMIT
            || delivery
                .session
                .as_ref()
                .is_some_and(|one| one.len() > ID_LIMIT)
        {
            return bad("it is too long");
        }
        if delivery
            .outcome
            .as_deref()
            .is_some_and(|outcome| !matches!(outcome, "answered" | "failed" | "stopped"))
        {
            return bad("its outcome is answered, failed or stopped");
        }
        Ok(delivery)
    }

    /// Its JSON, as the prompt carries it.
    pub fn to_json(&self) -> Value {
        serde_json::to_value(self).unwrap_or_default()
    }
}

/// `message[field]` as a home's or a thread's id: one a server saves.
fn saved(message: &Value, field: &str) -> Result<String, String> {
    match message[field].as_str() {
        Some(id) if saved_id(id) => Ok(id.to_string()),
        _ => Err(format!("{field} must be 16 hex digits")),
    }
}

/// `message[field]` as one line of 1 to [`NAME_LIMIT`] characters.
fn name(message: &Value, field: &str) -> Result<String, String> {
    match message[field].as_str().map(str::trim) {
        Some(name)
            if !name.is_empty() && name.chars().count() <= NAME_LIMIT && !name.contains('\n') =>
        {
            Ok(name.to_string())
        }
        _ => Err(format!(
            "{field} must be one line of 1 to {NAME_LIMIT} characters"
        )),
    }
}

/// `message[field]` as a folder, when given.
fn folder(message: &Value, field: &str) -> Result<Option<String>, String> {
    match message.get(field) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(folder))
            if !folder.trim().is_empty()
                && folder.len() <= PATH_LIMIT
                && !folder.contains('\0') =>
        {
            Ok(Some(folder.clone()))
        }
        Some(_) => Err(format!(
            "{field} must be a folder of 1 to {PATH_LIMIT} bytes"
        )),
    }
}

/// `message[field]` as a model, `provider/id`, when given.
fn model(message: &Value, field: &str) -> Result<Option<String>, String> {
    match message.get(field) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(model))
            if model.contains('/') && model.len() <= ID_LIMIT && !model.contains('\0') =>
        {
            Ok(Some(model.clone()))
        }
        Some(_) => Err(format!("{field} must be provider/id")),
    }
}

/// The length of `value` as JSON.
fn json_len(value: &Value) -> usize {
    serde_json::to_string(value).map_or(usize::MAX, |text| text.len())
}

impl GuestRequest {
    /// `message`, of type `kind` (one of [`GUEST_REQUESTS`]), validated.
    pub fn parse(kind: &str, message: &Value) -> Result<Self, String> {
        Ok(match kind {
            "project_guest_follow" => Self::Follow {
                id: id(message, "id")?,
                home: saved(message, "home")?,
                after: message["after"]
                    .as_u64()
                    .ok_or("after must be a whole number")?,
            },
            "project_guest_start" => Self::Start {
                id: id(message, "id")?,
                home: saved(message, "home")?,
                thread: saved(message, "thread")?,
                name: name(message, "name")?,
                folder: folder(message, "folder")?,
                model: model(message, "model")?,
                effort: match message.get("effort") {
                    None | Some(Value::Null) => None,
                    Some(Value::String(effort))
                        if !effort.is_empty()
                            && effort.len() <= 32
                            && effort.bytes().all(|b| b.is_ascii_alphanumeric()) =>
                    {
                        Some(effort.clone())
                    }
                    Some(_) => return Err("effort must be a word".into()),
                },
                mode: match message.get("mode") {
                    None | Some(Value::Null) => None,
                    Some(Value::String(mode))
                        if mode.parse::<crate::desktop_rpc::PermissionMode>().is_ok() =>
                    {
                        Some(mode.clone())
                    }
                    Some(_) => return Err("mode must be a permission mode".into()),
                },
            },
            "project_guest_do" => Self::Do {
                id: id(message, "id")?,
                thread: saved(message, "thread")?,
                act: match message["do"].as_str() {
                    Some("deliver") => GuestAct::Deliver {
                        delivery: GuestDelivery::parse(&message["delivery"])?,
                    },
                    Some("stop") => GuestAct::Stop,
                    Some("rename") => GuestAct::Rename {
                        name: name(message, "name")?,
                    },
                    Some("close") => GuestAct::Close,
                    Some("answer") => GuestAct::Answer {
                        dialog: id(message, "dialog")?,
                        answer: answer(message)?,
                    },
                    Some("set_model") => GuestAct::SetModel {
                        model: model(message, "model")?.ok_or("model must be provider/id")?,
                    },
                    Some("move") => GuestAct::Move {
                        folder: folder(message, "folder")?.ok_or("move needs a folder")?,
                    },
                    _ => {
                        return Err(
                            "do must be deliver, stop, rename, close, answer, set_model or move"
                                .into(),
                        );
                    }
                },
            },
            "project_guest_answer" => {
                let result = message.get("result").filter(|value| !value.is_null());
                let error = match message.get("error") {
                    None | Some(Value::Null) => None,
                    Some(Value::String(error)) if error.len() <= GUEST_TEXT_LIMIT => {
                        Some(error.clone())
                    }
                    Some(_) => return Err("error must be text".into()),
                };
                if result.is_some_and(|result| json_len(result) > GUEST_TEXT_LIMIT) {
                    return Err("result is too long".into());
                }
                Self::Answer {
                    call: id(message, "call")?,
                    ok: message["ok"].as_bool().ok_or("ok must be true or false")?,
                    result: result.cloned(),
                    error,
                }
            }
            other => return Err(format!("unknown message type {other:?}")),
        })
    }

    /// The request as a home sends it.
    pub fn to_json(&self) -> Value {
        let mut message = match self {
            Self::Follow { id, home, after } => {
                json!({"type": "project_guest_follow", "id": id, "home": home, "after": after})
            }
            Self::Start {
                id,
                home,
                thread,
                name,
                folder,
                model,
                effort,
                mode,
            } => json!({"type": "project_guest_start", "id": id, "home": home,
                "thread": thread, "name": name, "folder": folder, "model": model, "effort": effort, "mode": mode}),
            Self::Do { id, thread, act } => {
                let mut message = json!({"type": "project_guest_do", "id": id, "thread": thread});
                let (what, fields) = match act {
                    GuestAct::Deliver { delivery } => {
                        ("deliver", json!({"delivery": delivery.to_json()}))
                    }
                    GuestAct::Stop => ("stop", json!({})),
                    GuestAct::Rename { name } => ("rename", json!({"name": name})),
                    GuestAct::Close => ("close", json!({})),
                    GuestAct::Answer { dialog, answer } => {
                        let mut fields = answer_json(answer);
                        fields["dialog"] = json!(dialog);
                        ("answer", fields)
                    }
                    GuestAct::SetModel { model } => ("set_model", json!({"model": model})),
                    GuestAct::Move { folder } => ("move", json!({"folder": folder})),
                };
                message["do"] = json!(what);
                if let (Some(message), Value::Object(fields)) = (message.as_object_mut(), fields) {
                    message.extend(fields);
                }
                message
            }
            Self::Answer {
                call,
                ok,
                result,
                error,
            } => json!({"type": "project_guest_answer", "call": call, "ok": ok,
                "result": result, "error": error}),
        };
        if let Some(fields) = message.as_object_mut() {
            fields.retain(|_, value| !value.is_null());
        }
        message
    }
}

/// `answer` as an `answer`'s fields: `value`, `confirmed` or `cancelled`.
pub fn answer_json(answer: &UiAnswer) -> Value {
    match answer {
        UiAnswer::Value(value) => json!({"value": value}),
        UiAnswer::Confirmed(confirmed) => json!({"confirmed": confirmed}),
        UiAnswer::Cancelled => json!({"cancelled": true}),
    }
}

/// An answer's fields, as [`answer_json`] writes them.
pub fn parse_answer(fields: &Value) -> Result<UiAnswer, String> {
    answer(fields)
}

/// How a guest stands now, as the home is told when it follows: whether it
/// runs, and the questions its agent waits on a person for.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct GuestState {
    pub thread: String,
    pub busy: bool,
    #[serde(default)]
    pub questions: Vec<QuestionView>,
}

/// `project_guest_following`: the answer to `project_guest_follow`.
pub fn guest_following(id: &str, guests: &[GuestState]) -> Value {
    json!({"type": "project_guest_following", "id": id, "guests": guests})
}

/// The guests a `project_guest_following` tells of.
pub fn parse_guest_following(message: &Value) -> Option<Vec<GuestState>> {
    if message["type"] != "project_guest_following" {
        return None;
    }
    serde_json::from_value(message["guests"].clone()).ok()
}

/// `project_guest_started`: the answer to `project_guest_start`.
pub fn guest_started(id: &str, session: &str, folder: &str) -> Value {
    json!({"type": "project_guest_started", "id": id, "session": session, "folder": folder})
}

/// `project_guest_done`: the answer to `project_guest_do`.
pub fn guest_done(id: &str) -> Value {
    json!({"type": "project_guest_done", "id": id})
}

/// An agent's call, for the home.
pub fn guest_call(call: &str, thread: &str, op: &str, args: &Value) -> Value {
    json!({"type": "project_guest_call", "call": call, "thread": thread, "op": op, "args": args})
}

/// An agent's call, as a home reads it: its id, thread, op and arguments.
#[derive(Debug, Clone, PartialEq)]
pub struct GuestCall {
    pub call: String,
    pub thread: String,
    pub op: String,
    pub args: Value,
}

impl GuestCall {
    pub fn parse(message: &Value) -> Option<Self> {
        if message["type"] != "project_guest_call" {
            return None;
        }
        let op = message["op"].as_str().filter(|op| op.len() <= ID_LIMIT)?;
        let args = message.get("args").cloned().unwrap_or(json!({}));
        if json_len(&args) > GUEST_TEXT_LIMIT {
            return None;
        }
        Some(Self {
            call: id(message, "call").ok()?,
            thread: saved(message, "thread").ok()?,
            op: op.to_string(),
            args,
        })
    }
}

/// One entry of a guest machine's journal.
pub fn guest_event(entry: u64, thread: &str, event: &Value) -> Value {
    json!({"type": "project_guest_event", "entry": entry, "thread": thread, "event": event})
}

/// An entry of the journal, as a home reads it.
#[derive(Debug, Clone, PartialEq)]
pub struct GuestEvent {
    pub entry: u64,
    pub thread: String,
    pub event: Value,
}

impl GuestEvent {
    pub fn parse(message: &Value) -> Option<Self> {
        if message["type"] != "project_guest_event" {
            return None;
        }
        Some(Self {
            entry: message["entry"].as_u64()?,
            thread: saved(message, "thread").ok()?,
            event: message["event"].clone(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn guest_requests_round_trip_and_bad_ones_are_refused() {
        let home = "0123456789abcdef".to_string();
        let thread = "fedcba9876543210".to_string();
        let delivery = GuestDelivery {
            id: "d-1".into(),
            kind: "task".into(),
            from: "main".into(),
            session: Some("0123456789abcdef".into()),
            text: "Do it".into(),
            outcome: None,
            when: "steer".into(),
            turn: true,
        };
        let requests = [
            GuestRequest::Follow {
                id: "f".into(),
                home: home.clone(),
                after: 3,
            },
            GuestRequest::Start {
                id: "s".into(),
                home: home.clone(),
                thread: thread.clone(),
                name: "Docs".into(),
                folder: Some("/w".into()),
                model: Some("p/m".into()),
                effort: Some("high".into()),
                mode: Some("super-yolo".into()),
            },
            GuestRequest::Do {
                id: "d".into(),
                thread: thread.clone(),
                act: GuestAct::Deliver { delivery },
            },
            GuestRequest::Do {
                id: "d".into(),
                thread: thread.clone(),
                act: GuestAct::Answer {
                    dialog: "q1".into(),
                    answer: UiAnswer::Value("Red".into()),
                },
            },
            GuestRequest::Do {
                id: "d".into(),
                thread: thread.clone(),
                act: GuestAct::Move {
                    folder: "/x".into(),
                },
            },
            GuestRequest::Answer {
                call: "c1".into(),
                ok: true,
                result: Some(json!({"text": "x"})),
                error: None,
            },
        ];
        for request in requests {
            let message = request.to_json();
            let kind = message["type"].as_str().unwrap().to_string();
            assert!(GUEST_REQUESTS.contains(&kind.as_str()));
            let parsed = GuestRequest::parse(&kind, &message).unwrap();
            assert_eq!(parsed.to_json(), message);
        }
        let long = "x".repeat(GUEST_TEXT_LIMIT + 1);
        for (kind, message) in [
            (
                "project_guest_follow",
                json!({"id": "f", "home": "nope", "after": 0}),
            ),
            ("project_guest_follow", json!({"id": "f", "home": home})),
            (
                "project_guest_start",
                json!({"id": "s", "home": home, "thread": thread, "name": "x".repeat(121)}),
            ),
            (
                "project_guest_start",
                json!({"id": "s", "home": home, "thread": "../../etc", "name": "A"}),
            ),
            (
                "project_guest_do",
                json!({"id": "d", "thread": thread, "do": "deliver",
                    "delivery": {"id": "d", "kind": "task", "from": "main", "text": long,
                        "when": "steer", "turn": true}}),
            ),
            (
                "project_guest_do",
                json!({"id": "d", "thread": thread, "do": "fly"}),
            ),
            (
                "project_guest_answer",
                json!({"call": "c", "ok": true, "result": {"text": long}}),
            ),
        ] {
            assert!(GuestRequest::parse(kind, &message).is_err(), "{message}");
        }
        assert!(supports_project_guests(&json!({"project_guests": 1})));
        assert!(!supports_project_guests(&json!({"projects": 1})));
    }

    #[test]
    fn calls_and_events_read_back() {
        let thread = "fedcba9876543210";
        let call = guest_call("c1", thread, "begin", &json!({"fresh": true}));
        assert_eq!(
            GuestCall::parse(&call),
            Some(GuestCall {
                call: "c1".into(),
                thread: thread.into(),
                op: "begin".into(),
                args: json!({"fresh": true}),
            })
        );
        let event = guest_event(7, thread, &json!({"type": "agent_start"}));
        assert_eq!(GuestEvent::parse(&event).unwrap().entry, 7);
        let guests = vec![GuestState {
            thread: thread.into(),
            busy: true,
            questions: vec![],
        }];
        assert_eq!(
            parse_guest_following(&guest_following("f", &guests)),
            Some(guests)
        );
        assert!(matches!(
            parse_answer(&answer_json(&UiAnswer::Confirmed(false))),
            Ok(UiAnswer::Confirmed(false))
        ));
    }
}
