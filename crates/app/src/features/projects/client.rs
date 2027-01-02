//! Talking to each machine's server about its projects ("Client messages"
//! in `docs/projects.md`): each request has an id of its own, goes to one
//! machine and is answered by that one; `projects_changed` asks again for
//! what changed. Nothing is polled. A request about a project goes to the
//! project's machine.

use gpui_kit::component::WindowExt as _;
use gpui_kit::component::notification::Notification;
use gpui_kit::*;
use pi_rpc::remote::relay::projects::{
    ProjectEdit, ProjectRequest, ProjectSummary, ProjectView, ThreadAct, ThreadAnswer, Unreadable,
    supports_projects,
};
use serde_json::Value;

use gentle_core::remote_machines::THIS_MACHINE;

use super::{Pending, Projects, Support, now_ms};
use crate::features::remote;
use crate::shared::language;

/// The ids of this feature's requests start so; no other request's do.
const PREFIX: &str = "projects-";

/// What a made or adopted project's answer brings: its id and its
/// orchestrator's session, or why not.
pub(crate) type Started = async_channel::Receiver<Result<(String, String), String>>;

/// The server of the machine whose key is `machine` said `hello`: it runs
/// projects or it doesn't. This computer reached by another address lists
/// its projects once, under its own key.
pub(crate) fn connected(machine: &str, hello: &Value, cx: &mut App) {
    if !cx.has_global::<Projects>() {
        return;
    }
    if machine != THIS_MACHINE && remote::is_this_computer(machine, cx) {
        drop_machine(machine, cx);
        return;
    }
    if machine == THIS_MACHINE {
        let twins: Vec<String> = (cx.global::<Projects>().machines.keys())
            .filter(|key| *key != THIS_MACHINE && remote::is_this_computer(key, cx))
            .cloned()
            .collect();
        for twin in twins {
            drop_machine(&twin, cx);
        }
    }
    let supported = supports_projects(hello);
    let projects = cx.global_mut::<Projects>();
    projects.pending.retain(|_, (on, _)| on != machine);
    let state = projects.machines.entry(machine.to_string()).or_default();
    state.connected = true;
    state.support = if supported { Support::Yes } else { Support::No };
    if supported {
        refresh_on(machine, cx);
        return;
    }
    forget_list(machine, cx);
    // Said once, for this computer only, where the person is; the section
    // then stays away unless another machine runs projects.
    let projects = cx.global_mut::<Projects>();
    if machine != THIS_MACHINE || std::mem::replace(&mut projects.said, true) {
        return;
    }
    let text = language::text(cx, "projects.unsupported");
    if let Some(window) = cx.active_window().or_else(|| cx.windows().first().copied()) {
        let _ = window.update(cx, |_, window, cx| {
            window.push_notification(Notification::info(text), cx)
        });
    }
}

/// The connection to the machine whose key is `machine` went: what was
/// asked of it won't be answered. Its projects stay as last seen, offline.
pub(crate) fn lost(machine: &str, cx: &mut App) {
    if cx.has_global::<Projects>() {
        let projects = cx.global_mut::<Projects>();
        projects.pending.retain(|_, (on, _)| on != machine);
        if let Some(state) = projects.machines.get_mut(machine) {
            state.connected = false;
        }
        cx.refresh_windows();
    }
}

/// The machine whose key is `machine` was removed from the app's machines:
/// its projects go at once, with what was kept of them here.
pub(crate) fn removed(machine: &str, cx: &mut App) {
    if !cx.has_global::<Projects>() || machine == THIS_MACHINE {
        return;
    }
    drop_machine(machine, cx);
    let projects = cx.global_mut::<Projects>();
    if projects.own.keep_only(machine, std::iter::empty()) {
        projects.save();
    }
    cx.refresh_windows();
}

/// Forgets all of `machine`: its state, its requests on their way and its
/// projects (what is the person's own stays).
fn drop_machine(machine: &str, cx: &mut App) {
    forget_list(machine, cx);
    let projects = cx.global_mut::<Projects>();
    projects.machines.remove(machine);
    projects.pending.retain(|_, (on, _)| on != machine);
    cx.refresh_windows();
}

/// Forgets the list of `machine` and the views of its projects.
fn forget_list(machine: &str, cx: &mut App) {
    let projects = cx.global_mut::<Projects>();
    if let Some(state) = projects.machines.get_mut(machine) {
        state.list = None;
        state.unreadable.clear();
    }
    let gone: Vec<String> = (projects.owners.iter())
        .filter(|(_, on)| *on == machine)
        .map(|(project, _)| project.clone())
        .collect();
    for project in gone {
        projects.owners.remove(&project);
        projects.views.remove(&project);
    }
}

/// What a server says of projects to one that isn't its machine's owner: a
/// paired device, or a client the tailnet only identifies.
const NOT_THE_OWNER: &str = "may not use its projects";
const ONLY_THE_OWNER: &str = "only this machine's owner may use its projects";

/// The machine a request about `project` goes to; why not when the project
/// is no machine's any more.
fn machine_for(project: &str, cx: &App) -> Result<String, String> {
    super::get(cx)
        .and_then(|p| p.machine_of(project))
        .map(str::to_string)
        .ok_or_else(|| language::text(cx, "projects.not_connected"))
}

/// Sends `request` to `machine`, to be answered as `pending`; why not when
/// it can't go.
fn send(
    machine: &str,
    request: ProjectRequest,
    pending: Pending,
    cx: &mut App,
) -> Result<(), String> {
    tell(machine, |id| request.to_json(id), pending, cx)
}

/// Sends `machine` the message `message` makes with a new id, to be
/// answered as `pending`; why not when it can't go.
fn tell(
    machine: &str,
    message: impl FnOnce(&str) -> Value,
    pending: Pending,
    cx: &mut App,
) -> Result<(), String> {
    let Some(projects) = cx.try_global::<Projects>() else {
        return Err(language::text(cx, "projects.not_connected"));
    };
    if projects.support_of(machine) != Support::Yes || !projects.connected(machine) {
        return Err(not_connected(machine, cx));
    }
    let projects = cx.global_mut::<Projects>();
    projects.next += 1;
    let id = format!("{PREFIX}{}", projects.next);
    remote::tell_machine(machine, &message(&id), cx).map_err(|_| not_connected(machine, cx))?;
    let pending = (machine.to_string(), pending);
    cx.global_mut::<Projects>().pending.insert(id, pending);
    Ok(())
}

/// Why nothing goes to `machine`: it isn't connected.
fn not_connected(machine: &str, cx: &App) -> String {
    if machine == THIS_MACHINE {
        return language::text(cx, "projects.not_connected");
    }
    let name = remote::machine_name(machine, cx);
    language::text(cx, "workspace.machines.not_connected").replace("{}", &name)
}

/// Asks `machine` for its list again, unless that is on its way.
fn refresh_on(machine: &str, cx: &mut App) {
    let listing = cx.try_global::<Projects>().is_some_and(|p| {
        (p.pending.values()).any(|(on, p)| on == machine && matches!(p, Pending::List))
    });
    if !listing {
        let _ = send(machine, ProjectRequest::List, Pending::List, cx);
    }
}

/// Asks `machine` for `project`'s view, unless that is on its way.
fn ask_view(machine: &str, project: &str, cx: &mut App) {
    let asking = cx.try_global::<Projects>().is_some_and(|p| {
        (p.pending.values())
            .any(|(on, p)| on == machine && matches!(p, Pending::Get(id) if id == project))
    });
    if !asking {
        let request = ProjectRequest::Get {
            project: project.to_string(),
        };
        let _ = send(machine, request, Pending::Get(project.to_string()), cx);
    }
}

/// Makes a project called `name` in `folder` on `machine`: the receiver
/// gets its id and its orchestrator's session, or why not.
pub(crate) fn create(
    machine: &str,
    name: &str,
    folder: &str,
    cx: &mut App,
) -> Result<Started, String> {
    let (answer, answered) = async_channel::bounded(1);
    let request = ProjectRequest::Create {
        name: name.trim().to_string(),
        folder: Some(folder.to_string()),
        launch: None,
    };
    send(machine, request, Pending::Start(answer), cx)?;
    Ok(answered)
}

/// Turns the ordinary session `session` of `machine` into a project called
/// `name`.
pub(crate) fn adopt(
    machine: &str,
    session: &str,
    name: Option<String>,
    cx: &mut App,
) -> Result<Started, String> {
    let (answer, answered) = async_channel::bounded(1);
    let request = ProjectRequest::Adopt {
        session: session.to_string(),
        name,
        launch: None,
    };
    send(machine, request, Pending::Start(answer), cx)?;
    Ok(answered)
}

/// Answers the question `dialog` of `thread` of `project` through the
/// project's home, which reaches the thread wherever it runs: what the server
/// says of it (`project_answered`, or an error), or why it didn't go.
pub(crate) fn answer_thread(
    project: &str,
    thread: &str,
    dialog: &str,
    answer: pi_rpc::UiAnswer,
    cx: &mut App,
) -> Result<async_channel::Receiver<Value>, String> {
    let message = ThreadAnswer {
        project: project.to_string(),
        thread: thread.to_string(),
        dialog: dialog.to_string(),
        answer,
    };
    let (said, hears) = async_channel::bounded(1);
    let machine = machine_for(project, cx)?;
    tell(
        &machine,
        |id| message.to_json(id),
        Pending::Answer(said),
        cx,
    )?;
    Ok(hears)
}

/// Renames `project`.
pub(crate) fn rename(project: &str, name: &str, cx: &mut App) {
    let request = ProjectRequest::Edit {
        project: project.to_string(),
        edit: ProjectEdit::Name {
            name: name.trim().to_string(),
        },
    };
    act(project, request, cx);
}

/// Deletes `project` on the server: its sessions end; its conversations,
/// files and branches stay.
pub(crate) fn delete(project: &str, cx: &mut App) {
    let request = ProjectRequest::Remove {
        project: project.to_string(),
    };
    act(project, request, cx);
}

/// Does `act` to `thread` of `project`.
pub(crate) fn thread_act(project: &str, thread: &str, act_on: ThreadAct, cx: &mut App) {
    let request = ProjectRequest::Thread {
        project: project.to_string(),
        thread: thread.to_string(),
        act: act_on,
    };
    act(project, request, cx);
}

/// Makes `edit` to `project`; a refusal is said in the panel.
pub(crate) fn edit(project: &str, edit: ProjectEdit, cx: &mut App) {
    let request = ProjectRequest::Edit {
        project: project.to_string(),
        edit,
    };
    act(project, request, cx);
}

/// Makes `edit` to `project`: what the server says of it comes on the
/// receiver (`project_edited`, or an error with its words).
pub(crate) fn edit_told(
    project: &str,
    edit: ProjectEdit,
    cx: &mut App,
) -> Result<async_channel::Receiver<Value>, String> {
    let request = ProjectRequest::Edit {
        project: project.to_string(),
        edit,
    };
    let (said, hears) = async_channel::bounded(1);
    let machine = machine_for(project, cx)?;
    send(&machine, request, Pending::Answer(said), cx)?;
    Ok(hears)
}

fn act(project: &str, request: ProjectRequest, cx: &mut App) {
    let refused = machine_for(project, cx)
        .and_then(|machine| send(&machine, request, Pending::Act(project.to_string()), cx))
        .err();
    if cx.has_global::<Projects>() {
        let refused_map = &mut cx.global_mut::<Projects>().refused;
        match refused {
            Some(why) => refused_map.insert(project.to_string(), why),
            None => refused_map.remove(project),
        };
        cx.refresh_windows();
    }
}

/// Takes `message` from the server of the machine whose key is `machine`
/// when it is this feature's; whether it was. An answer to a request that
/// went to another machine is passed over.
pub(crate) fn heard(machine: &str, message: &Value, cx: &mut App) -> bool {
    if !cx.has_global::<Projects>() {
        return false;
    }
    if !cx.global::<Projects>().machines.contains_key(machine) {
        return false;
    }
    if message["type"] == "projects_changed" {
        changed(machine, message, cx);
        return true;
    }
    let Some(id) = message["id"].as_str().filter(|id| id.starts_with(PREFIX)) else {
        return false;
    };
    let projects = cx.global_mut::<Projects>();
    if projects.pending.get(id).is_none_or(|(on, _)| on != machine) {
        return true;
    }
    let Some((_, pending)) = projects.pending.remove(id) else {
        return true;
    };
    let error = (message["type"] == "error").then(|| {
        message["message"]
            .as_str()
            .unwrap_or("the server refused")
            .to_string()
    });
    match pending {
        Pending::List => listed(machine, message, error, cx),
        Pending::Get(project) => got(machine, &project, message, error, cx),
        Pending::Start(answer) => {
            let outcome = match error {
                Some(why) => Err(why),
                None => match (message["project"].as_str(), message["session"].as_str()) {
                    (Some(project), Some(session)) => Ok((project.into(), session.into())),
                    _ => Err(language::text(cx, "projects.unconfirmed")),
                },
            };
            // Its machine is known at once, before the list names it.
            if let Ok((project, _)) = &outcome {
                let owners = &mut cx.global_mut::<Projects>().owners;
                let on = machine.to_string();
                owners.entry(String::clone(project)).or_insert(on);
            }
            let _ = answer.try_send(outcome);
            refresh_on(machine, cx);
        }
        Pending::Answer(said) => {
            let _ = said.try_send(message.clone());
        }
        Pending::Act(project) => {
            let refused = &mut cx.global_mut::<Projects>().refused;
            match error {
                Some(why) => refused.insert(project, why),
                None => refused.remove(&project),
            };
        }
    }
    cx.refresh_windows();
    true
}

/// Whether what `machine` says of `project` counts: the project is its, or
/// no machine listed it yet.
fn owns(machine: &str, project: &str, cx: &App) -> bool {
    cx.try_global::<Projects>()
        .is_some_and(|p| p.owners.get(project).is_none_or(|on| on == machine))
}

/// `projects_changed`: the list again, and the view of that project when it
/// is behind.
fn changed(machine: &str, message: &Value, cx: &mut App) {
    let project = message["project"].as_str().unwrap_or_default().to_string();
    let revision = message["revision"].as_u64().unwrap_or(0);
    refresh_on(machine, cx);
    let behind = cx
        .try_global::<Projects>()
        .and_then(|p| p.views.get(&project))
        .is_none_or(|view| view.revision < revision);
    if !project.is_empty() && behind && owns(machine, &project, cx) {
        ask_view(machine, &project, cx);
    }
}

fn listed(machine: &str, message: &Value, error: Option<String>, cx: &mut App) {
    if let Some(why) = error {
        eprintln!("projects: {machine} refused the list: {why}");
        // Any other reason keeps what was listed: it is asked again.
        if !why.contains(NOT_THE_OWNER) && !why.contains(ONLY_THE_OWNER) {
            return;
        }
        // A server that runs none for this app isn't asked again on this
        // connection.
        if let Some(state) = cx.global_mut::<Projects>().machines.get_mut(machine) {
            state.support = Support::Refused;
        }
        forget_list(machine, cx);
        return;
    }
    let list: Vec<ProjectSummary> = match serde_json::from_value(message["projects"].clone()) {
        Ok(list) => list,
        Err(why) => {
            eprintln!("projects: the list can't be read: {why}");
            return;
        }
    };
    let unreadable: Vec<Unreadable> =
        serde_json::from_value(message["unreadable"].clone()).unwrap_or_default();
    let projects = cx.global_mut::<Projects>();
    // Another machine's project keeps what it shows, also when this list
    // names the same id. This computer's own list goes first.
    let theirs = |id: &str| {
        machine != THIS_MACHINE && (projects.owners.get(id)).is_some_and(|on| on != machine)
    };
    let mine: Vec<String> = (list.iter())
        .filter(|summary| !theirs(&summary.id))
        .map(|summary| summary.id.clone())
        .collect();
    for id in &mine {
        // Shown of another machine until now: that view goes.
        if projects.owners.get(id).is_some_and(|on| on != machine) {
            projects.views.remove(id);
        }
    }
    let behind: Vec<String> = list
        .iter()
        .filter(|summary| mine.contains(&summary.id))
        .filter(|summary| {
            (projects.views.get(&summary.id)).is_none_or(|view| view.revision < summary.revision)
        })
        .map(|summary| summary.id.clone())
        .collect();
    let owners = &projects.owners;
    projects
        .views
        .retain(|id, _| owners.get(id).is_some_and(|on| on != machine) || mine.contains(id));
    projects.owners.retain(|_, on| on != machine);
    let mut forgot = projects
        .own
        .keep_only(machine, mine.iter().map(String::as_str));
    for id in &mine {
        projects.owners.insert(id.clone(), machine.to_string());
        forgot |= projects.own.set_machine(id, machine);
    }
    let state = projects.machines.entry(machine.to_string()).or_default();
    state.list = Some(list);
    state.unreadable = unreadable;
    if projects.remember_sessions() || forgot {
        projects.save();
    }
    for project in behind {
        ask_view(machine, &project, cx);
    }
}

fn got(machine: &str, project: &str, message: &Value, error: Option<String>, cx: &mut App) {
    if error.is_some() || !owns(machine, project, cx) {
        return;
    }
    let Some(view) = ProjectView::parse(message) else {
        return;
    };
    let now = now_ms();
    let projects = cx.global_mut::<Projects>();
    let rows: Vec<_> = super::threads::rows(&view).into_iter().flatten().collect();
    let seen = projects.unheard.remove(project).unwrap_or_default();
    let seen = gentle_core::projects::threads::note_unheard(&seen, &rows, now);
    projects.unheard.insert(project.to_string(), seen);
    projects.views.insert(project.to_string(), view);
    if projects.remember_sessions() {
        projects.save();
    }
    super::asks::pass_words(cx);
}
