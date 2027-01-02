//! The agents' calls to the engine (`docs/projects.md`, "Agent ↔ engine"):
//! `{"v":1,"op","args"}` in a `gentle-projects:call` dialog, answered with
//! `{"ok":true,"result"}` or `{"ok":false,"error"}` as the dialog's value.
//! Who asks is the session the dialog came from, never the JSON.
//!
//! The project tools are here too, with the original's refusals (`worker.ts`):
//! every error an agent reads begins with `projects: `.

use std::path::Path;
use std::sync::Arc;

use gentle_core::projects::changes::{Shown, Tell, Told, changes_text, what_to_tell};
use gentle_core::projects::model::{NAME_MAX, ProjectFile, ThreadStatus, ViewArtifact};
use gentle_core::projects::prompt::{
    Choices, Machine, NO_WAITING, OWN_COPY, Role, THREADS_COPY, machine_named, news_mark, not_here,
    not_own, thread_now, waits_for_thread,
};
use gentle_core::projects::pulls::{pull_address, pulls_in};
use gentle_core::projects::reports::{PERSON_MAX, QUOTE_MAX, quote};
use gentle_core::projects::steps::{file_key, file_name, one_line};
use gentle_core::projects::threads::{Group, thread_groups};
use pi_rpc::{UiAnswer, UiMethod, UiRequest};
use serde_json::{Value, json};

use super::engine::{self, context, role, tool_names};
use super::runs::{self, queue};
use super::store::{Added, From, Input, Kind, Member, Run, Stopper};
use super::{Inner, MACHINE, now, pulls, remote, worktrees};
use crate::host::Server;

/// The tools each role gets, as `hello` says them.
pub(crate) const ORCHESTRATOR_TOOLS: [&str; 13] = [
    "project_start_thread",
    "project_message_thread",
    "project_stop_thread",
    "project_update_thread",
    "project_threads",
    "project_note",
    "project_add_files",
    "project_show_artifact",
    "project_remember",
    "project_edit_memory",
    "project_ask",
    "project_make_worktree",
    "project_remove_worktree",
];
/// Those only the orchestrator has.
pub(crate) const ORCHESTRATORS_ONLY: [&str; 3] = [
    "project_start_thread",
    "project_stop_thread",
    "project_update_thread",
];
/// Gentle Shell's own tools that compete with threads: off for an
/// orchestrator.
const OFF_FOR_ORCHESTRATOR: [&str; 5] = [
    "subagent",
    "subagent_*",
    "orchestrator_*",
    "ask_user_question",
    "ask_user_choice",
];
/// Gentle Shell's own questions, which wait inside their call: off for a
/// thread too, which asks with `project_ask` and ends its turn.
pub(crate) const OFF_FOR_THREAD: [&str; 2] = ["ask_user_question", "ask_user_choice"];

pub const NOT_OURS: &str = "projects: this session belongs to no project";

/// Answers `request`, a call of session `session`'s agent.
pub fn answer(server: &Arc<Server>, session: &str, request: &UiRequest) {
    let UiMethod::Input { placeholder, .. } = &request.method else {
        return;
    };
    let call: Value = placeholder
        .as_deref()
        .and_then(|text| serde_json::from_str(text).ok())
        .unwrap_or_default();
    let op = call["op"].as_str().unwrap_or_default();
    let value = if call["v"] != 1 {
        json!({"ok": false, "error": "projects: this call's version is not known here"})
    } else {
        decide(server, session, op, &call["args"])
    };
    if let Some(process) = server
        .project_session(session)
        .and_then(|look| look.process)
        && let Err(error) = process.respond_ui(&request.id, UiAnswer::Value(value.to_string()))
    {
        eprintln!("project session {session}: could not answer its call {op}: {error:#}");
    }
}

/// The answer to call `op` with `args` of member `session`, wherever its
/// agent runs: `{"ok":true,"result"}` or `{"ok":false,"error"}`.
pub fn decide(server: &Arc<Server>, session: &str, op: &str, args: &Value) -> Value {
    let answered = {
        match op {
            "hello" => hello(server, session),
            "begin" => begin(server, session, args["fresh"] == true),
            "news" => news(server, session),
            "check" => check(server, session, args),
            "ran" => ran(server, session, args),
            "tool" => tool(server, session, args),
            "delivered" => {
                if let Some(id) = args["id"].as_str() {
                    runs::delivered(server, session, id);
                }
                Ok(json!({}))
            }
            other => Err(format!("projects: no such call {other:?}")),
        }
    };
    match answered {
        Ok(result) => json!({"ok": true, "result": result}),
        Err(error) => json!({"ok": false, "error": error}),
    }
}

/// The project and member session `session` is, for `work`, under the lock.
fn with<T>(
    server: &Server,
    session: &str,
    work: impl FnOnce(&mut Inner, usize) -> Result<T, String>,
) -> Result<T, String> {
    let mut inner = server.projects.inner.lock().unwrap();
    let at = inner.of(session).ok_or(NOT_OURS)?;
    work(&mut inner, at)
}

/// News given to `session` is confirmed: the next call of any kind came.
pub fn confirm_news(server: &Arc<Server>, session: &str) {
    let id = {
        let mut inner = server.projects.inner.lock().unwrap();
        let Some(at) = inner.of(session) else {
            return;
        };
        let Some(told) = inner
            .live
            .get_mut(session)
            .and_then(|live| live.news.take())
        else {
            return;
        };
        let member = inner.projects[at].member_mut(session).expect("a member");
        if let Some(was) = member.told.as_mut() {
            let entry = was.last.map_or(1, |last| last + 1);
            was.told(&told, entry);
        }
        inner.touch(at, false).0
    };
    let server = server.clone();
    super::apart("project-save", move || {
        server.projects.persist(&id);
    });
}

fn hello(server: &Arc<Server>, session: &str) -> Result<Value, String> {
    with(server, session, |inner, at| {
        let project = &inner.projects[at];
        Ok(match role(project, session) {
            Role::Orchestrator => json!({"role": "orchestrator", "tools": ORCHESTRATOR_TOOLS,
                "off": OFF_FOR_ORCHESTRATOR}),
            Role::Thread => {
                let tools: Vec<&str> = ORCHESTRATOR_TOOLS
                    .iter()
                    .copied()
                    .filter(|tool| !ORCHESTRATORS_ONLY.contains(tool))
                    .collect();
                json!({"role": "thread", "tools": tools, "off": OFF_FOR_THREAD})
            }
        })
    })
}

/// A new mark for news: 8 hex digits.
fn mark() -> String {
    crate::saved::new_id()[..8].to_string()
}

/// The section of `session`'s prompt: the same bytes until it must be
/// written anew (`fresh`: its conversation has none since a compaction or a
/// branch), and news of what changed since it was written.
fn begin(server: &Arc<Server>, session: &str, fresh: bool) -> Result<Value, String> {
    let machine = server.projects.machine.clone();
    let (result, id) = with(server, session, |inner, at| {
        let project = &inner.projects[at];
        let member = project.member(session).expect("a member");
        let role = role(project, session);
        let now = context(project, member, &machine);
        let names = tool_names();
        // A new thread's first section is the one written as it was started.
        let at_start = inner
            .live
            .get_mut(session)
            .is_some_and(|live| std::mem::take(&mut live.section_at_start));
        let project = &inner.projects[at];
        let member = project.member(session).expect("a member");
        let shown = Shown {
            section: member.section.as_deref(),
            started_anew: fresh && !at_start,
            last_news: member.told.as_ref().and_then(|told| told.last),
        };
        let tell = what_to_tell(member.told.as_ref(), &shown, role, &names, &now);
        let result = match tell {
            Tell::Keep { news } => {
                let section = member.section.clone().expect("a section is kept");
                let mark = member.told.as_ref().expect("it was told").mark.clone();
                let mut result = json!({"section": section});
                if let Some(news) = news {
                    result["news"] = json!(format!("{} {news}", news_mark(&mark)));
                    inner.live.entry(session.into()).or_default().news = Some(now);
                }
                return Ok((result, None));
            }
            Tell::Write => {
                let (section, told) = Told::written(role, &names, &now, &mark());
                let member = inner.projects[at].member_mut(session).expect("a member");
                member.section = Some(section.clone());
                member.told = Some(told);
                json!({"section": section})
            }
        };
        inner.live.entry(session.into()).or_default().news = None;
        Ok((result, Some(inner.touch(at, false).0)))
    })?;
    if let Some(id) = id {
        server.projects.persist(&id);
    }
    Ok(result)
}

/// What changed since `session` was last told; none when nothing did.
fn news(server: &Arc<Server>, session: &str) -> Result<Value, String> {
    let machine = server.projects.machine.clone();
    with(server, session, |inner, at| {
        let project = &inner.projects[at];
        let member = project.member(session).expect("a member");
        let Some(told) = &member.told else {
            return Ok(json!({}));
        };
        let now = context(project, member, &machine);
        let Some(text) = changes_text(role(project, session), &told.project, &now) else {
            return Ok(json!({}));
        };
        let text = format!("{} {text}", news_mark(&told.mark));
        inner.live.entry(session.into()).or_default().news = Some(now);
        Ok(json!({"text": text}))
    })
}

/// The machines a spawn's `machine` may name: this one, those the person
/// ticked in project `at`, and those of the host's list that run a server.
fn machines(server: &Server, inner: &Inner, at: usize) -> Vec<Machine> {
    let mut machines = vec![Machine {
        machine: MACHINE.into(),
        name: server.projects.machine.clone(),
    }];
    let mut add = |machine: &str, name: &str| {
        if machines.iter().all(|one| one.machine != machine) {
            machines.push(Machine {
                machine: machine.into(),
                name: name.into(),
            });
        }
    };
    for place in &inner.projects[at].record.places {
        add(&place.machine, &place.name);
    }
    for entry in server.listed_machines() {
        if let (Some(machine), Some(_)) = (
            entry["fingerprint"].as_str(),
            crate::hub::Target::of(&entry),
        ) {
            add(machine, entry["name"].as_str().unwrap_or(machine));
        }
    }
    machines
}

/// The machine `asked` means in project `at` (an id or a name; none: the
/// project's own), once [`why_not`] let it.
fn machine_meant(server: &Server, inner: &Inner, at: usize, asked: Option<&str>) -> String {
    let own = inner.projects[at].orchestrator.machine.clone();
    match asked {
        None => own,
        Some(asked) => machine_named(asked, &machines(server, inner, at)).unwrap_or(own),
    }
}

/// Why no thread of project `at` may work on `asked`, an id or a name;
/// without one, where the project does (the original's `whyNot`).
fn why_not(server: &Server, inner: &Inner, at: usize, asked: Option<&str>) -> Option<String> {
    let places = &inner.projects[at].record.places;
    let own = inner.projects[at].orchestrator.machine.clone();
    // A project on its own machine alone, or with none ticked, refuses
    // every other one.
    if places.is_empty() || engine::alone(&inner.projects[at]) {
        return asked.and_then(|asked| not_own(asked, Some(&own), &machines(server, inner, at)));
    }
    let known = asked.is_none_or(|asked| places.iter().any(|place| place.machine == asked));
    let machine = if known {
        Some(asked.unwrap_or(&own).to_string())
    } else {
        machine_named(asked.unwrap_or_default(), &machines(server, inner, at))
    };
    not_here(machine.as_deref(), places)
}

/// A call that its file's place decides: [`in_copy`].
struct Guard {
    /// Why it is refused when it is in the person's copy.
    why: &'static str,
    /// Its arguments, as moved into its worktree.
    moved: Option<Value>,
    /// Its own folder, where a relative path starts.
    folder: String,
}

/// Whether a call may go on: `{block}` when not, `{input}` with the
/// arguments to change.
fn check(server: &Arc<Server>, session: &str, args: &Value) -> Result<Value, String> {
    let tool = args["tool"].as_str().unwrap_or_default();
    let input = &args["input"];
    let decided = with(server, session, |inner, at| {
        let project = &inner.projects[at];
        let block = |why: String| Ok(Err(json!({"block": why})));
        let role = role(project, session);
        if role == Role::Thread && ORCHESTRATORS_ONLY.contains(&tool) {
            return block(thread_refusal(tool));
        }
        if role == Role::Orchestrator {
            if waits_for_thread(tool, input, &tool_names()) {
                return block(NO_WAITING.into());
            }
            let asked = input["machine"].as_str();
            let why = match tool {
                "project_start_thread" => why_not(server, inner, at, asked),
                "project_update_thread" if asked.is_some() => {
                    let moved = named(project.threads.as_slice(), input["name"].as_str());
                    let from = moved.map(|thread| thread.machine.as_str());
                    let target =
                        machine_named(asked.unwrap_or_default(), &machines(server, inner, at));
                    if target.is_some() && target.as_deref() == from {
                        None
                    } else {
                        why_not(server, inner, at, asked)
                    }
                }
                _ => None,
            };
            if let Some(why) = why {
                return block(why);
            }
        }
        // Its calls go into its worktree, when it has one; its edits stay out
        // of the person's copy unless the person let it.
        let member = project.member(session).expect("a member");
        let moved = worktrees::moved_input(member, tool, input);
        let let_in = inner.live.get(session).is_some_and(|live| live.own_copy);
        if matches!(tool, "edit" | "write") && !let_in {
            return Ok(Ok(Guard {
                why: match role {
                    Role::Orchestrator => OWN_COPY,
                    Role::Thread => THREADS_COPY,
                },
                moved,
                folder: member.folder.clone(),
            }));
        }
        Ok(Err(moved_answer(moved)))
    })?;
    // The file is looked at without the project's lock.
    let Guard { moved, folder, why } = match decided {
        Ok(guard) => guard,
        Err(answer) => return Ok(answer),
    };
    let path = moved.as_ref().unwrap_or(input)["path"].as_str();
    if path.is_some_and(|path| in_copy(&folder, path)) {
        return Ok(json!({"block": why}));
    }
    Ok(moved_answer(moved))
}

/// `check`'s answer for arguments that are `moved`, or go as they are.
fn moved_answer(moved: Option<Value>) -> Value {
    match moved {
        Some(input) => json!({"input": input}),
        None => json!({}),
    }
}

/// Whether `path`, as a file tool of a session working in `folder` reads it,
/// is in the person's copy of a repository ([`worktrees::in_persons_copy`]).
pub(super) fn in_copy(folder: &str, path: &str) -> bool {
    let home = || dirs::home_dir().unwrap_or_default();
    let path = if path == "~" {
        home()
    } else if let Some(rest) = path.strip_prefix("~/") {
        home().join(rest)
    } else {
        Path::new(folder).join(path)
    };
    worktrees::in_persons_copy(&path)
}

/// Why a thread may not use an orchestrator's tool.
pub(crate) fn thread_refusal(tool: &str) -> String {
    format!("projects: `{tool}` is the orchestrator's: a thread reports to it instead")
}

/// The thread called `name` among `threads`: of several, the one not
/// resolved.
fn named<'a>(threads: &'a [Member], name: Option<&str>) -> Option<&'a Member> {
    let conversations: Vec<(usize, Choices)> = threads
        .iter()
        .enumerate()
        .map(|(at, thread)| {
            (
                at,
                Choices {
                    name: Some(thread.name.clone()),
                    archived: thread.archived,
                    location: false,
                },
            )
        })
        .collect();
    thread_now(&conversations, name).map(|at| &threads[at])
}

/// A `bash` call of a thread ran: a pull request it opened is its own.
fn ran(server: &Arc<Server>, session: &str, args: &Value) -> Result<Value, String> {
    let command = args["command"].as_str().unwrap_or_default();
    let output = args["output"].clone();
    let opened = pulls_in("bash", &json!({"command": command}), &output);
    if opened.is_empty() {
        return Ok(json!({}));
    }
    let id = with(server, session, |inner, at| {
        inner.projects[at]
            .record
            .add_pulls(session, &opened, true)
            .map_err(|error| error.agent_text())?;
        Ok(inner.touch(at, true).0)
    })?;
    pulls::follow_later(server, &id, &opened);
    engine::save_later(server, &id);
    Ok(json!({}))
}

/// A project tool: `{text}`, what the agent reads of its result.
fn tool(server: &Arc<Server>, session: &str, args: &Value) -> Result<Value, String> {
    let name = args["tool"].as_str().unwrap_or_default();
    let input = &args["input"];
    let is_orchestrator = with(server, session, |inner, at| {
        Ok(role(&inner.projects[at], session) == Role::Orchestrator)
    })?;
    if !is_orchestrator && ORCHESTRATORS_ONLY.contains(&name) {
        return Err(thread_refusal(name));
    }
    let text = match name {
        "project_start_thread" => start_thread(server, session, input)?,
        "project_message_thread" => message_thread(server, session, input)?,
        "project_stop_thread" => stop_thread(server, session, input)?,
        "project_update_thread" => update_thread(server, session, input)?,
        "project_threads" => threads(server, session, input)?,
        "project_note" => record(server, session, |inner, at| note(inner, at, session, input))?,
        "project_add_files" => record(server, session, |inner, at| {
            add_files(inner, at, session, input)
        })?,
        "project_show_artifact" => {
            let thing = string(input, "artifact")?;
            // Checked where the file is: here, or by the thread's machine,
            // which says so in `checked` (set there, never by the agent).
            let there = remote::machine_of(server, session).is_some();
            let version = if there {
                input["checked"]["version"]
                    .as_str()
                    .map(str::to_string)
                    .ok_or("projects: that artifact could not be checked on its machine")?
            } else {
                engine::check_artifact(&thing)?
            };
            record(server, session, |inner, at| {
                let machine = inner.projects[at]
                    .member(session)
                    .map_or(MACHINE.to_string(), |member| member.machine.clone());
                let file = ProjectFile {
                    machine,
                    path: thing.clone(),
                };
                let project = &mut inner.projects[at];
                project
                    .record
                    .add_files(std::slice::from_ref(&file), Some(session))
                    .map_err(|error| error.agent_text())?;
                project.added.insert(
                    file_key(&file),
                    Added {
                        at: now(),
                        version: there.then_some(version),
                    },
                );
                let artifact = ViewArtifact {
                    thing: thing.clone(),
                    name: file_name(&thing).chars().take(NAME_MAX).collect(),
                };
                project
                    .record
                    .show_artifact(artifact, &engine::view_id())
                    .map_err(|error| error.agent_text())
            })?
        }
        "project_remember" => record(server, session, |inner, at| {
            let line = string(input, "line")?;
            inner.projects[at]
                .record
                .remember(&line)
                .map_err(|error| error.agent_text())
        })?,
        "project_edit_memory" => record(server, session, |inner, at| {
            let (old, new) = (string(input, "old")?, string(input, "new")?);
            inner.projects[at]
                .record
                .edit_memory(&old, &new)
                .map_err(|error| error.agent_text())
        })?,
        "project_ask" => super::questions::ask(server, session, input)?,
        "project_make_worktree" | "project_remove_worktree"
            if remote::machine_of(server, session).is_some() =>
        {
            return Err("projects: a worktree is made on the machine the thread runs on".into());
        }
        "project_make_worktree" => {
            let made = worktrees::make(server, session, input)?;
            made.to_string()
        }
        "project_remove_worktree" => {
            worktrees::remove(server, session, input)?;
            "{}".into()
        }
        other => return Err(format!("projects: there is no tool {other:?}")),
    };
    Ok(json!({"text": text}))
}

/// `input[field]` as text, or the refusal an agent reads.
fn string(input: &Value, field: &str) -> Result<String, String> {
    input[field]
        .as_str()
        .map(str::to_string)
        .ok_or_else(|| format!("projects: `{field}` must be text"))
}

/// A change of the record by `change`: `{}`, as the original answers.
fn record(
    server: &Arc<Server>,
    session: &str,
    change: impl FnOnce(&mut Inner, usize) -> Result<(), String>,
) -> Result<String, String> {
    let id = with(server, session, |inner, at| {
        change(inner, at)?;
        Ok(inner.touch(at, true).0)
    })?;
    server.projects.persist(&id);
    engine::changed(server, &id);
    Ok("{}".into())
}

/// `project_note` (the original's `noteTool`).
fn note(inner: &mut Inner, at: usize, session: &str, input: &Value) -> Result<(), String> {
    let line = input["line"].as_str();
    let status = match input["status"].as_str() {
        None => None,
        Some("ready") => Some(ThreadStatus::Ready),
        Some("waiting") => Some(ThreadStatus::Waiting),
        Some(_) => return Err("projects: `status` is `ready` or `waiting`".into()),
    };
    if status.is_some() && line.is_none() {
        return Err("projects: give the `line` that goes with the status".into());
    }
    let pull = input["pull_request"].as_str();
    if pull.is_some_and(|url| pull_address(url).is_none()) {
        return Err("projects: that is no pull request's address".into());
    }
    let steps: Option<Vec<String>> = match &input["steps"] {
        Value::Null => None,
        Value::Array(steps) => Some(
            steps
                .iter()
                .map(|step| step.as_str().map(str::to_string))
                .collect::<Option<_>>()
                .ok_or("projects: `steps` are texts")?,
        ),
        _ => return Err("projects: `steps` are texts".into()),
    };
    let done = input["done"].as_u64().map(|done| done as usize);
    let record = &mut inner.projects[at].record;
    if steps.is_some() || done.is_some() {
        record
            .set_plan(session, steps, done)
            .map_err(|error| error.agent_text())?;
    }
    if let Some(line) = line {
        record
            .set_note(session, line, status, now())
            .map_err(|error| error.agent_text())?;
    }
    if let Some(url) = pull {
        record
            .add_pulls(session, &[url.to_string()], false)
            .map_err(|error| error.agent_text())?;
    }
    Ok(())
}

/// `project_add_files` (the original's `addFilesTool`).
fn add_files(inner: &mut Inner, at: usize, session: &str, input: &Value) -> Result<(), String> {
    let paths = input["paths"]
        .as_array()
        .ok_or("projects: `paths` is a list of full paths")?;
    let machine = inner.projects[at]
        .member(session)
        .map_or(MACHINE.to_string(), |member| member.machine.clone());
    let mut files = Vec::new();
    for path in paths {
        let path = path.as_str().unwrap_or_default();
        if !Path::new(path).is_absolute() {
            return Err(format!("projects: \"{path}\" is not a full path"));
        }
        files.push(ProjectFile {
            machine: machine.clone(),
            path: path.into(),
        });
    }
    let project = &mut inner.projects[at];
    project
        .record
        .add_files(&files, Some(session))
        .map_err(|error| error.agent_text())?;
    let now = now();
    for file in &files {
        project.added.insert(
            file_key(file),
            Added {
                at: now,
                version: None,
            },
        );
    }
    Ok(())
}

/// Refused as the original refuses a wait.
fn refuse_wait(input: &Value) -> Result<(), String> {
    if input["wait"] == true || input["once"] == true {
        return Err(NO_WAITING.into());
    }
    Ok(())
}

/// A folder on this machine, as a tool names it.
fn folder_of(folder: &str) -> Result<String, String> {
    let path = Path::new(folder);
    if !path.is_absolute() || !path.is_dir() {
        return Err(format!(
            "projects: \"{folder}\" is not a folder on this machine"
        ));
    }
    Ok(folder.to_string())
}

/// A folder on another machine, as a tool names it: checked there.
fn folder_there(folder: &str) -> Result<String, String> {
    if folder.trim().is_empty() || folder.len() > 4096 || folder.contains('\0') {
        return Err(format!(
            "projects: \"{folder}\" is not a folder on that machine"
        ));
    }
    Ok(folder.to_string())
}

/// `folder` as a tool names it, on `machine`.
fn folder_on(machine: &str, folder: &str) -> Result<String, String> {
    if machine == MACHINE {
        folder_of(folder)
    } else {
        folder_there(folder)
    }
}

/// Where a thread on `machine` of project `at` starts when no folder is
/// given: the place's folder there; on this machine, the project's own.
fn start_folder(inner: &Inner, at: usize, machine: &str) -> String {
    let project = &inner.projects[at];
    let place = project
        .record
        .places
        .iter()
        .find(|place| place.machine == machine)
        .map(|place| place.folder.clone());
    if machine == project.orchestrator.machine {
        return project.orchestrator.folder.clone();
    }
    place.unwrap_or_default()
}

/// `project_start_thread`: a new thread, a session of its own here or on a
/// ticked machine, with its task saved before it is sent.
fn start_thread(server: &Arc<Server>, session: &str, input: &Value) -> Result<String, String> {
    refuse_wait(input)?;
    let name = one_line(&string(input, "name")?);
    let task = string(input, "task")?;
    if name.is_empty() || name.chars().count() > 120 {
        return Err("projects: `name` holds 1 to 120 characters".into());
    }
    if task.trim().is_empty() {
        return Err("projects: `task` can't be empty".into());
    }
    let model = input["model"].as_str().map(str::to_string);
    if model.as_deref().is_some_and(|model| !model.contains('/')) {
        return Err("projects: `model` is `provider/id`".into());
    }
    let asked = input["machine"].as_str();
    let (machine, main_file) = with(server, session, |inner, at| {
        if let Some(why) = why_not(server, inner, at, asked) {
            return Err(why);
        }
        let main_file = inner.projects[at].orchestrator.file.clone();
        Ok((machine_meant(server, inner, at, asked), main_file))
    })?;
    // What it isn't given it takes from its orchestrator as it is now, as the
    // original copies it: read once, and not while the project is locked.
    let (main_model, effort) = remote::model_and_effort_in(main_file.as_deref());
    // Another machine's server must be there, and able to run it.
    if machine != MACHINE {
        remote::ready(server, &machine)?;
    }
    let folder = input["folder"]
        .as_str()
        .map(|folder| folder_on(&machine, folder))
        .transpose()?;
    let thread = crate::saved::new_id();
    let id = with(server, session, |inner, at| {
        let project = &inner.projects[at];
        if project
            .threads
            .iter()
            .any(|one| !one.archived && one.name == name)
        {
            return Err(format!(
                "projects: there is an open thread called {} already: write to it with project_message_thread",
                quote(&name, QUOTE_MAX)
            ));
        }
        let folder = folder.unwrap_or_else(|| start_folder(inner, at, &machine));
        let mut member = Member::new(&thread, &folder, &machine, &name, now());
        member.model = model.or(main_model);
        member.effort = effort;
        member.model_due = true;
        // It knows the project as it stands now, when it is started, however
        // long its agent takes to ask: what changes later reaches it as news,
        // as with the original, whose threads begin at once.
        let (section, told) = Told::written(
            Role::Thread,
            &tool_names(),
            &context(&inner.projects[at], &member, &server.projects.machine),
            &mark(),
        );
        member.section = Some(section);
        member.told = Some(told);
        member.inputs.push(Input::Words {
            from: From::Main,
            words: task.clone(),
        });
        inner.projects[at].threads.push(member);
        inner
            .live
            .entry(thread.clone())
            .or_default()
            .section_at_start = true;
        queue(inner, at, &thread, "main", runs::task(task.clone()));
        Ok(inner.touch(at, true).0)
    })?;
    // Saved before it is sent, and before its agent starts.
    server.projects.persist(&id);
    engine::changed(server, &id);
    if let Err(why) = remote::start(server, &thread) {
        eprintln!("project thread {thread}: could not start: {why}");
        runs::failed_start(server, &thread, &why);
    }
    Ok(format!(
        "Started thread {}. Its report reaches you as a message when its run ends.",
        quote(&name, QUOTE_MAX)
    ))
}

/// `project_message_thread`: the orchestrator to a thread, by name, or a
/// thread to `main`.
fn message_thread(server: &Arc<Server>, session: &str, input: &Value) -> Result<String, String> {
    refuse_wait(input)?;
    let to = string(input, "to")?;
    let message = string(input, "message")?;
    if message.trim().is_empty() {
        return Err("projects: `message` can't be empty".into());
    }
    let (id, target, local) = with(server, session, |inner, at| {
        let project = &inner.projects[at];
        let main = project.orchestrator.session.clone();
        if session != main {
            if to != "main" {
                return Err("projects: a thread writes only to `main`, the orchestrator".into());
            }
            let name = project.member(session).expect("a member").name.clone();
            let text = format!(
                "Thread {} wrote to you: {}",
                quote(&name, QUOTE_MAX),
                quote(&message, PERSON_MAX)
            );
            let told = (Kind::Heard, text, None, true);
            runs::queue_from(inner, at, &main, &name, Some(session.to_string()), told);
            return Ok((inner.touch(at, true).0, main, false));
        }
        let thread = named(&project.threads, Some(&to)).ok_or_else(|| {
            format!(
                "projects: there is no thread called {}",
                quote(&to, QUOTE_MAX)
            )
        })?;
        let target = thread.session.clone();
        let local = !thread.is_remote();
        let member = inner.projects[at].member_mut(&target).expect("a member");
        member.archived = false;
        member.came_in(Input::Words {
            from: From::Main,
            words: message.clone(),
        });
        queue(inner, at, &target, "main", runs::task(message.clone()));
        Ok((inner.touch(at, true).0, target, local))
    })?;
    server.projects.persist(&id);
    engine::changed(server, &id);
    // A thread whose session is gone starts again on its conversation; one
    // on another machine is found there, or started again, by its link.
    if local
        && server.project_session(&target).is_none()
        && let Err(why) = remote::start(server, &target)
    {
        runs::failed_start(server, &target, &why);
    }
    runs::send(server, &target, false);
    Ok(if to == "main" {
        "Sent to the orchestrator.".into()
    } else {
        format!(
            "Sent to thread {}. Its answer reaches you as its next report.",
            quote(&to, QUOTE_MAX)
        )
    })
}

/// `project_stop_thread`: the orchestrator's stop, which nobody is told of.
fn stop_thread(server: &Arc<Server>, session: &str, input: &Value) -> Result<String, String> {
    let name = string(input, "name")?;
    let archive = input["archive"] == true;
    let (id, target, running) = with(server, session, |inner, at| {
        let thread = named(&inner.projects[at].threads, Some(&name)).ok_or_else(|| {
            format!(
                "projects: there is no thread called {}",
                quote(&name, QUOTE_MAX)
            )
        })?;
        let target = thread.session.clone();
        let member = inner.projects[at].member_mut(&target).expect("a member");
        let busy = member.run == Run::Busy;
        // Given work it hasn't begun: stopped as that run begins.
        let running = busy || !member.inputs.is_empty();
        if running {
            member.stop = Some(Stopper::Orchestrator);
        }
        if archive {
            member.archived = true;
        }
        Ok((inner.touch(at, true).0, target, (running, busy)))
    })?;
    let (running, busy) = running;
    server.projects.persist(&id);
    if busy {
        remote::abort(server, &target);
    }
    engine::changed(server, &id);
    let name = quote(&name, QUOTE_MAX);
    Ok(match (running, archive) {
        (true, true) => format!("Stopped and resolved thread {name}."),
        (true, false) => format!("Stopped thread {name}."),
        (false, true) => format!("Resolved thread {name}."),
        (false, false) => format!("Thread {name} was not running."),
    })
}

/// A thread moving to another machine: where it ran, and where it goes.
struct Moving {
    from: String,
    to: String,
}

/// `project_update_thread`: rename, or another model, folder or machine from
/// its next run on. Moved to another machine, it starts there on a
/// conversation of its own: the one it had stays where it was.
fn update_thread(server: &Arc<Server>, session: &str, input: &Value) -> Result<String, String> {
    let name = string(input, "name")?;
    let new_name = input["new_name"].as_str().map(one_line);
    let model = input["model"].as_str().map(str::to_string);
    // As `project_start_thread` takes them.
    if new_name
        .as_ref()
        .is_some_and(|name| name.is_empty() || name.chars().count() > 120)
    {
        return Err("projects: `name` holds 1 to 120 characters".into());
    }
    if model.as_deref().is_some_and(|model| !model.contains('/')) {
        return Err("projects: `model` is `provider/id`".into());
    }
    let asked_folder = input["folder"].as_str();
    let (id, target, moved, moving) = with(server, session, |inner, at| {
        let asked = input["machine"].as_str();
        let thread = named(&inner.projects[at].threads, Some(&name)).ok_or_else(|| {
            format!(
                "projects: there is no thread called {}",
                quote(&name, QUOTE_MAX)
            )
        })?;
        if let Some(new_name) = &new_name
            && inner.projects[at]
                .threads
                .iter()
                .any(|one| !one.archived && one.name == *new_name && one.session != thread.session)
        {
            return Err(format!(
                "projects: there is an open thread called {} already",
                quote(new_name, QUOTE_MAX)
            ));
        }
        let from = thread.machine.clone();
        let to = asked.map(|asked| machine_named(asked, &machines(server, inner, at)));
        let goes = match &to {
            Some(Some(to)) if *to == from => None,
            Some(_) => {
                if let Some(why) = why_not(server, inner, at, asked) {
                    return Err(why);
                }
                Some(machine_meant(server, inner, at, asked))
            }
            None => None,
        };
        let goes = goes.filter(|to| *to != from);
        if goes.is_some() && thread.run == Run::Busy {
            return Err(format!(
                "projects: thread {} is at work: move it once its run ended",
                quote(&name, QUOTE_MAX)
            ));
        }
        let machine = goes.clone().unwrap_or(from.clone());
        let folder = asked_folder
            .map(|folder| folder_on(&machine, folder))
            .transpose()?;
        let target = thread.session.clone();
        let start = goes.as_ref().map(|to| start_folder(inner, at, to));
        let member = inner.projects[at].member_mut(&target).expect("a member");
        if let Some(new_name) = &new_name {
            member.name = new_name.clone();
        }
        if model.is_some() {
            member.model = model.clone();
            member.model_due = true;
        }
        let mut moved = None;
        let moving = match goes {
            Some(to) => {
                // A new conversation there.
                member.model_due = true;
                member.machine = to.clone();
                member.folder = folder.or(start).unwrap_or_default();
                member.worktree = None;
                member.file = None;
                member.told = None;
                member.section = None;
                member.guest_entry = 0;
                Some(Moving { from, to })
            }
            None => {
                moved = folder.filter(|folder| *folder != member.folder);
                if let Some(folder) = &moved {
                    member.folder = folder.clone();
                }
                None
            }
        };
        Ok((inner.touch(at, true).0, target, moved, moving))
    })?;
    server.projects.persist(&id);
    if let Some(Moving { from, to }) = &moving {
        // It ends where it ran, and starts where it goes.
        if from == MACHINE {
            server.close_project_session(&target);
        } else {
            remote::close_on(server, from, &target);
        }
        eprintln!("project thread {target}: moves to {to}");
        if let Err(why) = remote::start(server, &target) {
            runs::failed_start(server, &target, &why);
        }
    } else {
        if let Some(new_name) = &new_name {
            remote::rename(server, &target, new_name);
        }
        if let Some(model) = model.as_deref() {
            remote::set_model(server, &target, model);
        }
        if let Some(folder) = moved
            && let Err(why) = remote::move_folder(server, &target, &folder)
        {
            eprintln!("project thread {target}: moves to {folder} at its next start: {why}");
        }
    }
    engine::changed(server, &id);
    Ok(format!("Updated thread {}.", quote(&name, QUOTE_MAX)))
}

/// A group as the orchestrator reads it.
fn group_words(group: Group) -> &'static str {
    match group {
        Group::Needs => "needs you",
        Group::Ready => "ready for review",
        Group::Failed => "failed",
        Group::Working => "working",
        Group::Waiting => "on hold",
        Group::Idle => "idle",
        Group::Resolved => "resolved",
    }
}

/// `project_threads`: each thread's group, line and last answer.
fn threads(server: &Arc<Server>, session: &str, input: &Value) -> Result<String, String> {
    let archived = input["archived"] == true;
    with(server, session, |inner, at| {
        let project = &inner.projects[at];
        let groups = thread_groups(&engine::source(inner, project, archived), "");
        let mut lines = Vec::new();
        for (group, threads) in groups.iter() {
            for thread in threads {
                let mut line = format!(
                    "- {} ({})",
                    quote(&thread.name, QUOTE_MAX),
                    group_words(*group)
                );
                if let Some(said) = &thread.line {
                    line.push_str(&format!(": {said}"));
                }
                let answer = project
                    .member(&thread.conversation)
                    .and_then(|member| member.answer.as_deref());
                if let Some(answer) = answer {
                    line.push_str(&format!(" Last answer: {}", quote(answer, QUOTE_MAX)));
                }
                lines.push(line);
            }
        }
        Ok(if lines.is_empty() {
            "The project has no threads yet.".into()
        } else {
            lines.join("\n")
        })
    })
}
