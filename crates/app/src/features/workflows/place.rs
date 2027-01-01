//! Where a view's workflow service runs: this computer, or a registered
//! machine. It is fixed when the view is made, every call names it, and
//! nothing falls back to this computer.
use super::WorkflowsView;
use crate::features::remote;
use crate::platform::workflows::{Error, NoTarget, Target};
use gentle_core::remote_machines::SshAddress;
use gentle_core::workflows::literal;
use gpui_kit::{App, AsyncApp, WeakEntity};

#[derive(Clone, Debug)]
pub struct Host {
    /// The machine as the machine list names it (its fingerprint); `None`:
    /// this computer.
    machine: Option<String>,
    target: Result<Target, NoTarget>,
}

impl Host {
    pub fn local() -> Self {
        Self {
            machine: None,
            target: Ok(Target::Local),
        }
    }

    /// The machine listed as `id`, whether or not it can be reached.
    pub fn machine(id: &str) -> Self {
        Self {
            machine: Some(id.to_owned()),
            // Without SSH, its server may still reach its workflows.
            target: Target::server(id).map_or_else(|| Target::machine(id), Ok),
        }
    }

    pub fn machine_id(&self) -> Option<&str> {
        self.machine.as_deref()
    }

    pub(super) fn remote(&self) -> bool {
        self.machine.is_some()
    }

    /// Whether two paths of this host name one folder.
    pub(super) fn same_folder(&self, a: &str, b: &str) -> bool {
        use crate::features::workspaces::root_key;
        match self.remote() {
            true => gentle_core::workflows::bridge::same_remote_folder(a, b),
            false => root_key(a.into()) == root_key(b.into()),
        }
    }

    /// Where a call made now goes; why nowhere, otherwise. A machine removed
    /// from the list is not called again.
    pub(super) fn target(&self, cx: &App) -> Result<Target, Error> {
        if let Some(id) = &self.machine
            && remote::get(cx)
                .is_some_and(|state| !state.machines().iter().any(|m| &m.saved.fingerprint == id))
        {
            return Err(Error::Place(NoTarget::Removed));
        }
        self.target.clone().map_err(Error::Place)
    }

    /// What the machine is called; `None` for this computer.
    pub(super) fn name(&self, cx: &App) -> Option<String> {
        let id = self.machine.as_deref()?;
        let listed = remote::get(cx).and_then(|state| {
            let mut saved = state.machines().iter().map(|m| &m.saved);
            Some(saved.find(|saved| saved.fingerprint == id)?.name.clone())
        });
        // Removed: its address still says which one it was.
        let name = listed.unwrap_or_else(|| {
            SshAddress::parse(id).map_or_else(|_| id.to_owned(), |at| at.host().to_owned())
        });
        Some(literal(&name))
    }
}

/// Where the view behind `this` calls now, for a read made off the thread.
pub(super) fn target(this: &WeakEntity<WorkflowsView>, cx: &mut AsyncApp) -> Result<Target, Error> {
    this.read_with(cx, |view, cx| view.host.target(cx))
        .unwrap_or(Err(Error::Invalid))
}
