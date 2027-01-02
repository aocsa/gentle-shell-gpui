//! Projects made, adopted, changed and removed; how a project stands for
//! its agents ([`context`]) and the view the app draws ([`view`]).

use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;

use gentle_core::projects::model::{EditError, NAME_MAX, Pin, Place, ProjectFile};
use gentle_core::projects::prompt::{
    ContextItem, PlaceNow, ProjectContext, Role, ToolNames, file_words, location_words,
};
use gentle_core::projects::reviews::Reviews;
use gentle_core::projects::steps::{file_key, file_name, pin_key, quoted, same_file, same_pin};
use gentle_core::projects::threads::{Clock, Run as RowRun, ThreadRow, ThreadSource, is_working};
use pi_rpc::remote::relay::Launch;
use pi_rpc::remote::relay::projects::{
    ArtifactView, ProjectEdit, ProjectSettings, ProjectSummary, ProjectView, PullView,
    QuestionView, RunView, ThreadAct, ThreadView, artifact_kind,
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
        ask: "project_ask".into(),
        note: "project_note".into(),
        add_files: "project_add_files".into(),
        show_artifact: "project_show_artifact".into(),
        remember: "project_remember".into(),
        edit_memory: "project_edit_memory".into(),
        make_worktree: "project_make_worktree".into(),
        remove_worktree: "project_remove_worktree".into(),
    }
}

/// The machines' names by id, as agents are told of files: this one's, and
/// those the person ticked in `project`.
pub fn names(machine: &str, project: &Saved) -> HashMap<String, String> {
    let mut names = HashMap::from([(MACHINE.to_string(), machine.to_string())]);
    for place in &project.record.places {
        names
            .entry(place.machine.clone())
            .or_insert_with(|| place.name.clone());
    }
    names
}

/// Whom session `session` of `project` is: its orchestrator, or a thread.
pub fn role(project: &Saved, session: &str) -> Role {
    if project.orchestrator.session == session {
        Role::Orchestrator
    } else {
        Role::Thread
    }
}

/// Whether `project` uses no machine but its own: no place and no thread on
/// another one. Its agents then hear nothing of other machines.
pub fn alone(project: &Saved) -> bool {
    let own = &project.orchestrator.machine;
    project
        .record
        .places
        .iter()
        .all(|place| place.machine == *own)
        && project.threads.iter().all(|thread| thread.machine == *own)
}

/// How `project` stands for its member `member`, as agents are told it
/// (the original's `worker.ts` render).
pub fn context(project: &Saved, member: &Member, machine: &str) -> ProjectContext {
    let names = names(machine, project);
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
        // A project on its own machine alone tells of no places.
        places: (record.places.iter())
            .filter(|_| !alone(project))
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
                let question = questions_of(inner, project, &thread.session)
                    .into_iter()
                    .next()?;
                Some((thread.session.clone(), question.text))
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

/// A thread's pull requests `urls` (in the order it added them) as the panel
/// lists them, as the original's does: by state, what is open first, each
/// state's the newest first (core's `pull_groups`).
pub fn pulls_shown(
    record: &gentle_core::projects::model::Project,
    urls: &[String],
) -> Vec<PullView> {
    use gentle_core::projects::threads::{ThreadPull, pull_groups};
    let own: Vec<ThreadPull> = urls
        .iter()
        .rev()
        .map(|url| ThreadPull {
            url: url.clone(),
            number: url.rsplit('/').next().unwrap_or_default().to_string(),
            is: record.pulls.get(url).map(|seen| seen.is.clone()),
        })
        .collect();
    pull_groups(&own)
        .into_iter()
        .flat_map(|group| group.pulls)
        .map(|pull| PullView {
            url: pull.url,
            is: pull.is,
        })
        .collect()
}

/// Every open question of member `session` of `project`, in order: those it
/// asked with `project_ask`, then the dialogs its agent waits on.
pub fn questions_of(inner: &Inner, project: &Saved, session: &str) -> Vec<QuestionView> {
    let mut all = super::questions::open_of(project, session);
    all.retain(|one| !inner.unsaved.contains(&one.dialog));
    if let Some(live) = inner.live.get(session) {
        all.extend(live.questions.iter().cloned());
    }
    all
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
        // Threads that wait on a person, and the orchestrator when it does.
        needs: source.questions.len()
            + usize::from(!questions_of(inner, project, &project.orchestrator.session).is_empty()),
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
        sessions: project
            .threads
            .iter()
            .map(|thread| thread.session.clone())
            .collect(),
    }
}

/// The files of `project` the app can show, newest last, as the record
/// knows them: their version and whether they are gone are read after, off
/// the engine's lock ([`stat_artifacts`]).
pub fn artifacts(project: &Saved) -> Vec<ArtifactView> {
    let record = &project.record;
    let outputs = record.outputs_shown();
    record
        .files
        .iter()
        .filter_map(|file| {
            let kind = artifact_kind(&file.path)?;
            let added = project.added.get(&file_key(file));
            let thread = outputs
                .iter()
                .filter(|(conversation, _)| *conversation != project.orchestrator.session)
                .find(|(_, output)| output.files.iter().any(|one| same_file(one, file)))
                .map(|(conversation, _)| conversation.to_string());
            Some(ArtifactView {
                id: file.path.clone(),
                machine: file.machine.clone(),
                name: file_name(&file.path),
                kind: kind.into(),
                thread,
                added: added.map_or(0, |added| added.at),
                version: added.and_then(|added| added.version.clone()),
                missing: false,
            })
        })
        .collect()
}

/// The version of the file at `path` here, from its time and size; none
/// when it isn't there.
pub fn file_version(path: &str) -> Option<String> {
    let meta = std::fs::metadata(path).ok().filter(|meta| meta.is_file())?;
    let at = meta
        .modified()
        .ok()
        .and_then(|time| time.duration_since(std::time::UNIX_EPOCH).ok())
        .map_or(0, |since| since.as_millis());
    Some(format!("{at}-{}", meta.len()))
}

/// The version of `thing`, a file an agent shows as an artifact on this
/// machine; refused when it isn't one the app shows, or isn't there.
pub fn check_artifact(thing: &str) -> Result<String, String> {
    if !Path::new(thing).is_absolute() {
        return Err(format!("projects: \"{thing}\" is not a full path"));
    }
    if artifact_kind(thing).is_none() {
        return Err(format!(
            "projects: \"{thing}\" is no document, widget or board: give a Markdown file, an HTML page or a canvas"
        ));
    }
    file_version(thing)
        .ok_or_else(|| format!("projects: there is no file \"{thing}\" on its machine"))
}

/// Reads the version of each artifact on this machine, and whether it went
/// away; one on another machine keeps the version it had when added. Call
/// it with no lock held: it reads the files.
pub fn stat_artifacts(artifacts: &mut [ArtifactView]) {
    for artifact in artifacts.iter_mut().filter(|one| one.machine == MACHINE) {
        artifact.version = file_version(&artifact.id);
        artifact.missing = artifact.version.is_none();
    }
}

/// Project `project` as the panel draws it; `links`: how the links to the
/// other machines stand.
pub fn view(
    inner: &Inner,
    project: &Saved,
    machine: &str,
    links: &super::remote::Statuses,
) -> ProjectView {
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
                ended: thread.ended,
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
                question: questions_of(inner, project, &thread.session)
                    .into_iter()
                    .next(),
                questions: questions_of(inner, project, &thread.session),
                pulls: output
                    .map(|output| pulls_shown(record, &output.pulls))
                    .unwrap_or_default(),
                files: output
                    .map(|output| output.files.clone())
                    .unwrap_or_default(),
                answer: thread.answer.clone(),
                offline: thread
                    .is_remote()
                    .then(|| super::remote::offline(links, &thread.machine))
                    .flatten(),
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
        machines: super::remote::machines_view(links, project),
        questions: questions_of(inner, project, &project.orchestrator.session),
        artifacts: artifacts(project),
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
        added: Default::default(),
        questions: Vec::new(),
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

/// Forgets project `id` and its file: its sessions, and their machines.
fn remove_record(server: &Arc<Server>, id: &str) -> Vec<(String, String)> {
    let sessions = {
        let mut inner = server.projects.inner.lock().unwrap();
        let Some(at) = inner.project(id) else {
            return Vec::new();
        };
        let project = inner.projects.remove(at);
        let sessions: Vec<(String, String)> = std::iter::once(&project.orchestrator)
            .chain(&project.threads)
            .map(|member| (member.session.clone(), member.machine.clone()))
            .collect();
        for (session, _) in &sessions {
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
            added: Default::default(),
            questions: Vec::new(),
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
    for (session, machine) in sessions {
        if machine == MACHINE {
            server.close_project_session(&session);
        } else {
            super::remote::close_on(server, &machine, &session);
        }
    }
    changed(server, id);
    Ok(())
}

pub const NO_PROJECT: &str = "there is no such project";
const NO_THREAD: &str = "that project has no such thread";

/// A person's change of project `id`: its new revision.
pub fn edit(server: &Arc<Server>, id: &str, edit: ProjectEdit) -> Result<u64, String> {
    let here = server.projects.machine.clone();
    let mut return_early: Result<(), String> = Ok(());
    // Skipping from now on: the review questions open already get theirs too.
    let skipping = matches!(edit, ProjectEdit::Reviews { skip: true });
    // An artifact a view is to show exists, and is of a kind the app shows:
    // read before the lock.
    if let ProjectEdit::View {
        artifact: Some(artifact),
        ..
    } = &edit
    {
        shown_exists(server, id, &artifact.thing)?;
    }
    let revision = {
        let mut inner = server.projects.inner.lock().unwrap();
        let at = inner.project(id).ok_or(NO_PROJECT)?;
        let project = &mut inner.projects[at];
        let own = Place {
            machine: project.orchestrator.machine.clone(),
            name: here.chars().take(NAME_MAX).collect(),
            folder: project.orchestrator.folder.clone(),
            vms: false,
        };
        let record = &mut project.record;
        let done = match edit {
            ProjectEdit::Name { name } => {
                project.name = name.clone();
                project.orchestrator.name = name;
                Ok(())
            }
            ProjectEdit::Instructions { text } => record.set_instructions(&text),
            ProjectEdit::Memory { memory, was } => record.set_memory(&memory, &was),
            ProjectEdit::Place { machine, place } => {
                return_early = tick(record, &machine, place, own);
                Ok(())
            }
            ProjectEdit::Reacts { on } => {
                record.set_reacts(on);
                Ok(())
            }
            ProjectEdit::Reviews { skip } => {
                record.set_reviews(if skip { Reviews::Skip } else { Reviews::Ask });
                Ok(())
            }
            ProjectEdit::RemoveFile { file } => {
                record.remove_file(&file);
                Ok(())
            }
            ProjectEdit::AddFiles { files } => {
                let done = record.add_files(&files, None);
                if done.is_ok() {
                    let at = now();
                    for file in &files {
                        project
                            .added
                            .insert(file_key(file), super::store::Added { at, version: None });
                    }
                }
                done
            }
            ProjectEdit::Pin { pin, pinned } => {
                record.set_pin(pin, pinned);
                Ok(())
            }
            ProjectEdit::AddView => record.add_view(&view_id()).map(drop),
            ProjectEdit::View {
                view,
                name,
                artifact,
            } => record.set_view(&view, name.as_deref(), artifact),
            ProjectEdit::RemoveView { view } => {
                record.remove_view(&view);
                Ok(())
            }
        };
        done.map_err(|error| error.agent_text())?;
        return_early?;
        inner.touch(at, true);
        inner.projects[at].revision
    };
    server.projects.persist(id);
    changed(server, id);
    if skipping {
        super::reviews::skip_open(server, id);
    }
    Ok(revision)
}

/// Refused unless `thing` is a file the app can show, there: one on this
/// machine is read; one on another must be among project `id`'s files.
fn shown_exists(server: &Server, id: &str, thing: &str) -> Result<(), String> {
    let invalid = || EditError::Invalid { field: "artifact" }.agent_text();
    artifact_kind(thing).ok_or_else(invalid)?;
    let machine = {
        let inner = server.projects.inner.lock().unwrap();
        let at = inner.project(id).ok_or(NO_PROJECT)?;
        inner.projects[at]
            .record
            .files
            .iter()
            .find(|file| file.path == thing)
            .map(|file| file.machine.clone())
    };
    match machine {
        Some(machine) if machine != MACHINE => Ok(()),
        _ => file_version(thing).map(drop).ok_or_else(invalid),
    }
}

/// What a person reads when the last machine threads run on would be
/// unticked (the original's words): it stays.
pub const LAST_PLACE: &str = "Threads need at least one machine";

/// Ticks `machine` for threads as `place` says, or unticks it (none). The
/// machine must be this one or one reached over SSH or the tailnet; the
/// last one threads may start on stays. With none ticked, threads run where
/// the project does: that machine, `own`, is ticked first, as the original's
/// Machines tab does.
fn tick(
    record: &mut gentle_core::projects::model::Project,
    machine: &str,
    place: Option<Place>,
    own: Place,
) -> Result<(), String> {
    if place.is_some() && machine != MACHINE && crate::hub::Target::of_machine(machine).is_none() {
        return Err(format!(
            "projects: threads run on this machine or on one reached over SSH or the tailnet, and {machine} is neither: a paired machine's key is the app's"
        ));
    }
    let implied = record.places.is_empty();
    match place {
        None => {
            let left = if implied {
                usize::from(machine != own.machine)
            } else {
                record
                    .places
                    .iter()
                    .filter(|one| one.machine != machine)
                    .count()
            };
            if left == 0 {
                return Err(LAST_PLACE.into());
            }
            if implied {
                record.set_place(&own.machine.clone(), Some(own)).ok();
            }
            record
                .set_place(machine, None)
                .map_err(|error| error.agent_text())
        }
        Some(place) => {
            if implied && machine != own.machine {
                record
                    .set_place(&own.machine.clone(), Some(own))
                    .map_err(|error| error.agent_text())?;
            }
            record
                .set_place(machine, Some(place))
                .map_err(|error| error.agent_text())
        }
    }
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
            // Given work it hasn't begun: stopped as that run begins.
            ThreadAct::Stop => {
                if member.run == Run::Busy || !member.inputs.is_empty() {
                    member.stop.get_or_insert(Stopper::Person);
                    abort = member.run == Run::Busy;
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
        super::remote::abort(server, thread);
    }
    if let Some(title) = title {
        super::remote::rename(server, thread, &title);
    }
    changed(server, id);
    Ok(revision)
}

/// A person's answer, from home, to question `dialog` of thread `thread` of
/// project `id`, wherever the thread runs.
pub fn answer(
    server: &Arc<Server>,
    id: &str,
    thread: &str,
    dialog: &str,
    answer: pi_rpc::UiAnswer,
) -> Result<(), String> {
    {
        let inner = server.projects.inner.lock().unwrap();
        let at = inner.project(id).ok_or(NO_PROJECT)?;
        if inner.projects[at].member(thread).is_none() {
            return Err(NO_THREAD.into());
        }
    }
    // A question of `project_ask`'s, saved with the project; else a dialog of
    // its agent's, where it runs.
    if let Some(done) = super::questions::answer(server, id, thread, dialog, &answer) {
        return done;
    }
    super::remote::answer(server, thread, dialog, answer)
}

#[cfg(test)]
mod tests {
    use super::*;
    use gentle_core::projects::model::{PullSeen, PullState, PullStateKind};

    /// A thread's pull requests stand by state (open, draft,
    /// closed, merged, unknown), each state's the newest first, as core's
    /// `pull_groups` draws them.
    #[test]
    fn a_threads_pull_requests_stand_by_state_the_newest_first() {
        let mut record = gentle_core::projects::model::Project::default();
        let url = |n: u32| format!("https://github.com/acme/sample/pull/{n}");
        let open = PullState {
            state: PullStateKind::Open,
            ..PullState::default()
        };
        record.pulls.insert(url(7), PullSeen { is: open, at: 1 });
        let shown = pulls_shown(&record, &[url(7), url(20), url(30)]);
        let order: Vec<&str> = shown.iter().map(|one| one.url.as_str()).collect();
        assert_eq!(order, [url(7), url(30), url(20)]);
        let shown = pulls_shown(&record, &[url(20), url(7), url(30)]);
        let order: Vec<&str> = shown.iter().map(|one| one.url.as_str()).collect();
        assert_eq!(order, [url(7), url(30), url(20)]);
    }

    /// A save that read the project before its removal writes nothing after it.
    #[test]
    fn a_removed_project_is_never_written_back() {
        let state = std::env::temp_dir().join(format!(
            "gss-removed-{}-{}",
            std::process::id(),
            crate::saved::new_id()
        ));
        std::fs::create_dir_all(&state).unwrap();
        let engine = super::super::Projects::load(&state);
        {
            let mut inner = engine.inner.lock().unwrap();
            inner.projects.push(Saved {
                id: "p1".into(),
                name: "Shop".into(),
                created: 1,
                revision: 1,
                record: Default::default(),
                orchestrator: Member::new("m", "/w", MACHINE, "Shop", 1),
                threads: Vec::new(),
                deliveries: Vec::new(),
                added: Default::default(),
                questions: Vec::new(),
            });
            inner.touch(0, false);
        }
        engine.persist("p1");
        let file = super::super::store::file(&state, "p1");
        assert!(file.is_file());
        engine.inner.lock().unwrap().touch(0, true);
        engine.forget("p1");
        engine.persist("p1");
        let back = file.exists();
        let _ = std::fs::remove_dir_all(&state);
        assert!(!back, "written back after its removal");
    }

    /// A project whose machines are its own alone tells its orchestrator of
    /// no places, also where its own one is ticked; another machine's place
    /// or thread keeps the places as they are.
    #[test]
    fn a_project_on_its_own_machine_tells_of_no_places() {
        let place = |machine: &str| Place {
            machine: machine.into(),
            name: machine.into(),
            folder: "/w".into(),
            vms: false,
        };
        let mut project = Saved {
            id: "p1".into(),
            name: "Shop".into(),
            created: 1,
            revision: 1,
            record: Default::default(),
            orchestrator: Member::new("m", "/w", MACHINE, "Shop", 1),
            threads: Vec::new(),
            deliveries: Vec::new(),
            added: Default::default(),
            questions: Vec::new(),
        };
        project.record.places = vec![place(MACHINE)];
        let places = |project: &Saved| context(project, &project.orchestrator, "mac").places.len();
        assert_eq!(places(&project), 0);
        project
            .threads
            .push(Member::new("t", "/w", "ssh://me@box", "T", 1));
        assert_eq!(places(&project), 1);
        project.threads.clear();
        project.record.places.push(place("ssh://me@box"));
        assert_eq!(places(&project), 2);
    }
}
