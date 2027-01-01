//! Saved projects: one file per project, `<state>/projects/<id>.json`,
//! owner-only and written atomically ([`crate::saved::write_private`]),
//! `version` 1. It holds the rules' record and what the engine needs to go
//! on after a restart: its sessions, what each was told, what came into each
//! thread's run, and the deliveries not yet confirmed. A file that can't be
//! read is kept as it is and reported ([`load`]); it is never written over.
//!
//! The server has no serde of its own: these are read and written as JSON
//! values here, the rules' types through theirs.

use std::path::{Path, PathBuf};

use gentle_core::projects::changes::Told;
use gentle_core::projects::model::Project;
use gentle_core::projects::reports::{Author, KeptQuestion, Outcome, RequestEnd, RunEntry, Settle};
use pi_rpc::remote::relay::projects::Unreadable;
use serde_json::{Map, Value, json};

/// The version of a saved project this server writes and reads.
pub const VERSION: u64 = 1;

/// How a session's last run stands.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Run {
    Idle,
    Busy,
    Failed(String),
}

/// Who stopped a thread's run.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stopper {
    Person,
    Orchestrator,
}

/// What came into a thread's run, kept until its end is told.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Input {
    /// Words: of the orchestrator (`main`), a person, another thread, or the
    /// engine itself (pull request news).
    Words { from: From, words: String },
    /// A question of the thread's that ended.
    Settled {
        request: String,
        end: RequestEnd,
        answer: Option<String>,
    },
}

/// Who wrote an input.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum From {
    Main,
    Person(String),
    Thread(String),
    Engine,
}

impl Input {
    /// The input as the rules read a run.
    pub fn entry(&self) -> RunEntry {
        match self {
            Input::Words { from, words } => RunEntry::Input {
                author: match from {
                    From::Main => Author::Conversation {
                        name: "main".into(),
                        main: true,
                    },
                    From::Person(name) => Author::Person { name: name.clone() },
                    From::Thread(name) => Author::Conversation {
                        name: name.clone(),
                        main: false,
                    },
                    From::Engine => Author::Plugin {
                        name: "Projects".into(),
                    },
                },
                words: words.clone(),
            },
            Input::Settled {
                request,
                end,
                answer,
            } => RunEntry::Settled {
                of: Settle::Question,
                request: request.clone(),
                status: *end,
                answer: answer.clone(),
            },
        }
    }
}

/// A session of the project: its orchestrator, or a thread.
#[derive(Clone, Debug, PartialEq)]
pub struct Member {
    pub session: String,
    /// Its conversation file, once its agent said it.
    pub file: Option<String>,
    pub folder: String,
    pub machine: String,
    /// A thread's name; the orchestrator's is the project's.
    pub name: String,
    /// Put away (resolved).
    pub archived: bool,
    pub run: Run,
    /// When it last did something (Unix ms); 0 while nothing was heard.
    pub last_activity: i64,
    /// When its last run answered or failed (Unix ms); 0 after a stop.
    pub ended: i64,
    pub started: i64,
    /// The model a thread was started with, as `provider/id`.
    pub model: Option<String>,
    /// The thinking effort it was started with.
    pub effort: Option<String>,
    /// Its agent is still to be given both: until it has answered with them.
    /// After that its conversation has them, and what a person chose there.
    pub model_due: bool,
    /// The worktree a thread works in, once it made one
    /// ([`super::worktrees`]).
    pub worktree: Option<String>,
    /// What it was told of the project, and the section it has.
    pub told: Option<Told>,
    pub section: Option<String>,
    /// What came into its run so far.
    pub inputs: Vec<Input>,
    /// A person's words that came while its run went on, queued by the
    /// agent for after it: they count for the next run, as in the original.
    pub later: Vec<Input>,
    /// Its questions, as its reports name them.
    pub questions: Vec<KeptQuestion>,
    /// Its last answer.
    pub answer: Option<String>,
    /// Who stopped the run under way.
    pub stop: Option<Stopper>,
    /// How often in a row a crash cut its run short without a new entry in
    /// its conversation, and how many entries it had at the last cut.
    pub cuts: u32,
    pub cut_at: Option<usize>,
    /// For a thread on another machine: the last entry of that machine's
    /// journal that was taken in ([`super::remote`]).
    pub guest_entry: u64,
}

impl Member {
    pub fn new(session: &str, folder: &str, machine: &str, name: &str, now: i64) -> Self {
        Self {
            session: session.into(),
            file: None,
            folder: folder.into(),
            machine: machine.into(),
            name: name.into(),
            archived: false,
            run: Run::Idle,
            last_activity: 0,
            ended: 0,
            started: now,
            model: None,
            effort: None,
            model_due: false,
            worktree: None,
            told: None,
            section: None,
            inputs: Vec::new(),
            later: Vec::new(),
            questions: Vec::new(),
            answer: None,
            stop: None,
            cuts: 0,
            cut_at: None,
            guest_entry: 0,
        }
    }

    /// What came into it: while its run goes on, it waits until its agent
    /// reads it ([`Self::later`]); else it comes into the run it starts.
    pub fn came_in(&mut self, input: Input) {
        if self.run == Run::Busy {
            self.later.push(input);
        } else {
            self.inputs.push(input);
        }
    }

    /// Whether it runs on another machine than this one.
    pub fn is_remote(&self) -> bool {
        self.machine != super::MACHINE
    }
}

/// What a delivery is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Task,
    Heard,
    Report,
    Pull,
    /// A person's answer to its question, or that they declined it.
    Answer,
}

impl Kind {
    pub fn name(self) -> &'static str {
        match self {
            Kind::Task => "task",
            Kind::Heard => "heard",
            Kind::Report => "report",
            Kind::Pull => "pull",
            Kind::Answer => "answer",
        }
    }
}

/// A message the engine gives an agent: saved before it is sent, dropped
/// once the agent says it is in its conversation.
#[derive(Clone, Debug, PartialEq)]
pub struct Delivery {
    pub id: String,
    /// The session it goes to.
    pub to: String,
    pub kind: Kind,
    pub from: String,
    /// The sender's session, when a member sent it: its line in the chat
    /// finds its thread after a rename.
    pub session: Option<String>,
    pub text: String,
    pub outcome: Option<Outcome>,
    /// Whether it starts a turn.
    pub turn: bool,
}

impl Delivery {
    /// Its JSON, as the prompt carries it (`docs/projects.md`).
    pub fn to_prompt(&self) -> Value {
        // News of a pull request waits for the run under way, as the
        // original's `whenBusy: "followUp"`.
        let when = if matches!(self.kind, Kind::Pull | Kind::Answer) {
            "followUp"
        } else {
            "steer"
        };
        let mut delivery = json!({"id": self.id, "kind": self.kind.name(), "from": self.from,
            "text": self.text, "when": when, "turn": self.turn});
        if let Some(outcome) = self.outcome {
            delivery["outcome"] = json!(outcome_name(outcome));
        }
        if let Some(session) = &self.session {
            delivery["session"] = json!(session);
        }
        delivery
    }
}

/// A question an agent asked with `project_ask`: saved with the project
/// until a person answers or declines it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Asked {
    /// Its id, which the agent was given and `project_answer` takes.
    pub id: String,
    /// The session that asked: a thread's, or the orchestrator's.
    pub session: String,
    pub question: String,
    pub choices: Vec<String>,
    pub why: Option<String>,
    /// When it was asked (Unix ms).
    pub at: i64,
}

impl Asked {
    fn to_json(&self) -> Value {
        let mut value = json!({"id": self.id, "session": self.session,
            "question": self.question, "choices": self.choices, "at": self.at});
        if let Some(why) = &self.why {
            value["why"] = json!(why);
        }
        value
    }

    fn of(value: &Value) -> Option<Self> {
        Some(Self {
            id: value["id"].as_str()?.to_string(),
            session: value["session"].as_str()?.to_string(),
            question: value["question"].as_str()?.to_string(),
            choices: value["choices"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|one| one.as_str().map(str::to_string))
                .collect(),
            why: value["why"].as_str().map(str::to_string),
            at: value["at"].as_i64().unwrap_or(0),
        })
    }
}

/// When a file was last added to a project, and, for one on another
/// machine, the version its machine read of it then.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Added {
    pub at: i64,
    pub version: Option<String>,
}

/// A project as saved.
#[derive(Clone, Debug, PartialEq)]
pub struct Saved {
    pub id: String,
    pub name: String,
    pub created: i64,
    pub revision: u64,
    pub record: Project,
    pub orchestrator: Member,
    pub threads: Vec<Member>,
    pub deliveries: Vec<Delivery>,
    /// When each file was added, by its key (`file_key`).
    pub added: std::collections::HashMap<String, Added>,
    /// The questions its agents asked that wait for a person, in order.
    pub questions: Vec<Asked>,
}

impl Saved {
    /// The member whose session is `session`.
    pub fn member(&self, session: &str) -> Option<&Member> {
        std::iter::once(&self.orchestrator)
            .chain(&self.threads)
            .find(|member| member.session == session)
    }

    pub fn member_mut(&mut self, session: &str) -> Option<&mut Member> {
        std::iter::once(&mut self.orchestrator)
            .chain(&mut self.threads)
            .find(|member| member.session == session)
    }

    pub fn to_json(&self) -> Value {
        json!({
            "version": VERSION,
            "id": self.id,
            "name": self.name,
            "created": self.created,
            "revision": self.revision,
            "record": self.record,
            "orchestrator": member_json(&self.orchestrator),
            "threads": self.threads.iter().map(member_json).collect::<Vec<_>>(),
            "deliveries": self.deliveries.iter().map(delivery_json).collect::<Vec<_>>(),
            "questions": self.questions.iter().map(Asked::to_json).collect::<Vec<_>>(),
            "added": self.added.iter().map(|(key, added)| {
                let mut one = json!({"at": added.at});
                if let Some(version) = &added.version {
                    one["version"] = json!(version);
                }
                (key.clone(), one)
            }).collect::<Map<String, Value>>(),
        })
    }

    pub fn from_json(value: &Value) -> Result<Self, String> {
        match value["version"].as_u64() {
            Some(VERSION) => {}
            Some(other) => return Err(format!("version {other} is not known here")),
            None => return Err("it has no version".into()),
        }
        let text = |field: &str| {
            value[field]
                .as_str()
                .map(str::to_string)
                .ok_or(format!("it has no {field}"))
        };
        Ok(Self {
            id: text("id")?,
            name: text("name")?,
            created: value["created"].as_i64().unwrap_or(0),
            revision: value["revision"].as_u64().unwrap_or(0),
            record: serde_json::from_value(value["record"].clone())
                .map_err(|error| format!("its record: {error}"))?,
            orchestrator: member_of(&value["orchestrator"])?,
            threads: value["threads"]
                .as_array()
                .ok_or("it has no threads")?
                .iter()
                .map(member_of)
                .collect::<Result<_, _>>()?,
            deliveries: value["deliveries"]
                .as_array()
                .ok_or("it has no deliveries")?
                .iter()
                .map(delivery_of)
                .collect::<Result<_, _>>()?,
            questions: value["questions"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(Asked::of)
                .collect(),
            added: value["added"]
                .as_object()
                .into_iter()
                .flatten()
                .map(|(key, added)| {
                    (
                        key.clone(),
                        Added {
                            at: added["at"].as_i64().unwrap_or(0),
                            version: added["version"].as_str().map(str::to_string),
                        },
                    )
                })
                .collect(),
        })
    }
}

fn outcome_name(outcome: Outcome) -> &'static str {
    match outcome {
        Outcome::Answered => "answered",
        Outcome::Failed => "failed",
        Outcome::Stopped => "stopped",
    }
}

fn end_name(end: RequestEnd) -> &'static str {
    match end {
        RequestEnd::Resolved => "resolved",
        RequestEnd::Declined => "declined",
        RequestEnd::Expired => "expired",
        RequestEnd::Closed => "closed",
    }
}

fn run_json(run: &Run) -> Value {
    match run {
        Run::Idle => json!("idle"),
        Run::Busy => json!("busy"),
        Run::Failed(reason) => json!({"failed": reason}),
    }
}

fn input_json(input: &Input) -> Value {
    match input {
        Input::Words { from, words } => {
            let (from, name) = match from {
                From::Main => ("main", None),
                From::Person(name) => ("person", Some(name)),
                From::Thread(name) => ("thread", Some(name)),
                From::Engine => ("engine", None),
            };
            json!({"from": from, "name": name, "words": words})
        }
        Input::Settled {
            request,
            end,
            answer,
        } => json!({"request": request, "end": end_name(*end), "answer": answer}),
    }
}

fn member_json(member: &Member) -> Value {
    let mut value = Map::new();
    let mut put = |key: &str, field: Value| {
        if !field.is_null() {
            value.insert(key.into(), field);
        }
    };
    put("session", json!(member.session));
    put("file", json!(member.file));
    put("folder", json!(member.folder));
    put("machine", json!(member.machine));
    put("name", json!(member.name));
    put("archived", json!(member.archived));
    put("run", run_json(&member.run));
    put("lastActivity", json!(member.last_activity));
    if member.ended != 0 {
        put("ended", json!(member.ended));
    }
    put("started", json!(member.started));
    put("model", json!(member.model));
    put("effort", json!(member.effort));
    if member.model_due {
        put("modelDue", json!(true));
    }
    put("worktree", json!(member.worktree));
    put(
        "told",
        member
            .told
            .as_ref()
            .and_then(|told| serde_json::to_value(told).ok())
            .unwrap_or(Value::Null),
    );
    put("section", json!(member.section));
    put(
        "inputs",
        member
            .inputs
            .iter()
            .map(input_json)
            .collect::<Vec<_>>()
            .into(),
    );
    if !member.later.is_empty() {
        put(
            "later",
            member
                .later
                .iter()
                .map(input_json)
                .collect::<Vec<_>>()
                .into(),
        );
    }
    put(
        "questions",
        member
            .questions
            .iter()
            .map(|one| json!({"request": one.request, "text": one.text}))
            .collect::<Vec<_>>()
            .into(),
    );
    put("answer", json!(member.answer));
    if member.cuts > 0 {
        put("cuts", json!(member.cuts));
    }
    put("cutAt", json!(member.cut_at));
    if member.guest_entry > 0 {
        put("guestEntry", json!(member.guest_entry));
    }
    put(
        "stop",
        match member.stop {
            Some(Stopper::Person) => json!("person"),
            Some(Stopper::Orchestrator) => json!("orchestrator"),
            None => Value::Null,
        },
    );
    Value::Object(value)
}

fn member_of(value: &Value) -> Result<Member, String> {
    let text = |field: &str| value[field].as_str().map(str::to_string);
    let session = text("session").ok_or("a member has no session")?;
    Ok(Member {
        session,
        file: text("file"),
        folder: text("folder").unwrap_or_default(),
        machine: text("machine").unwrap_or_else(|| super::MACHINE.into()),
        name: text("name").unwrap_or_default(),
        archived: value["archived"] == true,
        run: match &value["run"] {
            Value::String(run) if run == "busy" => Run::Busy,
            Value::Object(failed) => Run::Failed(
                failed
                    .get("failed")
                    .and_then(Value::as_str)
                    .unwrap_or("error")
                    .into(),
            ),
            _ => Run::Idle,
        },
        last_activity: value["lastActivity"].as_i64().unwrap_or(0),
        ended: value["ended"].as_i64().unwrap_or(0),
        started: value["started"].as_i64().unwrap_or(0),
        model: text("model"),
        effort: text("effort"),
        model_due: value["modelDue"] == true,
        worktree: text("worktree"),
        told: serde_json::from_value(value["told"].clone()).ok(),
        section: text("section"),
        inputs: value["inputs"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(input_of)
            .collect(),
        later: value["later"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(input_of)
            .collect(),
        questions: value["questions"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|one| {
                Some(KeptQuestion {
                    request: one["request"].as_str()?.into(),
                    text: one["text"].as_str()?.into(),
                })
            })
            .collect(),
        answer: text("answer"),
        cuts: value["cuts"].as_u64().unwrap_or(0) as u32,
        cut_at: value["cutAt"].as_u64().map(|at| at as usize),
        guest_entry: value["guestEntry"].as_u64().unwrap_or(0),
        stop: match value["stop"].as_str() {
            Some("person") => Some(Stopper::Person),
            Some("orchestrator") => Some(Stopper::Orchestrator),
            _ => None,
        },
    })
}

fn input_of(value: &Value) -> Option<Input> {
    if let Some(request) = value["request"].as_str() {
        let end = match value["end"].as_str()? {
            "resolved" => RequestEnd::Resolved,
            "declined" => RequestEnd::Declined,
            "expired" => RequestEnd::Expired,
            _ => RequestEnd::Closed,
        };
        return Some(Input::Settled {
            request: request.into(),
            end,
            answer: value["answer"].as_str().map(str::to_string),
        });
    }
    let name = value["name"].as_str().unwrap_or_default().to_string();
    let from = match value["from"].as_str()? {
        "main" => From::Main,
        "person" => From::Person(name),
        "thread" => From::Thread(name),
        _ => From::Engine,
    };
    Some(Input::Words {
        from,
        words: value["words"].as_str()?.into(),
    })
}

fn delivery_json(delivery: &Delivery) -> Value {
    let mut value = delivery.to_prompt();
    value["to"] = json!(delivery.to);
    value
}

fn delivery_of(value: &Value) -> Result<Delivery, String> {
    let text = |field: &str| {
        value[field]
            .as_str()
            .map(str::to_string)
            .ok_or(format!("a delivery has no {field}"))
    };
    Ok(Delivery {
        id: text("id")?,
        to: text("to")?,
        kind: match value["kind"].as_str() {
            Some("task") => Kind::Task,
            Some("heard") => Kind::Heard,
            Some("report") => Kind::Report,
            Some("pull") => Kind::Pull,
            Some("answer") => Kind::Answer,
            _ => return Err("a delivery's kind is not known".into()),
        },
        from: text("from")?,
        session: value["session"].as_str().map(str::to_string),
        text: text("text")?,
        outcome: match value["outcome"].as_str() {
            Some("answered") => Some(Outcome::Answered),
            Some("failed") => Some(Outcome::Failed),
            Some("stopped") => Some(Outcome::Stopped),
            _ => None,
        },
        turn: value["turn"].as_bool().unwrap_or(true),
    })
}

/// The folder of saved projects.
pub fn folder(state: &Path) -> PathBuf {
    state.join("projects")
}

/// The file of project `id`.
pub fn file(state: &Path, id: &str) -> PathBuf {
    folder(state).join(format!("{id}.json"))
}

/// Every saved project, and the files that can't be read, which stay.
pub fn load(state: &Path) -> (Vec<Saved>, Vec<Unreadable>) {
    let mut projects = Vec::new();
    let mut unreadable = Vec::new();
    let entries = match std::fs::read_dir(folder(state)) {
        Ok(entries) => entries,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return (projects, unreadable);
        }
        // Said, so that no one takes it for having no projects.
        Err(error) => {
            eprintln!("projects can't be read: {error}");
            unreadable.push(Unreadable {
                file: "projects".into(),
                error: error.to_string(),
            });
            return (projects, unreadable);
        }
    };
    let mut files: Vec<PathBuf> = entries
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| path.extension().is_some_and(|ext| ext == "json"))
        .collect();
    files.sort();
    for path in files {
        let name = path
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default();
        let read = std::fs::read_to_string(&path)
            .map_err(|error| error.to_string())
            .and_then(|text| {
                serde_json::from_str::<Value>(&text).map_err(|error| error.to_string())
            })
            .and_then(|value| Saved::from_json(&value));
        match read {
            Ok(saved) if path.file_stem().is_some_and(|stem| *stem == *saved.id) => {
                projects.push(saved)
            }
            Ok(_) => unreadable.push(Unreadable {
                file: name,
                error: "its id is not its name".into(),
            }),
            Err(error) => {
                eprintln!("project {name} can't be read, kept as it is: {error}");
                unreadable.push(Unreadable { file: name, error });
            }
        }
    }
    (projects, unreadable)
}

/// Write `text`, project `id`'s JSON, atomically and for the owner alone,
/// its folder's entry synced: it is there before anything it says is sent.
pub fn write(state: &Path, id: &str, text: &str) -> anyhow::Result<()> {
    let folder = folder(state);
    std::fs::create_dir_all(&folder)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        let _ = std::fs::set_permissions(&folder, std::fs::Permissions::from_mode(0o700));
    }
    let path = file(state, id);
    crate::saved::write_private(&path, text)?;
    crate::saved::sync_parent(&path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_saved_project_reads_back_as_it_was() {
        let mut thread = Member::new("t1", "/w", "local", "Docs", 5);
        thread.run = Run::Failed("error".into());
        thread.inputs = vec![
            Input::Words {
                from: From::Main,
                words: "write".into(),
            },
            Input::Words {
                from: From::Person("ana".into()),
                words: "more".into(),
            },
            Input::Settled {
                request: "q".into(),
                end: RequestEnd::Declined,
                answer: None,
            },
        ];
        thread.stop = Some(Stopper::Person);
        thread.cuts = 2;
        thread.effort = Some("high".into());
        thread.model_due = true;
        thread.ended = 6;
        thread.cut_at = Some(4);
        thread.guest_entry = 9;
        thread.later = vec![Input::Words {
            from: From::Person("ana".into()),
            words: "after".into(),
        }];
        thread.questions = vec![KeptQuestion {
            request: "q".into(),
            text: "\"Go?\"".into(),
        }];
        let saved = Saved {
            id: "p1".into(),
            name: "Shop".into(),
            created: 1,
            revision: 2,
            record: Project::default(),
            orchestrator: Member::new("s1", "/w", "local", "Shop", 1),
            threads: vec![thread],
            deliveries: vec![Delivery {
                id: "d1".into(),
                to: "s1".into(),
                kind: Kind::Report,
                from: "Docs".into(),
                session: Some("t1".into()),
                text: "Done".into(),
                outcome: Some(Outcome::Answered),
                turn: true,
            }],
            added: [(
                "file:local:/w/a.md".to_string(),
                Added {
                    at: 7,
                    version: None,
                },
            )]
            .into(),
            questions: vec![Asked {
                id: "q1".into(),
                session: "t1".into(),
                question: "Ship it?".into(),
                choices: vec!["Yes".into(), "No".into()],
                why: Some("The release".into()),
                at: 3,
            }],
        };
        let value = saved.to_json();
        assert_eq!(value["version"], VERSION);
        assert_eq!(Saved::from_json(&value), Ok(saved));
        let mut later = value.clone();
        later["version"] = json!(2);
        assert!(Saved::from_json(&later).is_err());
    }

    #[test]
    fn a_folder_of_projects_that_cant_be_read_is_reported_not_taken_for_none() {
        let state = std::env::temp_dir().join(format!(
            "gss-unlisted-{}-{}",
            std::process::id(),
            crate::saved::new_id()
        ));
        std::fs::create_dir_all(&state).unwrap();
        assert_eq!(load(&state), (Vec::new(), Vec::new()), "none saved yet");
        std::fs::write(folder(&state), "not a folder").unwrap();
        let (projects, unreadable) = load(&state);
        let _ = std::fs::remove_dir_all(&state);
        assert!(projects.is_empty());
        assert_eq!(unreadable.len(), 1, "{unreadable:?}");
        assert_eq!(unreadable[0].file, "projects");
    }
}
