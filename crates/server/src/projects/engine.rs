//! Projects made, adopted, changed and removed; how a project stands for
//! its agents ([`context`]) and the view the app draws ([`view`]).

use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;

use gentle_core::projects::model::{Pin, ProjectFile};
use gentle_core::projects::prompt::{
    ContextItem, PlaceNow, ProjectContext, Role, ToolNames, file_words, location_words,
};
use gentle_core::projects::steps::{file_key, pin_key, quoted, same_pin};
use gentle_core::projects::threads::{Clock, Run as RowRun, ThreadRow, ThreadSource, is_working};
use pi_rpc::remote::relay::Launch;
use pi_rpc::remote::relay::projects::{
    ProjectEdit, ProjectSettings, ProjectSummary, ProjectView, PullView, QuestionView, RunView,
    ThreadAct, ThreadView,
};

use super::store::{Member, Run, Saved, Stopper};
use super::{Inner, MACHINE, apart, now};
use crate::host::Server;

/// The installed names of the tools the agents' texts name.
pub fn tool_names() -> ToolNames {
    ToolNames {
        spawn: "project_start_thread".into(),
        send: "project_message_thread".into(),
        stop: "project_stop_thread".into(),
        ask: "ask_user_question".into(),
        note: "project_note".into(),
        add_files: "project_add_files".into(),
        show_artifact: "project_show_artifact".into(),
        remember: "project_remember".into(),
        edit_memory: "project_edit_memory".into(),
        make_worktree: "project_make_worktree".into(),
        remove_worktree: "project_remove_worktree".into(),
    }
}

/// The machines' names by id, as agents are told of files.
pub fn names(machine: &str) -> HashMap<String, String> {
    HashMap::from([(MACHINE.to_string(), machine.to_string())])
}

/// Whom session `session` of `project` is: its orchestrator, or a thread.
pub fn role(project: &Saved, session: &str) -> Role {
    if project.orchestrator.session == session {
        Role::Orchestrator
    } else {
        Role::Thread
    }
}

/// How `project` stands for its member `member`, as agents are told it
/// (the original's `worker.ts` render).
pub fn context(project: &Saved, member: &Member, machine: &str) -> ProjectContext {
    let names = names(machine);
    let record = &project.record;
    let open_on = |on: &str| {
        project
            .threads
            .iter()
            .filter(|thread| !thread.archived && thread.machine == on)
            .count()
    };
    let pin_item = |pin: &Pin| match pin {
        Pin::File { file } => ContextItem {
            id: pin_key(pin),
            words: file_words(file, &names),
        },
        Pin::Thing { name, .. } if name.is_empty() => ContextItem {
            id: format!("{}:hidden", pin_key(pin)),
            words: String::new(),
        },
        Pin::Thing { thing, name } => ContextItem {
            id: pin_key(pin),
            words: format!("{} (thing {thing} in this session)", quoted(name)),
        },
    };
    let unpinned = record.files.iter().filter(|file| {
        let pin = Pin::File {
            file: (*file).clone(),
        };
        !record.pins.iter().any(|one| same_pin(one, &pin))
    });
    ProjectContext {
        instructions: record.instructions.clone(),
        memory: record.memory.clone(),
        places: record
            .places
            .iter()
            .map(|place| PlaceNow {
                name: place.name.clone(),
                at: location_words(&place.machine, &place.folder),
                threads: open_on(&place.machine),
            })
            .collect(),
        own: Some(location_words(&member.machine, &member.folder)),
        vm: record
            .places
            .iter()
            .any(|place| place.vms && place.machine == member.machine),
        pins: record.pins.iter().map(pin_item).collect(),
        files: unpinned
            .map(|file: &ProjectFile| ContextItem {
                id: file_key(file),
                words: file_words(file, &names),
            })
            .collect(),
    }
}

/// A thread as the rules list it.
pub fn row(thread: &Member) -> ThreadRow {
    ThreadRow {
        conversation: thread.session.clone(),
        name: thread.name.clone(),
        run: match &thread.run {
            Run::Idle => RowRun::Idle,
            Run::Busy => RowRun::Busy,
            Run::Failed(reason) => RowRun::Failed {
                reason: reason.clone(),
            },
        },
        last_activity_at: thread.last_activity,
        machine: Some(thread.machine.clone()),
    }
}

/// What the rules' thread list is made of, for `project`.
pub fn source(inner: &Inner, project: &Saved, archived: bool) -> ThreadSource {
    let now = now();
    let (open, resolved): (Vec<&Member>, Vec<&Member>) =
        project.threads.iter().partition(|thread| !thread.archived);
    ThreadSource {
        open: open.into_iter().map(row).collect(),
        archived: if archived {
            resolved.into_iter().map(row).collect()
        } else {
            Vec::new()
        },
        notes: project.record.notes.clone(),
        plans: project.record.plans.clone(),
        outputs: project.record.outputs.clone(),
        pulls: project.record.pulls.clone(),
        questions: project
            .threads
            .iter()
            .filter_map(|thread| {
                let (_, text) = inner.live.get(&thread.session)?.question.as_ref()?;
                Some((thread.session.clone(), text.clone()))
            })
            .collect(),
        clock: Clock {
            now,
            seen: project
                .threads
                .iter()
                .map(|thread| (thread.session.clone(), thread.started))
                .collect(),
        },
    }
}

/// Project `project` in the list.
pub fn summary(inner: &Inner, project: &Saved) -> ProjectSummary {
    let source = source(inner, project, false);
    let open = project.threads.iter().filter(|thread| !thread.archived);
    ProjectSummary {
        id: project.id.clone(),
        name: project.name.clone(),
        session: project.orchestrator.session.clone(),
        revision: project.revision,
        threads: open.clone().count(),
        needs: source.questions.len(),
        working: source
            .open
            .iter()
            .filter(|row| is_working(row, &source.clock))
            .count(),
        last_activity: std::iter::once(&project.orchestrator)
            .chain(&project.threads)
            .map(|member| member.last_activity)
            .max()
            .unwrap_or(0)
            .max(project.created),
    }
}

/// Project `project` as the panel draws it.
pub fn view(inner: &Inner, project: &Saved, machine: &str) -> ProjectView {
    let record = &project.record;
    let outputs = record.outputs_shown();
    let threads = project
        .threads
        .iter()
        .map(|thread| {
            let output = outputs.get(&thread.session);
            ThreadView {
                session: thread.session.clone(),
                name: thread.name.clone(),
                archived: thread.archived,
                run: match &thread.run {
                    Run::Idle => RunView::Idle,
                    Run::Busy => RunView::Busy,
                    Run::Failed(reason) => RunView::Failed {
                        reason: reason.clone(),
                    },
                },
                last_activity: thread.last_activity,
                started: thread.started,
                machine: thread.machine.clone(),
                folder: thread
                    .worktree
                    .clone()
                    .unwrap_or_else(|| thread.folder.clone()),
                line: record
                    .notes
                    .get(&thread.session)
                    .map(|note| note.line.clone()),
                steps: record.plans.get(&thread.session).cloned(),
                question: inner
                    .live
                    .get(&thread.session)
                    .and_then(|live| live.question.as_ref())
                    .map(|(dialog, text)| QuestionView {
                        dialog: dialog.clone(),
                        text: text.clone(),
                    }),
                pulls: output
                    .map(|output| {
                        output
                            .pulls
                            .iter()
                            .map(|url| PullView {
                                url: url.clone(),
                                is: record.pulls.get(url).map(|seen| seen.is.clone()),
                            })
                            .collect()
                    })
                    .unwrap_or_default(),
                files: output
                    .map(|output| output.files.clone())
                    .unwrap_or_default(),
                answer: thread.answer.clone(),
            }
        })
        .collect();
    ProjectView {
        id: project.id.clone(),
        name: project.name.clone(),
        revision: project.revision,
        session: project.orchestrator.session.clone(),
        folder: project.orchestrator.folder.clone(),
        machine: project.orchestrator.machine.clone(),
        threads,
        record: record.clone(),
        context: context(project, &project.orchestrator, machine),
        places: record.places.clone(),
        views: record.views.clone(),
        settings: ProjectSettings {
            reacts: record.reacts,
        },
    }
}

/// Tell the clients that asked for the list that project `id` changed.
pub fn changed(server: &Arc<Server>, id: &str) {
    let (listeners, revision) = {
        let inner = server.projects.inner.lock().unwrap();
        let revision = inner
            .project(id)
            .map_or(0, |at| inner.projects[at].revision);
        (inner.listeners.clone(), revision)
    };
    let message = pi_rpc::remote::relay::projects::projects_changed(id, revision);
    for number in listeners {
        if !server.send_to_client(number, &message) {
            server.projects.client_left(number);
        }
    }
}

/// Save project `id` and tell who follows it, on a thread of its own.
pub fn save_later(server: &Arc<Server>, id: &str) {
    let (server, id) = (server.clone(), id.to_string());
    apart("project-save", move || {
        server.projects.persist(&id);
        changed(&server, &id);
    });
}

/// A new project `name` whose orchestrator is a new session in `folder`,
/// started as `launch` says: its id and the session's.
pub fn create(
    server: &Arc<Server>,
    name: &str,
    folder: &Path,
    launch: Option<Launch>,
) -> Result<(String, String), String> {
    let id = crate::saved::new_id();
    let session = crate::saved::new_id();
    let at = now();
    let saved = Saved {
        id: id.clone(),
        name: name.into(),
        created: at,
        revision: 1,
        record: Default::default(),
        orchestrator: Member::new(&session, &folder.display().to_string(), MACHINE, name, at),
        threads: Vec::new(),
        deliveries: Vec::new(),
    };
    add(server, saved);
    if let Err(why) = server.start_project_session(&session, name, folder, launch) {
        remove_record(server, &id);
        return Err(why);
    }
    changed(server, &id);
    Ok((id, session))
}

/// Keeps project `saved`, and saves it.
fn add(server: &Arc<Server>, saved: Saved) {
    let id = saved.id.clone();
    {
        let mut inner = server.projects.inner.lock().unwrap();
        inner.projects.push(saved);
        let at = inner.projects.len() - 1;
        inner.touch(at, false);
    }
    server.projects.persist(&id);
}

/// Forgets project `id` and its file.
fn remove_record(server: &Arc<Server>, id: &str) -> Vec<String> {
    let sessions = {
        let mut inner = server.projects.inner.lock().unwrap();
        let Some(at) = inner.project(id) else {
            return Vec::new();
        };
        let project = inner.projects.remove(at);
        let sessions: Vec<String> = std::iter::once(&project.orchestrator)
            .chain(&project.threads)
            .map(|member| member.session.clone())
            .collect();
        for session in &sessions {
            inner.live.remove(session);
        }
        sessions
    };
    server.projects.forget(id);
    sessions
}

/// Session `session`, which belongs to no project, becomes the orchestrator
/// of a new one, `name` or its title; its agent starts again with the
/// extension, as `launch` says, when it runs.
pub fn adopt(
    server: &Arc<Server>,
    session: &str,
    name: Option<String>,
    launch: Option<Launch>,
) -> Result<String, String> {
    {
        let inner = server.projects.inner.lock().unwrap();
        if let Some(at) = inner.of(session) {
            return Err(if inner.projects[at].orchestrator.session == session {
                gentle_core::projects::model::EditError::AlreadyProject.agent_text()
            } else {
                "projects: that session is a thread of a project".into()
            });
        }
    }
    let look = server
        .project_session(session)
        .ok_or("there is no such session")?;
    let name = name.unwrap_or(look.title.clone());
    let id = crate::saved::new_id();
    let at = now();
    let mut orchestrator = Member::new(session, &look.cwd, MACHINE, &name, at);
    orchestrator.file = look.file.clone();
    add(
        server,
        Saved {
            id: id.clone(),
            name,
            created: at,
            revision: 1,
            record: Default::default(),
            orchestrator,
            threads: Vec::new(),
            deliveries: Vec::new(),
        },
    );
    if look.process.is_some()
        && let Err(why) = server.restart_project_session(session, None, launch)
    {
        remove_record(server, &id);
        return Err(why);
    }
    changed(server, &id);
    Ok(id)
}

/// Removes project `id`: its sessions end, their conversations stay.
pub fn remove(server: &Arc<Server>, id: &str) -> Result<(), String> {
    let sessions = remove_record(server, id);
    if sessions.is_empty() {
        return Err(NO_PROJECT.into());
    }
    for session in sessions {
        server.close_project_session(&session);
    }
    changed(server, id);
    Ok(())
}

pub const NO_PROJECT: &str = "there is no such project";
const NO_THREAD: &str = "that project has no such thread";

/// A person's change of project `id`: its new revision.
pub fn edit(server: &Arc<Server>, id: &str, edit: ProjectEdit) -> Result<u64, String> {
    let revision = {
        let mut inner = server.projects.inner.lock().unwrap();
        let at = inner.project(id).ok_or(NO_PROJECT)?;
        let project = &mut inner.projects[at];
        let record = &mut project.record;
        let done = match edit {
            ProjectEdit::Name { name } => {
                project.name = name.clone();
                project.orchestrator.name = name;
                Ok(())
            }
            ProjectEdit::Instructions { text } => record.set_instructions(&text),
            ProjectEdit::Memory { memory, was } => record.set_memory(&memory, &was),
            ProjectEdit::Place { machine, place } => record.set_place(&machine, place),
            ProjectEdit::Reacts { on } => {
                record.set_reacts(on);
                Ok(())
            }
            ProjectEdit::RemoveFile { file } => {
                record.remove_file(&file);
                Ok(())
            }
            ProjectEdit::Pin { pin, pinned } => {
                record.set_pin(pin, pinned);
                Ok(())
            }
            ProjectEdit::AddView => record.add_view(&view_id()).map(drop),
            ProjectEdit::View { view, name } => record.set_view(&view, name.as_deref(), None),
            ProjectEdit::RemoveView { view } => {
                record.remove_view(&view);
                Ok(())
            }
        };
        done.map_err(|error| error.agent_text())?;
        inner.touch(at, true);
        inner.projects[at].revision
    };
    server.projects.persist(id);
    changed(server, id);
    Ok(revision)
}

/// A new custom view's id: 8 hex digits.
pub fn view_id() -> String {
    crate::saved::new_id()[..8].to_string()
}

/// What a person does to thread `thread` of project `id`: its new revision.
pub fn thread_act(
    server: &Arc<Server>,
    id: &str,
    thread: &str,
    act: ThreadAct,
) -> Result<u64, String> {
    let mut abort = false;
    let mut title = None;
    let revision = {
        let mut inner = server.projects.inner.lock().unwrap();
        let at = inner.project(id).ok_or(NO_PROJECT)?;
        let member = inner.projects[at]
            .threads
            .iter_mut()
            .find(|one| one.session == thread)
            .ok_or(NO_THREAD)?;
        match act {
            ThreadAct::Stop => {
                if member.run == Run::Busy {
                    member.stop.get_or_insert(Stopper::Person);
                    abort = true;
                }
            }
            ThreadAct::Resolve => member.archived = true,
            ThreadAct::Reopen => member.archived = false,
            ThreadAct::Rename { name } => {
                member.name = name.clone();
                title = Some(name);
            }
        }
        inner.touch(at, true);
        inner.projects[at].revision
    };
    server.projects.persist(id);
    if abort {
        server.abort_project_session(thread);
    }
    if let Some(title) = title {
        server.rename_project_session(thread, &title);
    }
    changed(server, id);
    Ok(revision)
}
