//! Where a run stands, for its tab's mark and its alerts.
use super::*;
use gentle_core::notifications::Alert;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Standing {
    /// Nothing to report: idle, paused by the person, or cancelled.
    #[default]
    Quiet,
    Working,
    NeedsYou,
    /// Stopped with a reason.
    Stopped,
    Finished,
}

/// The run started to wait for the person, stopped or finished.
pub struct Happened {
    pub alert: Alert,
    pub finished: bool,
}
impl EventEmitter<Happened> for WorkflowsView {}

/// A run's standing and what tells one such moment from the next.
pub(super) type Moment = (String, Standing, String);

fn moment(s: &Snapshot) -> Moment {
    let reason = s.reason.as_deref().unwrap_or_default();
    let standing = match s.run.status.as_str() {
        "completed" => Standing::Finished,
        "failed" => Standing::Stopped,
        "paused" if !reason.is_empty() && reason != "operator pause" => Standing::Stopped,
        "waiting_approval" if !s.builds_change() => Standing::NeedsYou,
        "running" if s.attempt.is_some() || s.automatic || s.running_agents() > 0 => {
            Standing::Working
        }
        _ => Standing::Quiet,
    };
    // What another question or another stop differs in.
    let what = match standing {
        Standing::NeedsYou => format!("{} {}", s.run.node, s.history.len()),
        Standing::Stopped => reason.to_owned(),
        _ => String::new(),
    };
    (s.id.clone(), standing, what)
}

impl WorkflowsView {
    pub fn standing(&self) -> Standing {
        self.shown_run().map_or(Standing::Quiet, |s| moment(s).1)
    }

    /// Take in the run as it is now. `tell` for what a poll found: never for
    /// the answer to what the person just sent. The first look, also after a
    /// lost connection, only remembers.
    pub(super) fn notice(&mut self, tell: bool, cx: &mut Context<Self>) {
        if self.poll_error.is_some() {
            return;
        }
        let Some(now) = self.shown_run().map(moment) else {
            return;
        };
        let was = self.moment.replace(now.clone());
        if !tell || was.is_none_or(|was| was.0 != now.0 || was == now) {
            return;
        }
        let alert = match now.1 {
            Standing::NeedsYou | Standing::Stopped => Alert::NeedsYou,
            Standing::Finished => Alert::TurnEnded,
            _ => return,
        };
        cx.emit(Happened {
            alert,
            finished: now.1 == Standing::Finished,
        });
    }
}
