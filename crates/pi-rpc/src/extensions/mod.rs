//! What the server gives each Gentle Shell session it starts: `run_agent`, for
//! agents of other providers (`run-agent.mjs`, whose engine is `agent-rpc
//! gentle-shell`), and what the session then says of them; and to a session
//! of a project, what its agent needs of it (`projects.mjs`, whose engine is
//! the server's `projects`; contract in `docs/projects.md`).

use std::io;
use std::path::Path;
use std::sync::Mutex;

use gentle_core::activity::{self, Activity};

use crate::desktop_rpc::{DesktopAgent, DesktopRecord, decode_payload};
use crate::{LaunchSpec, UiMethod};

const RUN_AGENT: &str = include_str!("run-agent.mjs");
const PROJECTS: &str = include_str!("projects.mjs");

/// The title of the dialog that carries a call of the Projects extension to
/// the engine. It is the server's alone: no tap hears it ([`is_project_call`]).
pub const PROJECT_CALL: &str = "gentle-projects:call";
/// The prompt, with a delivery's JSON after it, that gives a project's agent a
/// task or a report.
pub const PROJECT_DELIVER: &str = "/gentle-projects:deliver";
/// The custom type of a delivery in the conversation, with its id in `details`.
pub const PROJECT_DELIVERY: &str = "gentle-projects";
/// The custom type of news, which only the model reads.
pub const PROJECT_NEWS: &str = "gentle-projects.news";
/// The entry after which the project's section was written anew.
pub const PROJECT_BEGUN: &str = "gentle-projects.begun";
/// Set to `1` in the environment of a session of a project.
pub const PROJECT_ENV: &str = "GENTLE_PROJECT";

/// Whether `method` is a call of the Projects extension to the engine.
pub fn is_project_call(method: &UiMethod) -> bool {
    matches!(method, UiMethod::Input { title, .. } if title == PROJECT_CALL)
}

/// Makes `spec`, a Gentle Shell session of a project, load the Projects
/// extension, kept in `state`, with [`PROJECT_ENV`] set.
pub fn give_projects(spec: &mut LaunchSpec, state: &Path) -> io::Result<()> {
    let file = state.join("extensions").join("projects.mjs");
    write_if_changed(&file, PROJECTS)?;
    spec.args.push("--extension".into());
    spec.args.push(file.to_string_lossy().into_owned());
    spec.env.push((PROJECT_ENV.into(), "1".into()));
    Ok(())
}

/// The widget with the agents `run_agent` started. It isn't Gentle Shell's own,
/// which has its whole list each time: whoever shows them joins both.
pub const RUN_AGENTS_WIDGET: &str = "gentle-run-agents";
/// The prompt that stops the one whose id follows it.
pub const STOP_RUN_AGENT: &str = "/gentle-run-agents:stop";
/// The prompt that reads the session's `models.json` again, with an id after it.
/// Only while the session does nothing, and its turns and compactions wait for
/// the end.
pub const RELOAD_MODELS: &str = "/gentle-run-agents:reload-models";
/// The widget that answers it, in two lines: the id, and `reloaded`, `failed` or
/// `busy`. The extension clears it right after.
pub const MODELS_RELOAD_WIDGET: &str = "gentle-run-agents:models";
/// The widget, with its id after it, that marks the dialog written right before
/// as a question of an agent. Cleared, nobody waits for its answer any more: Pi
/// writes nothing for it, and only this side knows the dialog's id.
pub(crate) const QUESTION_MARK: &str = "gentle-run-agents:question:";

/// The agents `run_agent` started in a session, those that ended too.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct RunAgents {
    pub agents: Vec<DesktopAgent>,
    /// Their times, labels and threads.
    pub activity: Activity,
}

impl RunAgents {
    /// What `request` says of them, when it is their widget; none once it is
    /// cleared. `None` for any other, and for one that can't be read.
    pub fn told(request: &UiMethod) -> Option<Self> {
        match request {
            UiMethod::SetWidget { key, lines, .. } if key == RUN_AGENTS_WIDGET => {
                Self::parse(lines.as_deref().unwrap_or_default())
            }
            _ => None,
        }
    }

    /// [`Self::told`], from the widget's lines.
    pub fn parse(lines: &[String]) -> Option<Self> {
        let [activity, update] = lines else {
            return lines.is_empty().then(Self::default);
        };
        let Ok(DesktopRecord::Event(update)) = decode_payload(update) else {
            return None;
        };
        Some(Self {
            agents: update.agents_update().ok()?.agents,
            activity: activity::parse(std::slice::from_ref(activity))?,
        })
    }

    pub fn has(&self, id: &str) -> bool {
        self.agents.iter().any(|agent| agent.id == id)
    }

    /// The thread, times and label of the one `id`.
    pub fn live(&self, id: &str) -> Option<&activity::AgentTask> {
        let mut tasks = self.activity.tasks.iter();
        tasks.find(|task| task.summary.id == id)
    }
}

/// Makes `spec`, a Gentle Shell session on this computer, load the extension,
/// kept in `state`. Its engine is `program`, with the folders that the Claude
/// and Antigravity sessions of the same server have: beside `sessions` are the
/// locks that let only one agent write in a folder.
pub fn give_run_agent(
    spec: &mut LaunchSpec,
    state: &Path,
    program: &Path,
    sessions: &Path,
    harness: &Path,
) -> io::Result<()> {
    let file = state.join("extensions").join("run-agent.mjs");
    write_if_changed(&file, RUN_AGENT)?;
    spec.args.push("--extension".into());
    spec.args.push(file.to_string_lossy().into_owned());
    for (name, path) in [
        ("GENTLE_SHELL_AGENTS_PROGRAM", program),
        ("GENTLE_SHELL_AGENTS_SESSIONS", sessions),
        ("GENTLE_SHELL_AGENTS_HARNESS", harness),
    ] {
        spec.env.push((name.into(), path.into()));
    }
    Ok(())
}

/// Sessions can start at once: none reads it half written.
fn write_if_changed(file: &Path, content: &str) -> io::Result<()> {
    static WRITING: Mutex<()> = Mutex::new(());
    let _writing = WRITING.lock().unwrap_or_else(|error| error.into_inner());
    if std::fs::read(file).is_ok_and(|text| text == content.as_bytes()) {
        return Ok(());
    }
    std::fs::create_dir_all(file.parent().unwrap_or(file))?;
    std::fs::write(file, content)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Value, json};

    fn widget(key: &str, lines: Option<Vec<String>>) -> UiMethod {
        UiMethod::SetWidget {
            key: key.into(),
            lines,
            placement: None,
        }
    }

    fn lines() -> Vec<String> {
        let task = json!({"summary": {"id": "agent-1", "agent": "reviewer", "status": "running"}});
        let agent = json!({"id": "agent-1", "agent": "reviewer", "status": "running",
            "lastStep": "running", "usage": {"total": 5, "cost": 0}});
        let activity = json!({"schema": activity::SCHEMA, "tasks": [task]});
        let update = json!({"schema": crate::desktop_rpc::SCHEMA, "kind": "event", "seq": 1,
            "event": "agents_update", "data": {"agents": [agent]}});
        [activity, update].iter().map(Value::to_string).collect()
    }

    #[test]
    fn a_session_says_its_agents_in_a_widget_of_their_own() {
        let told = RunAgents::told(&widget(RUN_AGENTS_WIDGET, Some(lines()))).unwrap();
        assert_eq!(told.agents[0].usage.total, 5);
        assert_eq!(told.live("agent-1").unwrap().summary.agent, "reviewer");
        assert!(told.has("agent-1") && !told.has("agent-2"));
        let cleared = RunAgents::told(&widget(RUN_AGENTS_WIDGET, None));
        assert_eq!(cleared, Some(RunAgents::default()));
        for (key, lines) in [
            ("gentle-agents", lines()),
            (RUN_AGENTS_WIDGET, lines()[..1].to_vec()),
            (RUN_AGENTS_WIDGET, vec!["{".into(), "{".into()]),
        ] {
            assert_eq!(RunAgents::told(&widget(key, Some(lines))), None);
        }
    }

    /// Its other names are what the two sides know each other by.
    #[test]
    fn the_extension_has_the_names_used_here() {
        for name in [
            RUN_AGENTS_WIDGET,
            STOP_RUN_AGENT.trim_start_matches('/'),
            RELOAD_MODELS.trim_start_matches('/'),
            MODELS_RELOAD_WIDGET,
            QUESTION_MARK,
            "GENTLE_SHELL_AGENTS_PROGRAM",
            "GENTLE_SHELL_AGENTS_SESSIONS",
            "GENTLE_SHELL_AGENTS_HARNESS",
        ] {
            assert!(RUN_AGENT.contains(name), "{name}");
        }
    }

    /// The names the engine and the Projects extension know each other by.
    #[test]
    fn the_projects_extension_has_the_names_used_here() {
        for name in [
            PROJECT_CALL,
            PROJECT_DELIVER.trim_start_matches('/'),
            PROJECT_DELIVERY,
            PROJECT_NEWS,
            PROJECT_BEGUN,
            PROJECT_ENV,
        ] {
            assert!(PROJECTS.contains(name), "{name}");
        }
        let call = UiMethod::Input {
            title: PROJECT_CALL.into(),
            placeholder: None,
        };
        assert!(is_project_call(&call));
        let other = UiMethod::Input {
            title: "Name?".into(),
            placeholder: None,
        };
        assert!(!is_project_call(&other));
    }

    /// A project's session loads the extension, written once, with its
    /// variable set.
    #[test]
    fn a_project_session_loads_the_extension() {
        let state = std::env::temp_dir().join(format!("pi-rpc-projects-{}", std::process::id()));
        let mut spec = LaunchSpec {
            program: "gentle-shell".into(),
            args: Vec::new(),
            cwd: state.clone(),
            env: Vec::new(),
            launcher: "gentle-shell".into(),
            bundled: None,
        };
        give_projects(&mut spec, &state).unwrap();
        let file = state.join("extensions").join("projects.mjs");
        assert_eq!(
            spec.args,
            ["--extension".to_string(), file.display().to_string()]
        );
        assert_eq!(spec.env, [(PROJECT_ENV.to_string(), "1".into())]);
        assert_eq!(std::fs::read_to_string(&file).unwrap(), PROJECTS);
        let _ = std::fs::remove_dir_all(&state);
    }
}
