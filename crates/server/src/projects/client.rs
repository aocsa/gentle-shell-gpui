//! The owner's requests (`docs/projects.md`, "Client messages"), parsed by
//! the relay (`pi_rpc::remote::relay::projects`), each answered once with its
//! `id`. The host checks that the client is the machine's owner, and that
//! only one on this machine chooses how an agent starts (`launch`).

use std::sync::Arc;

use pi_rpc::remote::relay::projects::{
    ProjectRequest, ThreadAnswer, project_answer, project_answered, project_done, project_revised,
    project_started, projects_answer,
};
use serde_json::{Value, json};

use super::engine;
use crate::host::Server;

/// The answer to request `id` of client `number`.
pub fn answer(server: &Arc<Server>, number: u64, id: &str, request: ProjectRequest) -> Value {
    match act(server, number, id, request) {
        Ok(answer) => answer,
        Err(why) => json!({"type": "error", "id": id, "message": why}),
    }
}

fn act(
    server: &Arc<Server>,
    number: u64,
    id: &str,
    request: ProjectRequest,
) -> Result<Value, String> {
    let engine = &server.projects;
    match request {
        ProjectRequest::List => {
            let mut inner = engine.inner.lock().unwrap();
            inner.listeners.insert(number);
            let mut list: Vec<_> = inner
                .projects
                .iter()
                .map(|project| engine::summary(&inner, project))
                .collect();
            list.sort_by_key(|summary| std::cmp::Reverse(summary.last_activity));
            Ok(projects_answer(id, &list, &inner.unreadable))
        }
        ProjectRequest::Create {
            name,
            folder,
            launch,
        } => {
            let folder = server.project_folder(folder.as_deref().unwrap_or("~"))?;
            let (project, session) = engine::create(server, &name, &folder, launch)?;
            Ok(project_started(id, false, &project, &session))
        }
        ProjectRequest::Adopt {
            session,
            name,
            launch,
        } => {
            let project = engine::adopt(server, &session, name, launch)?;
            Ok(project_started(id, true, &project, &session))
        }
        ProjectRequest::Get { project } => {
            let links = engine.remote.statuses();
            let inner = engine.inner.lock().unwrap();
            let at = inner.project(&project).ok_or(engine::NO_PROJECT)?;
            let mut view = engine::view(&inner, &inner.projects[at], &engine.machine, &links);
            drop(inner);
            engine::stat_artifacts(&mut view.artifacts);
            Ok(project_answer(id, &view))
        }
        ProjectRequest::Edit { project, edit } => {
            let revision = engine::edit(server, &project, edit)?;
            Ok(project_revised(id, false, revision))
        }
        ProjectRequest::Thread {
            project,
            thread,
            act,
        } => {
            let revision = engine::thread_act(server, &project, &thread, act)?;
            Ok(project_revised(id, true, revision))
        }
        ProjectRequest::RefreshPulls { project } => {
            if engine.inner.lock().unwrap().project(&project).is_none() {
                return Err(engine::NO_PROJECT.into());
            }
            super::pulls::refresh(server, &project)?;
            Ok(project_done(id, false))
        }
        ProjectRequest::Remove { project } => {
            engine::remove(server, &project)?;
            Ok(project_done(id, true))
        }
    }
}

/// The answer to `project_answer` `id`: a person's answer to a thread's
/// question, wherever the thread runs.
pub fn answer_thread(server: &Arc<Server>, id: &str, asked: ThreadAnswer) -> Value {
    let ThreadAnswer {
        project,
        thread,
        dialog,
        answer,
    } = asked;
    match engine::answer(server, &project, &thread, &dialog, answer) {
        Ok(()) => project_answered(id),
        Err(why) => json!({"type": "error", "id": id, "message": why}),
    }
}
