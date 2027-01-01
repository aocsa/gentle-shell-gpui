//! The Projects messages of the session relay (contract: `docs/projects.md`,
//! "Client messages"): what the machine's owner asks of a server's Projects
//! engine, and the view of a project the app draws its panel from.
//!
//! Behind `"projects": 1` in the server's `hello` ([`supports_projects`]).
//! Every request has an `id` and is answered once with it, by the message
//! named below or by `{"type":"error","id","message"}`:
//!
//! | Request | Answer |
//! | --- | --- |
//! | `project_list` | `projects` `{projects:[ProjectSummary], unreadable:[{file, error}]}` |
//! | `project_create {name, folder?, launch?}` | `project_created` `{project, session}` |
//! | `project_adopt {session, name?, launch?}` | `project_adopted` `{project, session}` |
//! | `project_get {project}` | `project` `{project: ProjectView}` |
//! | `project_edit {project, edit}` | `project_edited` `{revision}`; `edit` is one [`ProjectEdit`], among them `{"do":"add_files","files":[{machine, path}]}` and `{"do":"view","view","name?","artifact?":{thing, name}}` |
//! | `project_thread {project, thread, do, name?}` | `project_thread_done` `{revision}` |
//! | `project_refresh_pulls {project}` | `project_pulls_refreshed` `{}` |
//! | `project_remove {project}` | `project_removed` `{}` |
//!
//! | `project_answer {project, thread, dialog, value\|confirmed\|cancelled}` | `project_answered` `{}` |
//!
//! A client that sent `project_list` gets `projects_changed {project,
//! revision}` on every later change, and asks again for what it shows.
//! `project_answer` answers a thread's question wherever the thread runs,
//! on this machine or another ([`ThreadAnswer`]).

use gentle_core::projects::model::{
    Pin, Place, Plan, Project, ProjectFile, PullState, View, ViewArtifact,
};
use gentle_core::projects::prompt::ProjectContext;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::{ID_LIMIT, Launch, PATH_LIMIT, id, launch};

/// The longest name of a project or a thread.
pub const NAME_LIMIT: usize = 120;

/// The most files one `add_files` edit may carry before core's own limit
/// (`FILES_AT_ONCE`) is applied: a bound on the input.
pub const FILES_LIMIT: usize = 1_000;

/// Whether a server's `hello` says it runs projects for its owner.
pub fn supports_projects(hello: &Value) -> bool {
    hello["projects"]
        .as_u64()
        .is_some_and(|version| version >= 1)
}

/// The request types of this module, for the relay's parser and its errors.
pub const REQUESTS: [&str; 8] = [
    "project_list",
    "project_create",
    "project_adopt",
    "project_get",
    "project_edit",
    "project_thread",
    "project_refresh_pulls",
    "project_remove",
];

/// One request of the owner to the Projects engine.
#[derive(Debug, Clone, PartialEq)]
pub enum ProjectRequest {
    List,
    Create {
        name: String,
        folder: Option<String>,
        launch: Option<Launch>,
    },
    Adopt {
        session: String,
        name: Option<String>,
        launch: Option<Launch>,
    },
    Get {
        project: String,
    },
    Edit {
        project: String,
        edit: ProjectEdit,
    },
    Thread {
        project: String,
        thread: String,
        act: ThreadAct,
    },
    RefreshPulls {
        project: String,
    },
    Remove {
        project: String,
    },
}

/// One change of a project's record by a person, tagged by `do`.
#[derive(Debug, Clone, PartialEq)]
pub enum ProjectEdit {
    /// `{"do":"name","name"}`: what the project is called.
    Name { name: String },
    /// `{"do":"instructions","text"}`.
    Instructions { text: String },
    /// `{"do":"memory","memory","was"}`: the memory a person edited from `was`.
    Memory { memory: String, was: String },
    /// `{"do":"place","machine","place"}`: `place` null no longer lets
    /// threads run there.
    Place {
        machine: String,
        place: Option<Place>,
    },
    /// `{"do":"reacts","on"}`: whether threads hear of their pull requests.
    Reacts { on: bool },
    /// `{"do":"reviews","reviews":"ask"|"skip"}`: whether Gentle AI's
    /// review questions of the project's sessions wait for the person or get
    /// their own skip (`docs/projects.md`, "Code reviews").
    Reviews { skip: bool },
    /// `{"do":"remove_file","file"}`.
    RemoveFile { file: ProjectFile },
    /// `{"do":"add_files","files":[{machine, path}]}`: files or folders a
    /// person adds; one there already moves to the end.
    AddFiles { files: Vec<ProjectFile> },
    /// `{"do":"pin","pin","pinned"}`.
    Pin { pin: Pin, pinned: bool },
    /// `{"do":"add_view"}`: an empty custom view, the last tab.
    AddView,
    /// `{"do":"view","view","name?","artifact?":{thing, name}}`: renames a
    /// custom view, or has it show another artifact of the project (its
    /// `thing` the file's full path), or both.
    View {
        view: String,
        name: Option<String>,
        artifact: Option<ViewArtifact>,
    },
    /// `{"do":"remove_view","view"}`.
    RemoveView { view: String },
}

/// What a person does to a thread.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ThreadAct {
    /// Stops its run, as a person: the orchestrator hears of it.
    Stop,
    /// Puts it away.
    Resolve,
    Reopen,
    Rename {
        name: String,
    },
}

impl ProjectRequest {
    /// `message`, of type `kind` (one of [`REQUESTS`]), validated; with its id.
    pub fn parse(kind: &str, message: &Value) -> Result<(String, Self), String> {
        let request_id = id(message, "id")?;
        let project = || id(message, "project");
        let request = match kind {
            "project_list" => Self::List,
            "project_create" => Self::Create {
                name: name(message, "name")?.ok_or("a project needs a name")?,
                folder: text(message, "folder")?,
                launch: launch(message)?,
            },
            "project_adopt" => Self::Adopt {
                session: id(message, "session")?,
                name: name(message, "name")?,
                launch: launch(message)?,
            },
            "project_get" => Self::Get {
                project: project()?,
            },
            "project_edit" => Self::Edit {
                project: project()?,
                edit: ProjectEdit::parse(&message["edit"])?,
            },
            "project_thread" => Self::Thread {
                project: project()?,
                thread: id(message, "thread")?,
                act: match message["do"].as_str() {
                    Some("stop") => ThreadAct::Stop,
                    Some("resolve") => ThreadAct::Resolve,
                    Some("reopen") => ThreadAct::Reopen,
                    Some("rename") => ThreadAct::Rename {
                        name: name(message, "name")?.ok_or("rename needs a name")?,
                    },
                    _ => return Err("do must be stop, resolve, reopen or rename".into()),
                },
            },
            "project_refresh_pulls" => Self::RefreshPulls {
                project: project()?,
            },
            "project_remove" => Self::Remove {
                project: project()?,
            },
            other => return Err(format!("unknown message type {other:?}")),
        };
        Ok((request_id, request))
    }

    /// The request as a client sends it, under `id`.
    pub fn to_json(&self, id: &str) -> Value {
        let mut message = match self {
            Self::List => json!({"type": "project_list"}),
            Self::Create {
                name,
                folder,
                launch,
            } => json!({"type": "project_create", "name": name, "folder": folder,
                "launch": launch.as_ref().map(Launch::to_json)}),
            Self::Adopt {
                session,
                name,
                launch,
            } => json!({"type": "project_adopt", "session": session, "name": name,
                "launch": launch.as_ref().map(Launch::to_json)}),
            Self::Get { project } => json!({"type": "project_get", "project": project}),
            Self::Edit { project, edit } => {
                json!({"type": "project_edit", "project": project, "edit": edit.to_json()})
            }
            Self::Thread {
                project,
                thread,
                act,
            } => {
                let mut message =
                    json!({"type": "project_thread", "project": project, "thread": thread});
                message["do"] = json!(match act {
                    ThreadAct::Stop => "stop",
                    ThreadAct::Resolve => "resolve",
                    ThreadAct::Reopen => "reopen",
                    ThreadAct::Rename { name } => {
                        message["name"] = json!(name);
                        "rename"
                    }
                });
                message
            }
            Self::RefreshPulls { project } => {
                json!({"type": "project_refresh_pulls", "project": project})
            }
            Self::Remove { project } => json!({"type": "project_remove", "project": project}),
        };
        message["id"] = json!(id);
        if let Some(fields) = message.as_object_mut() {
            fields.retain(|_, value| !value.is_null());
        }
        message
    }
}

/// `edit[field]`, read as its type.
fn of<T: serde::de::DeserializeOwned>(edit: &Value, field: &str) -> Result<T, String> {
    serde_json::from_value(edit[field].clone()).map_err(|error| format!("edit's {field}: {error}"))
}

impl ProjectEdit {
    fn parse(edit: &Value) -> Result<Self, String> {
        let string = |field: &str| {
            edit[field]
                .as_str()
                .map(str::to_string)
                .ok_or(format!("edit needs {field} as text"))
        };
        Ok(match edit["do"].as_str() {
            Some("name") => Self::Name {
                name: name(edit, "name")?.ok_or("a project needs a name")?,
            },
            Some("instructions") => Self::Instructions {
                text: string("text")?,
            },
            Some("memory") => Self::Memory {
                memory: string("memory")?,
                was: string("was")?,
            },
            Some("place") => Self::Place {
                machine: id(edit, "machine")?,
                place: match &edit["place"] {
                    Value::Null => None,
                    _ => Some(of(edit, "place")?),
                },
            },
            Some("reacts") => Self::Reacts {
                on: edit["on"]
                    .as_bool()
                    .ok_or("edit needs on as true or false")?,
            },
            Some("reviews") => Self::Reviews {
                skip: match edit["reviews"].as_str() {
                    Some("ask") => false,
                    Some("skip") => true,
                    _ => return Err("edit needs reviews as ask or skip".into()),
                },
            },
            Some("remove_file") => Self::RemoveFile {
                file: of(edit, "file")?,
            },
            Some("add_files") => {
                let files: Vec<ProjectFile> = of(edit, "files")?;
                // Core keeps to its own limits; this only bounds the input.
                if files.len() > FILES_LIMIT
                    || files.iter().any(|file| {
                        file.path.is_empty()
                            || file.path.len() > PATH_LIMIT
                            || file.machine.is_empty()
                            || file.machine.len() > ID_LIMIT
                    })
                {
                    return Err(format!(
                        "edit's files are at most {FILES_LIMIT}, each a machine and a path of 1 to {PATH_LIMIT} bytes"
                    ));
                }
                Self::AddFiles { files }
            }
            Some("pin") => Self::Pin {
                pin: of(edit, "pin")?,
                pinned: edit["pinned"].as_bool().ok_or("edit needs pinned")?,
            },
            Some("add_view") => Self::AddView,
            Some("view") => Self::View {
                view: id(edit, "view")?,
                name: text(edit, "name")?,
                artifact: match &edit["artifact"] {
                    Value::Null => None,
                    _ => {
                        let artifact: ViewArtifact = of(edit, "artifact")?;
                        if artifact.thing.is_empty() || artifact.thing.len() > PATH_LIMIT {
                            return Err(format!(
                                "edit's artifact needs a thing of 1 to {PATH_LIMIT} bytes"
                            ));
                        }
                        Some(artifact)
                    }
                },
            },
            Some("remove_view") => Self::RemoveView {
                view: id(edit, "view")?,
            },
            _ => return Err("edit's do is not a change of a project".into()),
        })
    }

    fn to_json(&self) -> Value {
        match self {
            Self::Name { name } => json!({"do": "name", "name": name}),
            Self::Instructions { text } => json!({"do": "instructions", "text": text}),
            Self::Memory { memory, was } => json!({"do": "memory", "memory": memory, "was": was}),
            Self::Place { machine, place } => {
                json!({"do": "place", "machine": machine, "place": place})
            }
            Self::Reacts { on } => json!({"do": "reacts", "on": on}),
            Self::Reviews { skip } => {
                json!({"do": "reviews", "reviews": if *skip { "skip" } else { "ask" }})
            }
            Self::RemoveFile { file } => json!({"do": "remove_file", "file": file}),
            Self::AddFiles { files } => json!({"do": "add_files", "files": files}),
            Self::Pin { pin, pinned } => json!({"do": "pin", "pin": pin, "pinned": pinned}),
            Self::AddView => json!({"do": "add_view"}),
            Self::View {
                view,
                name,
                artifact,
            } => {
                let mut edit = json!({"do": "view", "view": view});
                if let Some(name) = name {
                    edit["name"] = json!(name);
                }
                if let Some(artifact) = artifact {
                    edit["artifact"] = json!(artifact);
                }
                edit
            }
            Self::RemoveView { view } => json!({"do": "remove_view", "view": view}),
        }
    }
}

/// `message[field]` as a name: trimmed, 1 to [`NAME_LIMIT`] characters; none
/// when absent.
fn name(message: &Value, field: &str) -> Result<Option<String>, String> {
    match message.get(field) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(name)) => {
            let name = name.trim();
            if name.is_empty() || name.chars().count() > NAME_LIMIT || name.contains('\n') {
                return Err(format!(
                    "{field} must be one line of 1 to {NAME_LIMIT} characters"
                ));
            }
            Ok(Some(name.to_string()))
        }
        Some(_) => Err(format!("{field} must be text")),
    }
}

/// `message[field]` as text, when given.
fn text(message: &Value, field: &str) -> Result<Option<String>, String> {
    match message.get(field) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(text)) if text.len() <= 4 * ID_LIMIT * 8 => Ok(Some(text.clone())),
        Some(_) => Err(format!("{field} must be text")),
    }
}

/// A project in the list.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProjectSummary {
    pub id: String,
    pub name: String,
    /// The orchestrator's session.
    pub session: String,
    pub revision: u64,
    /// Threads not resolved, those with an open question, and those at work.
    pub threads: usize,
    pub needs: usize,
    pub working: usize,
    /// When something last happened in it (Unix ms).
    pub last_activity: i64,
    /// The sessions of its threads, resolved ones too; none from an older
    /// server.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub sessions: Vec<String>,
}

/// A saved project the server can't read: kept as it is.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Unreadable {
    pub file: String,
    pub error: String,
}

/// How a thread's last run stands.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "lowercase")]
pub enum RunView {
    #[default]
    Idle,
    Busy,
    Failed {
        reason: String,
    },
}

/// The question a thread waits on a person for: its session's dialog, the
/// first of those still open, whole (the session list cuts a long one).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct QuestionView {
    /// The dialog's id, which `answer` takes.
    pub dialog: String,
    /// Its title.
    pub text: String,
    /// `select`, `confirm`, `input` or `editor`; absent from an older server.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub method: Option<String>,
    /// A `confirm`'s words under its title.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
    /// A `select`'s choices, in order; a `project_ask`'s choices.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub options: Vec<String>,
    /// What hangs on a `project_ask`'s answer, when its agent said.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub why: Option<String>,
}

/// A pull request of a thread, with its state when known.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PullView {
    pub url: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub is: Option<PullState>,
}

/// A thread as the panel draws it: what `gentle_core::projects::threads`
/// takes to put it in a group, and what it shows.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ThreadView {
    /// Its session, which is also its key in the record.
    pub session: String,
    pub name: String,
    pub archived: bool,
    pub run: RunView,
    /// When it last did something (Unix ms); 0 while nothing was heard yet.
    pub last_activity: i64,
    /// When its last run answered or failed (Unix ms): news for a person who
    /// didn't have it open then. 0 while none did, and after a stop.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub ended: i64,
    /// When it started (Unix ms), for the one nothing is heard of.
    pub started: i64,
    pub machine: String,
    pub folder: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub line: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub steps: Option<Plan>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub question: Option<QuestionView>,
    /// Every question it waits on a person for, in the order asked:
    /// `question` is the first.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub questions: Vec<QuestionView>,
    pub pulls: Vec<PullView>,
    pub files: Vec<ProjectFile>,
    /// Its last answer.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub answer: Option<String>,
    /// Why its machine can't be reached now, while it can't: what is shown
    /// of it is what was last known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub offline: Option<String>,
}

fn is_zero(at: &i64) -> bool {
    *at == 0
}

impl ThreadView {
    /// When something last came of it that a person may not have seen: what
    /// it did, or the end of its run.
    pub fn news(&self) -> i64 {
        self.last_activity.max(self.ended)
    }
}

/// The settings of a project.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProjectSettings {
    /// Whether threads hear of their pull requests.
    pub reacts: bool,
}

/// A project as the panel draws it.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProjectView {
    pub id: String,
    pub name: String,
    pub revision: u64,
    /// The orchestrator's session, its folder and machine.
    pub session: String,
    pub folder: String,
    pub machine: String,
    pub threads: Vec<ThreadView>,
    /// The rules' record.
    pub record: Project,
    /// What the orchestrator is told of the project now.
    pub context: ProjectContext,
    pub places: Vec<Place>,
    pub views: Vec<View>,
    pub settings: ProjectSettings,
    /// The other machines its threads run on, and how their link stands.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub machines: Vec<MachineView>,
    /// The orchestrator's own open questions, in the order asked.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub questions: Vec<QuestionView>,
    /// The project's files the app can show: documents, widgets and boards,
    /// newest last.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub artifacts: Vec<ArtifactView>,
}

/// A file of a project the app can show (`docs/projects.md`, "Artifacts").
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ArtifactView {
    /// Its full path, which with its machine is its id.
    pub id: String,
    pub machine: String,
    /// Its file's name.
    pub name: String,
    /// `document` (Markdown), `widget` (an HTML page) or `board` (a canvas).
    pub kind: String,
    /// The session of the thread that added it; none: the orchestrator or a
    /// person.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thread: Option<String>,
    /// When it was last added (Unix ms); 0 when not known.
    #[serde(default)]
    pub added: i64,
    /// Changes with the file (its time and size); none while not known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
    /// The file went away.
    #[serde(default)]
    pub missing: bool,
}

/// The kind of artifact the file at `path` is, by its name: `document`,
/// `widget` or `board`; none for any other file.
pub fn artifact_kind(path: &str) -> Option<&'static str> {
    let name = path
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or(path)
        .to_ascii_lowercase();
    if name.ends_with(".md") || name.ends_with(".markdown") {
        Some("document")
    } else if name.ends_with(".html") || name.ends_with(".htm") {
        Some("widget")
    } else if name.ends_with(".canvas") || name.ends_with(".canvas.json") {
        Some("board")
    } else {
        None
    }
}

/// Another machine threads of a project run on, as its home reaches it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct MachineView {
    /// Its id, as a place names it (`ssh://…`, `tailscale://…`).
    pub machine: String,
    pub name: String,
    /// `connecting`, `connected` or `down`; `idle` while no link is kept
    /// to it (no open thread there).
    pub link: String,
    /// Why it is down, or was refused.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

/// `project_answer`: a person's answer, from the project's home, to the
/// question thread `thread` of project `project` waits on, wherever it runs.
#[derive(Debug, Clone)]
pub struct ThreadAnswer {
    pub project: String,
    pub thread: String,
    pub dialog: String,
    pub answer: crate::UiAnswer,
}

impl ThreadAnswer {
    /// `message`, a `project_answer`, validated; with its id.
    pub fn parse(message: &Value) -> Result<(String, Self), String> {
        Ok((
            id(message, "id")?,
            Self {
                project: id(message, "project")?,
                thread: id(message, "thread")?,
                dialog: id(message, "dialog")?,
                answer: super::answer(message)?,
            },
        ))
    }

    /// The request as a client sends it, under `id`.
    pub fn to_json(&self, id: &str) -> Value {
        let mut message = super::project_guests::answer_json(&self.answer);
        message["type"] = json!("project_answer");
        message["id"] = json!(id);
        message["project"] = json!(self.project);
        message["thread"] = json!(self.thread);
        message["dialog"] = json!(self.dialog);
        message
    }
}

/// `project_answered`: the answer to `project_answer`.
pub fn project_answered(id: &str) -> Value {
    json!({"type": "project_answered", "id": id})
}

impl ProjectView {
    /// The view in a `project` answer.
    pub fn parse(answer: &Value) -> Option<Self> {
        serde_json::from_value(answer["project"].clone()).ok()
    }
}

/// `projects`: the answer to `project_list`.
pub fn projects_answer(id: &str, projects: &[ProjectSummary], unreadable: &[Unreadable]) -> Value {
    json!({"type": "projects", "id": id, "projects": projects, "unreadable": unreadable})
}

/// `project_created` or `project_adopted`.
pub fn project_started(id: &str, adopted: bool, project: &str, session: &str) -> Value {
    let kind = if adopted {
        "project_adopted"
    } else {
        "project_created"
    };
    json!({"type": kind, "id": id, "project": project, "session": session})
}

/// `project`: the answer to `project_get`.
pub fn project_answer(id: &str, view: &ProjectView) -> Value {
    json!({"type": "project", "id": id, "project": view})
}

/// `project_edited` or `project_thread_done`, with the revision it made.
pub fn project_revised(id: &str, thread: bool, revision: u64) -> Value {
    let kind = if thread {
        "project_thread_done"
    } else {
        "project_edited"
    };
    json!({"type": kind, "id": id, "revision": revision})
}

/// `project_pulls_refreshed` or `project_removed`.
pub fn project_done(id: &str, removed: bool) -> Value {
    let kind = if removed {
        "project_removed"
    } else {
        "project_pulls_refreshed"
    };
    json!({"type": kind, "id": id})
}

/// What every client that asked for the list is told of a change.
pub fn projects_changed(project: &str, revision: u64) -> Value {
    json!({"type": "projects_changed", "project": project, "revision": revision})
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn requests_round_trip_and_bad_ones_are_refused() {
        let requests = [
            ProjectRequest::List,
            ProjectRequest::Create {
                name: "Shop".into(),
                folder: Some("/tmp".into()),
                launch: None,
            },
            ProjectRequest::Adopt {
                session: "s1".into(),
                name: None,
                launch: None,
            },
            ProjectRequest::Get {
                project: "p1".into(),
            },
            ProjectRequest::Edit {
                project: "p1".into(),
                edit: ProjectEdit::Memory {
                    memory: "- a".into(),
                    was: String::new(),
                },
            },
            ProjectRequest::Edit {
                project: "p1".into(),
                edit: ProjectEdit::Place {
                    machine: "local".into(),
                    place: None,
                },
            },
            ProjectRequest::Edit {
                project: "p1".into(),
                edit: ProjectEdit::AddFiles {
                    files: vec![ProjectFile {
                        machine: "local".into(),
                        path: "/w/plan.md".into(),
                    }],
                },
            },
            ProjectRequest::Edit {
                project: "p1".into(),
                edit: ProjectEdit::View {
                    view: "0123abcd".into(),
                    name: None,
                    artifact: Some(ViewArtifact {
                        thing: "/w/plan.md".into(),
                        name: "plan.md".into(),
                    }),
                },
            },
            ProjectRequest::Edit {
                project: "p1".into(),
                edit: ProjectEdit::View {
                    view: "0123abcd".into(),
                    name: Some("Plan".into()),
                    artifact: None,
                },
            },
            ProjectRequest::Thread {
                project: "p1".into(),
                thread: "t1".into(),
                act: ThreadAct::Rename {
                    name: "Docs".into(),
                },
            },
            ProjectRequest::Thread {
                project: "p1".into(),
                thread: "t1".into(),
                act: ThreadAct::Stop,
            },
            ProjectRequest::RefreshPulls {
                project: "p1".into(),
            },
            ProjectRequest::Remove {
                project: "p1".into(),
            },
        ];
        for request in requests {
            let message = request.to_json("r1");
            let kind = message["type"].as_str().unwrap().to_string();
            assert!(REQUESTS.contains(&kind.as_str()));
            assert_eq!(
                ProjectRequest::parse(&kind, &message),
                Ok(("r1".into(), request)),
                "{message}"
            );
        }
        for (kind, message) in [
            ("project_create", json!({"id": "r", "name": "  "})),
            ("project_create", json!({"id": "r"})),
            ("project_get", json!({"id": "r"})),
            (
                "project_edit",
                json!({"id": "r", "project": "p", "edit": {"do": "nope"}}),
            ),
            (
                "project_thread",
                json!({"id": "r", "project": "p", "thread": "t", "do": "fly"}),
            ),
            ("project_list", json!({})),
            (
                "project_edit",
                json!({"id": "r", "project": "p", "edit": {"do": "add_files", "files": "x"}}),
            ),
            (
                "project_edit",
                json!({"id": "r", "project": "p", "edit": {"do": "add_files",
                    "files": [{"machine": "local", "path": ""}]}}),
            ),
            (
                "project_edit",
                json!({"id": "r", "project": "p", "edit": {"do": "view", "view": "0123abcd",
                    "artifact": {"thing": "", "name": "x"}}}),
            ),
        ] {
            assert!(ProjectRequest::parse(kind, &message).is_err(), "{message}");
        }
    }

    #[test]
    fn the_apps_edits_of_files_and_views_are_read() {
        let (_, request) = ProjectRequest::parse(
            "project_edit",
            &json!({"type": "project_edit", "id": "r", "project": "p",
                "edit": {"do": "add_files", "files": [{"machine": "local", "path": "/w/a.md"}]}}),
        )
        .unwrap();
        assert!(matches!(
            request,
            ProjectRequest::Edit { edit: ProjectEdit::AddFiles { ref files }, .. } if files.len() == 1
        ));
        let (_, request) = ProjectRequest::parse(
            "project_edit",
            &json!({"type": "project_edit", "id": "r", "project": "p",
                "edit": {"do": "view", "view": "0123abcd",
                    "artifact": {"thing": "/w/a.md", "name": "a.md"}}}),
        )
        .unwrap();
        assert!(matches!(
            request,
            ProjectRequest::Edit {
                edit: ProjectEdit::View {
                    name: None,
                    artifact: Some(_),
                    ..
                },
                ..
            }
        ));
    }

    /// S12: the person's choice for review questions, `ask` or `skip` and
    /// nothing else, reads back as it was written.
    #[test]
    fn the_reviews_edit_is_ask_or_skip_and_reads_back() {
        for (reviews, skip) in [("ask", false), ("skip", true)] {
            let message = json!({"type": "project_edit", "id": "r", "project": "p",
                "edit": {"do": "reviews", "reviews": reviews}});
            let (_, request) = ProjectRequest::parse("project_edit", &message).unwrap();
            assert_eq!(
                request,
                ProjectRequest::Edit {
                    project: "p".into(),
                    edit: ProjectEdit::Reviews { skip },
                }
            );
            assert_eq!(request.to_json("r"), message);
        }
        for reviews in [json!("Skip"), json!("always"), json!(true), json!(null)] {
            let message = json!({"type": "project_edit", "id": "r", "project": "p",
                "edit": {"do": "reviews", "reviews": reviews}});
            assert!(
                ProjectRequest::parse("project_edit", &message).is_err(),
                "{message}"
            );
        }
    }

    #[test]
    fn a_view_reads_back_as_it_was_written() {
        let view = ProjectView {
            id: "p1".into(),
            name: "Shop".into(),
            revision: 3,
            session: "s1".into(),
            folder: "/w".into(),
            machine: "local".into(),
            threads: vec![ThreadView {
                session: "t1".into(),
                name: "Docs".into(),
                archived: false,
                run: RunView::Failed {
                    reason: "error".into(),
                },
                last_activity: 5,
                ended: 6,
                started: 1,
                machine: "local".into(),
                folder: "/w".into(),
                line: Some("Reading".into()),
                steps: None,
                question: Some(QuestionView {
                    dialog: "d1".into(),
                    text: "Go?".into(),
                    method: Some("select".into()),
                    options: vec!["Yes".into(), "No".into()],
                    ..QuestionView::default()
                }),
                questions: vec![QuestionView {
                    dialog: "d1".into(),
                    text: "Go?".into(),
                    ..QuestionView::default()
                }],
                pulls: vec![],
                files: vec![],
                answer: None,
                offline: Some("box is not reachable".into()),
            }],
            record: Project::default(),
            context: ProjectContext::default(),
            places: vec![],
            views: vec![],
            settings: ProjectSettings { reacts: true },
            machines: vec![MachineView {
                machine: "ssh://me@box".into(),
                name: "box".into(),
                link: "down".into(),
                error: Some("box is not reachable".into()),
            }],
            questions: vec![QuestionView {
                dialog: "q-1".into(),
                text: "Ship it?".into(),
                options: vec!["Yes".into(), "No".into()],
                why: Some("The release".into()),
                ..QuestionView::default()
            }],
            artifacts: vec![ArtifactView {
                id: "/w/plan.md".into(),
                machine: "local".into(),
                name: "plan.md".into(),
                kind: "document".into(),
                thread: Some("t1".into()),
                added: 4,
                version: Some("9-120".into()),
                missing: false,
            }],
        };
        let answer = project_answer("r1", &view);
        assert_eq!(answer["project"]["threads"][0]["run"]["state"], "failed");
        let question = &answer["project"]["threads"][0]["question"];
        assert_eq!(question["options"], json!(["Yes", "No"]));
        assert!(question["message"].is_null(), "left out when absent");
        // From an older server, without them.
        let older: QuestionView =
            serde_json::from_value(json!({"dialog": "d", "text": "Go?"})).unwrap();
        assert_eq!(older.options, Vec::<String>::new());
        assert_eq!(ProjectView::parse(&answer), Some(view));
        assert!(supports_projects(&json!({"projects": 1})));
        assert!(!supports_projects(&json!({})));
        // From an older server, without them.
        let older: ThreadView = serde_json::from_value(json!({"session": "t", "name": "A",
            "archived": false, "run": {"state": "idle"}, "lastActivity": 0, "started": 0,
            "machine": "local", "folder": "/w", "pulls": [], "files": []}))
        .unwrap();
        assert_eq!(older.offline, None);
        assert!(older.questions.is_empty());
        let summary: ProjectSummary = serde_json::from_value(json!({"id": "p", "name": "P",
            "session": "s", "revision": 1, "threads": 0, "needs": 0, "working": 0,
            "lastActivity": 0}))
        .unwrap();
        assert!(summary.sessions.is_empty());
        for (path, kind) in [
            ("/w/Plan.MD", Some("document")),
            ("/w/notes.markdown", Some("document")),
            ("/w/page.html", Some("widget")),
            ("C:\\w\\page.HTM", Some("widget")),
            ("/w/flow.canvas.json", Some("board")),
            ("/w/flow.canvas", Some("board")),
            ("/w/data.json", None),
            ("/w/md", None),
        ] {
            assert_eq!(artifact_kind(path), kind, "{path}");
        }
    }

    #[test]
    fn an_answer_from_home_reads_back() {
        let asked = ThreadAnswer {
            project: "p1".into(),
            thread: "t1".into(),
            dialog: "q1".into(),
            answer: crate::UiAnswer::Value("Red".into()),
        };
        let message = asked.to_json("r1");
        let (id, parsed) = ThreadAnswer::parse(&message).unwrap();
        assert_eq!(id, "r1");
        assert_eq!(parsed.to_json("r1"), message);
        assert!(
            ThreadAnswer::parse(&json!({"id": "r", "project": "p", "thread": "t",
            "dialog": "q"}))
            .is_err()
        );
    }
}
