//! Quitting (⌘Q / Ctrl+Q, the menu, the window's close button) asks first
//! when it would interrupt work ([`Running`]): agents at work or waiting
//! for an answer, subagents, background jobs, commands running in
//! terminals, unsaved files. An agent at work or waiting in this machine's
//! server keeps running without the app: the question says so, and where
//! to stop it. Otherwise the app quits at once, as before.

use crate::features::terminal::TerminalView;
use gentle_core::quit::Running;

use super::*;
use crate::shared::language;

/// Whether the machine whose key is `machine` is this computer.
fn on_this_computer(machine: &str, cx: &App) -> bool {
    machine == gentle_core::remote_machines::THIS_MACHINE
        || crate::features::remote::is_this_computer(machine, cx)
}

/// Whether a project's thread `session` runs on this computer: at its
/// project's home when the project is this computer's, or at a place here.
fn thread_here(session: &str, cx: &App) -> bool {
    use crate::features::projects;
    let Some((view, thread)) = projects::get(cx).and_then(|p| p.thread(session)) else {
        return true;
    };
    if thread.machine == projects::HOME {
        let machine = projects::get(cx).and_then(|p| p.machine_of(&view.id));
        return machine.is_none_or(|machine| on_this_computer(machine, cx));
    }
    on_this_computer(&thread.machine, cx)
}

/// The question is up: another ⌘Q doesn't stack a second one.
struct Asking(bool);

impl Global for Asking {}

impl Workspace {
    /// What quitting now would interrupt or lose, in every workspace.
    pub(super) fn running_work(&self, cx: &App) -> Running {
        let mut running = Running::default();
        // Sessions counted here, or open on this machine's server.
        let mut open: Vec<String> = Vec::new();
        if self
            .floating_terminal
            .as_ref()
            .is_some_and(|float| float.view.read(cx).running_command())
        {
            running.terminals += 1;
        }
        for (id, pane) in &self.panes {
            if pane
                .item
                .unsaved
                .as_ref()
                .is_some_and(|unsaved| unsaved(cx))
            {
                running.unsaved += 1;
            }
            if let Ok(terminal) = pane.item.view.clone().downcast::<TerminalView>()
                && terminal.read(cx).running_command()
            {
                running.terminals += 1;
            }
            // A canvas's agent floats in it instead of being the pane's.
            let agent = pane.session.clone().or_else(|| {
                self.canvas_view(*id)
                    .and_then(|canvas| canvas.read(cx).agent_session())
            });
            if let Some(agent) = agent {
                let agent = agent.read(cx);
                let busy = agent.needs_you() || agent.in_turn() || agent.is_running_shell();
                // A project's session goes on in its machine's server too.
                let here = gentle_core::remote_machines::THIS_MACHINE;
                let project = (agent.remote_session())
                    .filter(|at| crate::features::projects::keeps_running(&at.session, cx))
                    .map(|at| (at.machine.as_str(), at.session.clone()));
                let served = (agent.served().map(|id| (here, id.to_string()))).or(project);
                if let Some((machine, served)) = served {
                    // It goes on in the server. Another machine's, like its
                    // sessions without a tab, needs no word.
                    if on_this_computer(machine, cx) {
                        running.continuing += usize::from(busy);
                    }
                    if pane.session.is_some() {
                        open.push(served);
                    }
                } else {
                    if busy && let Some(at) = agent.remote_session() {
                        open.push(at.session.clone());
                    }
                    if agent.needs_you() {
                        running.agents_waiting += 1;
                    } else if busy {
                        running.agents_working += 1;
                    }
                    let resources = agent.resources();
                    running.subagents += resources.agents_running;
                    running.jobs += resources.jobs_running;
                }
            }
        }
        // A project's threads at work go on in the server too, tab or not;
        // only this computer's are said.
        running.continuing += crate::features::projects::working_threads(cx)
            .iter()
            .filter(|session| !open.contains(session) && thread_here(session, cx))
            .count();
        running
    }

    /// Quit now, or ask first when that would interrupt work.
    pub fn request_quit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.may_close(window, cx) {
            cx.quit();
        }
    }

    /// The window's close button: whether it may close now (and the app
    /// quit). When work would stop it asks instead, and quits on
    /// "Quit anyway"; when only agents in the server go on, it says so and
    /// quits on "Quit".
    pub fn may_close(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let running = self.running_work(cx);
        let Some(description) = running.warning() else {
            return true;
        };
        let (ok, variant) = if running.interrupts() {
            ("workspace.quit.ok", ButtonVariant::Danger)
        } else {
            ("workspace.quit.ok_continuing", ButtonVariant::Primary)
        };
        let asking = cx.try_global::<Asking>().is_some_and(|asking| asking.0);
        // A question closed by something other than its buttons left the
        // flag set: no dialog up means it isn't asking any more.
        if asking && window.has_active_dialog(cx) {
            return false;
        }
        cx.set_global(Asking(true));
        window.open_alert_dialog(cx, move |alert, _, cx| {
            alert
                .bg(ui::popover_bg())
                .title(language::text(cx, "workspace.quit.title"))
                .description(description.clone())
                .ok_text(language::text(cx, ok))
                .ok_variant(variant)
                .show_cancel(true)
                .on_ok(|_, _, cx| {
                    cx.quit();
                    true
                })
                .on_close(|_, _, cx| cx.set_global(Asking(false)))
        });
        false
    }
}
