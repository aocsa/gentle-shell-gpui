//! Talking to this computer's server about its projects ("Client messages"
//! in `docs/projects.md`): each request has an id of its own and one answer;
//! `projects_changed` asks again for what changed. Nothing is polled.

use gpui_kit::component::WindowExt as _;
use gpui_kit::component::notification::Notification;
use gpui_kit::*;
use pi_rpc::remote::relay::projects::{
    ProjectEdit, ProjectRequest, ProjectSummary, ProjectView, ThreadAct, ThreadAnswer, Unreadable,
    supports_projects,
};
use serde_json::Value;

use super::{Pending, Projects, Support, now_ms};
use crate::features::remote;
use crate::shared::language;

/// The ids of this feature's requests start so; no other request's do.
const PREFIX: &str = "projects-";

/// What a made or adopted project's answer brings: its id and its
/// orchestrator's session, or why not.
pub(crate) type Started = async_channel::Receiver<Result<(String, String), String>>;

/// This computer's server said `hello`: it runs projects or it doesn't.
pub(crate) fn connected(hello: &Value, cx: &mut App) {
    if !cx.has_global::<Projects>() {
        return;
    }
    let supported = supports_projects(hello);
    let projects = cx.global_mut::<Projects>();
    projects.pending.clear();
    projects.support = if supported { Support::Yes } else { Support::No };
    if supported {
        refresh(cx);
        return;
    }
    if std::mem::replace(&mut projects.said, true) {
        return;
    }
    // Said once, where the person is; the section then stays away.
    let text = language::text(cx, "projects.unsupported");
    if let Some(window) = cx.active_window().or_else(|| cx.windows().first().copied()) {
        let _ = window.update(cx, |_, window, cx| {
            window.push_notification(Notification::info(text), cx)
        });
    }
}

/// The connection went: what was asked won't be answered. What was listed
/// stays as it was last seen.
pub(crate) fn lost(cx: &mut App) {
    if cx.has_global::<Projects>() {
        let projects = cx.global_mut::<Projects>();
        projects.pending.clear();
        projects.support = Support::Unknown;
        cx.refresh_windows();
    }
}

/// Sends `request`, to be answered as `pending`; why not when it can't go.
fn send(request: ProjectRequest, pending: Pending, cx: &mut App) -> Result<(), String> {
    let Some(projects) = cx.try_global::<Projects>() else {
        return Err(language::text(cx, "projects.not_connected"));
    };
    if projects.support != Support::Yes {
        return Err(language::text(cx, "projects.not_connected"));
    }
    let projects = cx.global_mut::<Projects>();
    projects.next += 1;
    let id = format!("{PREFIX}{}", projects.next);
    let message = request.to_json(&id);
    remote::tell_this_machine(&message, cx)?;
    cx.global_mut::<Projects>().pending.insert(id, pending);
    Ok(())
}

/// Asks for the list again, unless that is on its way.
pub(crate) fn refresh(cx: &mut App) {
    let listing = cx
        .try_global::<Projects>()
        .is_some_and(|p| p.pending.values().any(|p| matches!(p, Pending::List)));
    if !listing {
        let _ = send(ProjectRequest::List, Pending::List, cx);
    }
}

/// Asks for `project`'s view, unless that is on its way.
fn ask_view(project: &str, cx: &mut App) {
    let asking = cx.try_global::<Projects>().is_some_and(|p| {
        (p.pending.values()).any(|p| matches!(p, Pending::Get(id) if id == project))
    });
    if !asking {
        let request = ProjectRequest::Get {
            project: project.to_string(),
        };
        let _ = send(request, Pending::Get(project.to_string()), cx);
    }
}

/// Makes a project called `name` in `folder`: the receiver gets its id and
/// its orchestrator's session, or why not.
pub(crate) fn create(name: &str, folder: &str, cx: &mut App) -> Result<Started, String> {
    let (answer, answered) = async_channel::bounded(1);
    let request = ProjectRequest::Create {
        name: name.trim().to_string(),
        folder: Some(folder.to_string()),
        launch: None,
    };
    send(request, Pending::Start(answer), cx)?;
    Ok(answered)
}

/// Turns the ordinary session `session` into a project called `name`.
pub(crate) fn adopt(session: &str, name: Option<String>, cx: &mut App) -> Result<Started, String> {
    let (answer, answered) = async_channel::bounded(1);
    let request = ProjectRequest::Adopt {
        session: session.to_string(),
        name,
        launch: None,
    };
    send(request, Pending::Start(answer), cx)?;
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
    let Some(projects) = cx.try_global::<Projects>() else {
        return Err(language::text(cx, "projects.not_connected"));
    };
    if projects.support != Support::Yes {
        return Err(language::text(cx, "projects.not_connected"));
    }
    let projects = cx.global_mut::<Projects>();
    projects.next += 1;
    let id = format!("{PREFIX}{}", projects.next);
    let message = ThreadAnswer {
        project: project.to_string(),
        thread: thread.to_string(),
        dialog: dialog.to_string(),
        answer,
    }
    .to_json(&id);
    remote::tell_this_machine(&message, cx)?;
    let (said, hears) = async_channel::bounded(1);
    cx.global_mut::<Projects>()
        .pending
        .insert(id, Pending::Answer(said));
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
    send(request, Pending::Answer(said), cx)?;
    Ok(hears)
}

fn act(project: &str, request: ProjectRequest, cx: &mut App) {
    let refused = send(request, Pending::Act(project.to_string()), cx).err();
    if cx.has_global::<Projects>() {
        let refused_map = &mut cx.global_mut::<Projects>().refused;
        match refused {
            Some(why) => refused_map.insert(project.to_string(), why),
            None => refused_map.remove(project),
        };
        cx.refresh_windows();
    }
}

/// Takes `message` from this computer's server when it is this feature's;
/// whether it was.
pub(crate) fn heard(message: &Value, cx: &mut App) -> bool {
    if !cx.has_global::<Projects>() {
        return false;
    }
    if message["type"] == "projects_changed" {
        changed(message, cx);
        return true;
    }
    let Some(id) = message["id"].as_str().filter(|id| id.starts_with(PREFIX)) else {
        return false;
    };
    let Some(pending) = cx.global_mut::<Projects>().pending.remove(id) else {
        return true;
    };
    let error = (message["type"] == "error").then(|| {
        message["message"]
            .as_str()
            .unwrap_or("the server refused")
            .to_string()
    });
    match pending {
        Pending::List => listed(message, error, cx),
        Pending::Get(project) => got(&project, message, error, cx),
        Pending::Start(answer) => {
            let outcome = match error {
                Some(why) => Err(why),
                None => match (message["project"].as_str(), message["session"].as_str()) {
                    (Some(project), Some(session)) => Ok((project.into(), session.into())),
                    _ => Err(language::text(cx, "projects.unconfirmed")),
                },
            };
            let _ = answer.try_send(outcome);
            refresh(cx);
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

/// `projects_changed`: the list again, and the view of that project when it
/// is behind.
fn changed(message: &Value, cx: &mut App) {
    let project = message["project"].as_str().unwrap_or_default().to_string();
    let revision = message["revision"].as_u64().unwrap_or(0);
    refresh(cx);
    let behind = cx
        .try_global::<Projects>()
        .and_then(|p| p.views.get(&project))
        .is_none_or(|view| view.revision < revision);
    if !project.is_empty() && behind {
        ask_view(&project, cx);
    }
}

fn listed(message: &Value, error: Option<String>, cx: &mut App) {
    if let Some(why) = error {
        eprintln!("projects: the list was refused: {why}");
        return;
    }
    let list: Vec<ProjectSummary> =
        serde_json::from_value(message["projects"].clone()).unwrap_or_default();
    let unreadable: Vec<Unreadable> =
        serde_json::from_value(message["unreadable"].clone()).unwrap_or_default();
    let projects = cx.global_mut::<Projects>();
    let behind: Vec<String> = list
        .iter()
        .filter(|summary| {
            (projects.views.get(&summary.id)).is_none_or(|view| view.revision < summary.revision)
        })
        .map(|summary| summary.id.clone())
        .collect();
    projects
        .views
        .retain(|id, _| list.iter().any(|summary| summary.id == *id));
    let forgot = projects.own.keep_only(list.iter().map(|p| p.id.as_str()));
    projects.list = Some(list);
    if projects.remember_sessions() || forgot {
        projects.save();
    }
    projects.unreadable = unreadable;
    for project in behind {
        ask_view(&project, cx);
    }
}

fn got(project: &str, message: &Value, error: Option<String>, cx: &mut App) {
    if error.is_some() {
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
