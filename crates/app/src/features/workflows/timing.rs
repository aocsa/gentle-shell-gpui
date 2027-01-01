//! How long steps worked, as the run's page says it.
use super::*;
use crate::shared::{copy, ui};

impl WorkflowsView {
    /// The time of `node`, and whether it still counts: a step at work goes
    /// on from when its run was read, by this computer's own clock only.
    pub(super) fn time_said(&self, s: &Snapshot, node: &str, cx: &App) -> Option<(String, bool)> {
        let (mut ms, running) = s.worked(node)?;
        let live = running && self.poll_error.is_none();
        if let Some(read) = self.read_at.filter(|_| live) {
            let since = cx
                .background_executor()
                .now()
                .saturating_duration_since(read);
            ms += since.as_millis() as u64;
        }
        // Whole seconds, as it ticks once a second.
        Some((ui::format_duration(ms / 1000 * 1000), live))
    }

    /// The same as a text of its own, which keeps itself current.
    pub(super) fn step_time(&self, s: &Snapshot, node: &str, cx: &App) -> Option<Div> {
        let (said, live) = self.time_said(s, node, cx)?;
        let selector = format!("step-time-{node}");
        let words = copy::text(selector.clone(), said);
        let time = div()
            .debug_selector(move || selector)
            .text_xs()
            .text_color(ui::muted())
            .child(words);
        Some(match live {
            true => time.child(ui::each_second()),
            false => time,
        })
    }
}
