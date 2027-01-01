//! What the Projects engine (`crate::projects`) asks of the server: its
//! sessions started, woken, started again, stopped and named as ordinary
//! served sessions, and its owner's clients told of changes. Each takes the
//! state lock itself, so the engine calls them without its own.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use pi_rpc::PiProcess;
use pi_rpc::remote::relay::Launch;
use serde_json::{Value, json};

use super::{STOP_GRACE, Server, Start, folder};
use crate::saved::Permissions;

/// A session as the engine sees it.
pub(crate) struct SessionLook {
    /// Its agent, while it is awake.
    pub process: Option<Arc<PiProcess>>,
    /// Whether it could be attached to now, waking it when it sleeps.
    pub available: bool,
    pub file: Option<String>,
    pub cwd: String,
    pub title: String,
}

impl Server {
    /// Session `id`, when it is listed.
    pub(crate) fn project_session(&self, id: &str) -> Option<SessionLook> {
        let mut state = self.state.lock().unwrap();
        let session = state.session(id)?;
        Some(SessionLook {
            process: session.process.clone().filter(|process| !process.ended()),
            available: session.available(),
            file: session.session_file.clone(),
            cwd: session.cwd.display().to_string(),
            title: session.title.clone(),
        })
    }

    /// Starts session `id` of a project, titled `title`, in `cwd`, as `launch`
    /// says, resuming the conversation it had: the engine knows it already,
    /// so its agent gets the extension.
    pub(crate) fn start_project_session(
        self: &Arc<Self>,
        id: &str,
        title: &str,
        cwd: &Path,
        launch: Option<Launch>,
    ) -> Result<(), String> {
        // Its conversation as the project knows it, else as this server does.
        let known = {
            let mut state = self.state.lock().unwrap();
            state
                .session(id)
                .and_then(|session| session.session_file.clone())
        };
        let resume = self
            .projects
            .file_of(id)
            .or(known)
            .filter(|file| Path::new(file).is_file());
        // A thread starts in the mode its orchestrator's session has now: a
        // person who chose one for the project's chat means its threads too.
        let mode = self
            .projects
            .orchestrator_of(id)
            .and_then(|main| self.permission_mode(&main))
            .or_else(|| self.projects.guests.mode_of(id));
        let permissions = Permissions {
            mode,
            ..Permissions::default()
        };
        self.start(Start {
            id: id.to_string(),
            title: title.to_string(),
            cwd: cwd.to_path_buf(),
            launch,
            agent: None,
            bot_id: None,
            resume,
            restored: false,
            permissions,
            profile: None,
            interrupted: false,
        })
    }

    /// Asks session `id`'s agent for its conversation file again, waiting for
    /// the answer: one not learned as the agent started (it didn't answer in
    /// time) would be lost to a crash, the session starting a new one.
    pub(crate) fn learn_project_file(self: &Arc<Self>, id: &str) {
        self.remember_file(id);
        // Known to the server already: the project learns it too.
        if let Some(file) = self.project_session(id).and_then(|look| look.file) {
            crate::projects::file_learned(self, id, &file);
        }
    }

    /// The permission mode session `id` has now, when it is known.
    pub(crate) fn permission_mode(&self, id: &str) -> Option<String> {
        let mut state = self.state.lock().unwrap();
        state.session(id)?.permissions.mode.clone()
    }

    /// Starts sleeping session `id`'s agent again, as a client's write does.
    pub(crate) fn wake_project_session(self: &Arc<Self>, id: &str) -> Result<(), String> {
        let gate = self.wake_gate(id)?;
        let _waking = gate.lock().unwrap();
        self.wake_locked(0, id, None)
            .map_err(|refusal| refusal.reason)
    }

    /// Starts session `id`'s agent again, in `cwd` or its own folder, on its
    /// conversation: nothing is lost, or it is refused.
    pub(crate) fn restart_project_session(
        self: &Arc<Self>,
        id: &str,
        cwd: Option<&Path>,
        launch: Option<Launch>,
    ) -> Result<(), String> {
        let (own, file) = {
            let mut state = self.state.lock().unwrap();
            let session = state.session(id).ok_or(super::NO_SESSION)?;
            (session.cwd.clone(), session.session_file.clone())
        };
        let cwd = cwd.map_or(own.clone(), Path::to_path_buf);
        let as_it_is = (file.is_some() && cwd == own)
            .then_some("that session is at work; it was not started again");
        self.restart(id, &cwd.display().to_string(), launch, file, None, as_it_is)
    }

    /// Ends session `id`: its agent stops, its conversation stays.
    pub(crate) fn close_project_session(&self, id: &str) {
        let process = {
            let mut state = self.state.lock().unwrap();
            let Some(session) = state.session(id) else {
                return;
            };
            match session.process.clone().filter(|_| session.ended.is_none()) {
                Some(process) => {
                    session.closing = true;
                    Some(process)
                }
                None => None,
            }
        };
        match process {
            Some(process) => process.shutdown(STOP_GRACE),
            None => self.unlist(id),
        }
    }

    /// Stops the run of session `id`'s agent.
    pub(crate) fn abort_project_session(&self, id: &str) {
        let process = self.project_session(id).and_then(|look| look.process);
        if let Some(process) = process
            && let Err(error) = process.relay(json!({"type": "abort"}))
        {
            eprintln!("project session {id}: could not stop its run: {error:#}");
        }
    }

    /// Session `id` is called `title` now.
    pub(crate) fn rename_project_session(&self, id: &str, title: &str) {
        let mut state = self.state.lock().unwrap();
        if let Some(session) = state.session(id)
            && session.title != title
        {
            session.title = title.to_string();
            state.persist(&self.saved_path());
            state.announce();
        }
    }

    /// Sends client `number` `message`; whether it is still there.
    pub(crate) fn send_to_client(&self, number: u64, message: &Value) -> bool {
        let mut state = self.state.lock().unwrap();
        match state.client(number) {
            Some(client) => client.connection.send(message).is_ok(),
            None => false,
        }
    }

    /// Answers session `id`'s question `dialog` with `answer`, as a client
    /// that isn't attached does: its agent is up, or it asks nothing.
    pub(crate) fn answer_project_question(
        &self,
        id: &str,
        dialog: &str,
        answer: pi_rpc::UiAnswer,
    ) -> Result<(), String> {
        let mut state = self.state.lock().unwrap();
        let found = state.session(id).ok_or(super::NO_SESSION)?;
        let allows = super::answer_question(found, dialog, answer.clone())?;
        self.projects.answered(id, dialog, &answer);
        let found = state.session(id).ok_or(super::NO_SESSION)?;
        found.note_activity();
        state.touched(id);
        if allows {
            state.persist(&self.saved_path());
        }
        Ok(())
    }

    /// The machines of the host's list, when this server is the host; none
    /// otherwise (`role.rs`).
    pub(crate) fn listed_machines(&self) -> Vec<Value> {
        let role = self.role.lock().unwrap();
        let list = role.list();
        if list.host {
            list.machines.clone()
        } else {
            Vec::new()
        }
    }

    /// `cwd` as a client typed it, when it is a folder here.
    pub(crate) fn project_folder(&self, cwd: &str) -> Result<PathBuf, String> {
        folder(cwd)
    }
}
