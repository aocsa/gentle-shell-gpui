//! The sidebar of a workflow session: five questions about its run, and its
//! cost, answered from what the service reports. It only reads; the run is
//! answered in the conversation.
use super::view::{drives_itself, fill};
use super::*;
use crate::shared::{button::ActionButton, language::text, ui};
use gentle_core::workflows::{field, list, literal, review::comments, sidebar::*};
use gpui_kit::assets::IconName;
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::{Icon, Selectable as _, v_flex};
use gpui_kit::prelude::FluentBuilder as _;

/// The sections, and the question each one answers.
const HEADINGS: [&str; 6] = [
    "workflows.session.where",
    "workflows.session.happening",
    "workflows.session.expected",
    "workflows.session.produced",
    "workflows.session.next",
    "workflows.session.cost",
];

/// What polls, resizes and zoom leave as the person set it.
pub(super) struct Sidebar {
    /// What the person chose. Until then it is open where it fits beside the
    /// conversation, and closed where it would take its room.
    choice: Option<bool>,
    toggle: FocusHandle,
    panel: FocusHandle,
    scroll: ScrollHandle,
}

impl Sidebar {
    pub fn new(cx: &mut Context<WorkflowsView>) -> Self {
        let stop = || cx.focus_handle().tab_index(0).tab_stop(true);
        Self {
            choice: None,
            toggle: stop(),
            panel: stop(),
            scroll: ScrollHandle::new(),
        }
    }

    /// Whether to draw the panel. One that held the focus and is not drawn any
    /// more leaves it on its toggle.
    pub fn follow(&self, wide: bool, window: &mut Window, cx: &mut App) -> bool {
        let shown = self.choice.unwrap_or(wide);
        if !shown && self.panel.is_focused(window) {
            self.toggle.focus(window, cx);
        }
        shown
    }
}

/// One line of a longer text of the service.
fn short(said: &str) -> String {
    let line = said.lines().next().unwrap_or_default();
    match line.char_indices().nth(160) {
        Some((at, _)) => format!("{}…", literal(&line[..at])),
        None => literal(line),
    }
}

/// What the person is asked, and how to answer it in the conversation.
fn expected(s: &Snapshot, cx: &App) -> Vec<String> {
    let mut lines: Vec<String> = s.expected().into_iter().map(|k| text(cx, k)).collect();
    if s.ended() || s.builds_change() {
        return lines;
    }
    if s.run.status == "waiting_approval" {
        if !s.questions.is_empty() {
            let n = [("{n}", s.questions.len().to_string())];
            lines.push(fill(cx, "workflows.session.questions", &n));
        }
        if let Some(question) = s.question().or_else(|| s.opt_question()) {
            lines.push(short(&question.reason));
        }
        let choices: Vec<String> = s
            .actions()
            .into_iter()
            .filter_map(route_key)
            .map(|key| text(cx, key))
            .collect();
        if !choices.is_empty() {
            let choices = [("{list}", choices.join(", "))];
            lines.push(fill(cx, "workflows.session.choices", &choices));
        }
    } else if s.run.status == "paused"
        && let Some(reason) = &s.reason
    {
        let stopped = text(cx, "workflows.stopped");
        lines.push(format!("{stopped}: {}", short(reason)));
    }
    lines
}

/// The steps that may follow, never as a promise.
fn upcoming(s: &Snapshot, cx: &App) -> Vec<String> {
    let next = s.upcoming();
    let mut lines = vec![text(cx, next.lead)];
    lines.extend(next.steps.into_iter().enumerate().map(|(i, step)| {
        let step = match step {
            Label::Key(key) => text(cx, key),
            Label::Name(name) => name,
        };
        format!("{}. {step}", i + 1)
    }));
    lines.extend(next.routes.into_iter().map(|(on, to)| {
        let answer = route_key(&on).map_or_else(|| literal(&on), |key| text(cx, key));
        let to = to.unwrap_or_else(|| text(cx, "workflows.session.endOfRun"));
        format!("{answer} → {to}")
    }));
    lines.extend(next.notes.into_iter().map(|key| text(cx, key)));
    lines
}

fn made(made: Made, cx: &App) -> String {
    let one = |key, name: &'static str, value: String| fill(cx, key, &[(name, value)]);
    let commit = |commit: String| format!("{commit:.12}");
    match made {
        Made::Artifact(name) => name,
        Made::Sections(n) => one("workflows.session.sections", "{n}", n.to_string()),
        Made::Approved(phase, at) => fill(
            cx,
            "workflows.session.approvedPhase",
            &[("{phase}", phase), ("{commit}", commit(at))],
        ),
        Made::Change(change, Some(true)) => one("workflows.session.kept", "{change}", change),
        Made::Change(change, Some(false)) => one("workflows.session.notKept", "{change}", change),
        Made::Change(change, None) => change,
        Made::Branch(branch) => one("workflows.session.branch", "{branch}", branch),
        Made::NothingWon => text(cx, "workflows.optNothing"),
        Made::Offered(at) => one("workflows.session.offered", "{commit}", commit(at)),
        Made::Pushed => text(cx, "workflows.pushed"),
        Made::PullRequest(n) => one("workflows.session.pullRequest", "{n}", n.to_string()),
        Made::ReviewPosted => text(cx, "workflows.public"),
        Made::FixRounds(n) => one("workflows.session.fixRounds", "{n}", n.to_string()),
    }
}

impl WorkflowsView {
    /// The workflow's name and where the run is in it.
    fn whereabouts(&self, s: &Snapshot, cx: &App) -> Vec<String> {
        let template = &s.run.template;
        let listed = self.page.as_ref().and_then(|page| {
            let run = page.runs.iter().find(|run| run.id == s.id)?;
            run.template.as_deref()
        });
        let name = template
            .name
            .as_deref()
            .or(listed)
            .map(short)
            .or_else(|| template.kind().name_key().map(|key| text(cx, key)))
            .unwrap_or_else(|| text(cx, "workflows.session.title"));
        let mut lines = vec![name];
        if s.ended() {
            return lines;
        }
        let stage = |sent: &str, key: Option<&'static str>| {
            let stage = key.map_or_else(|| literal(sent), |key| text(cx, key));
            format!("{}: {stage}", text(cx, "workflows.implStage"))
        };
        let count = |value: &Value| value.as_u64().map(|n| n.to_string());
        if !s.optimization.is_null() {
            let o = &s.optimization;
            let sent = field(o, "stage");
            lines.push(stage(sent, optimization_stage(sent)));
            if let Some((x, y)) = count(&o["round"]).zip(count(&o["maxRounds"])) {
                lines.push(fill(cx, "workflows.optRound", &[("{x}", x), ("{y}", y)]));
            }
        } else if !s.implementation.is_null() {
            let i = &s.implementation;
            let phases = list(&i["phases"]);
            if let Some(at) = i["phase"].as_u64()
                && let Some(phase) = phases.get(at as usize)
            {
                let position = [
                    ("{x}", (at + 1).to_string()),
                    ("{y}", phases.len().to_string()),
                ];
                let position = fill(cx, "workflows.implPhase", &position);
                lines.push(format!("{position}: {}", literal(field(phase, "title"))));
            }
            let sent = field(i, "stage");
            lines.push(stage(sent, implementation_stage(sent)));
        } else {
            let step = s.current().map_or(s.run.node.as_str(), |n| n.name());
            let step = [("{step}", literal(step))];
            lines.push(fill(cx, "workflows.session.step", &step));
        }
        lines
    }

    /// The run's state in words, and who works on it.
    fn happening(&self, s: &Snapshot, cx: &App) -> Vec<String> {
        let key = match s.run.status.as_str() {
            "cancelled" if self.optimization.dropped(&s.id) => Some("workflows.dropped"),
            // Its optimization answers it.
            "waiting_approval" if s.builds_change() => Some("workflows.running"),
            "waiting_approval" => Some("workflows.session.waiting"),
            "running" => Some("workflows.running"),
            "paused" => Some("workflows.paused"),
            "completed" => Some("workflows.completed"),
            "cancelled" => Some("workflows.cancelled"),
            "failed" => Some("workflows.failed"),
            _ => None,
        };
        let mut lines = vec![key.map_or_else(|| literal(&s.run.status), |k| text(cx, k))];
        if s.pausing {
            lines.push(text(cx, "workflows.pausing"));
        } else if s.automatic && !s.ended() {
            lines.push(text(cx, "workflows.automatic"));
        }
        let agents = text(cx, "workflows.session.agents");
        lines.push(format!("{agents}: {}", self.agents(s, cx).join(", ")));
        lines
    }

    /// Who works on the run now, as far as the service says.
    pub(super) fn agents(&self, s: &Snapshot, cx: &App) -> Vec<String> {
        let mut agents: Vec<String> = s
            .fanouts
            .values()
            .flat_map(|group| list(&group["items"]))
            .filter(|job| field(job, "status") == "running")
            .map(|job| literal(field(job, "name")))
            .collect();
        let building = s.running_agents();
        if building > 0 {
            let n = [("{n}", building.to_string())];
            agents.push(fill(cx, "workflows.implRunning", &n));
        }
        if agents.is_empty() && s.attempt.is_some() {
            let node = literal(s.current().map_or(s.run.node.as_str(), |n| n.name()));
            agents.push(format!("{} · {node}", text(cx, "workflows.working")));
        }
        if agents.is_empty() {
            // An optimization's agents work in its change runs, which its
            // own state does not name.
            let unseen = !s.optimization.is_null() && s.run.status == "running";
            agents.push(text(
                cx,
                if unseen {
                    "workflows.session.unreported"
                } else {
                    "workflows.session.noAgents"
                },
            ));
        }
        agents
    }

    fn produced(&self, s: &Snapshot, cx: &App) -> Vec<String> {
        let mut lines: Vec<String> = s.produced().into_iter().map(|m| made(m, cx)).collect();
        let drafts = if self.pr.key.0 == s.id {
            comments(&self.pr.rows, false).len()
        } else {
            0
        };
        if drafts > 0 {
            let n = [("{n}", drafts.to_string())];
            lines.push(fill(cx, "workflows.session.drafts", &n));
        }
        if lines.is_empty() {
            lines.push(text(
                cx,
                if s.ended() {
                    "workflows.session.nothing"
                } else {
                    "workflows.session.noArtifacts"
                },
            ));
        }
        lines
    }

    /// The service reports no cost; agent turns only where it counts them.
    fn cost(&self, s: &Snapshot, cx: &App) -> Vec<String> {
        let service = self.page.as_ref().map(|p| &p.service);
        let turns = service.and_then(|service| {
            if !s.optimization.is_null() {
                service.agent_turns
            } else {
                service
                    .turns
                    .as_ref()
                    .filter(|turns| turns.id == s.id)
                    .map(|turns| turns.count)
            }
        });
        let mut cost = vec![text(cx, "workflows.session.unreported")];
        if let Some(turns) = turns {
            let n = [("{n}", turns.to_string())];
            cost.push(fill(cx, "workflows.session.turns", &n));
        }
        cost
    }

    /// Each section's test name and lines, in the order of `HEADINGS`.
    pub(super) fn sidebar_facts(&self, s: &Snapshot, cx: &App) -> [(&'static str, Vec<String>); 6] {
        [
            ("session-where", self.whereabouts(s, cx)),
            ("session-happening", self.happening(s, cx)),
            ("session-pending", expected(s, cx)),
            ("session-produced", self.produced(s, cx)),
            ("session-next", upcoming(s, cx)),
            ("session-cost", self.cost(s, cx)),
        ]
    }

    /// Opens and closes the sidebar, at any width.
    pub(super) fn sidebar_toggle(&self, shown: bool, cx: &Context<Self>) -> ActionButton {
        ui::tab_stop(ActionButton::new("session-progress-toggle"))
            .track_focus(&self.sidebar.toggle)
            .small()
            .ghost()
            .open(shown)
            .debug_selector(|| "session-progress-toggle".into())
            .label(text(cx, "workflows.session.progress"))
            .icon(Icon::new(if shown {
                IconName::ChevronDown
            } else {
                IconName::ChevronRight
            }))
            .on_click(cx.listener(move |view, _, _, cx| {
                view.sidebar.choice = Some(!shown);
                cx.notify();
            }))
    }

    /// The panel: a Tab stop that the arrows scroll and Escape closes.
    pub(super) fn sidebar(&self, s: &Snapshot, events: &[Event], cx: &Context<Self>) -> Div {
        let sections =
            self.sidebar_facts(s, cx)
                .into_iter()
                .zip(HEADINGS)
                .map(|((id, lines), heading)| {
                    v_flex()
                        .flex_none()
                        .min_w_0()
                        .gap_1()
                        .debug_selector(move || id.into())
                        .child(ui::section_label(text(cx, heading)))
                        .children(lines.into_iter().map(|line| div().min_w_0().child(line)))
                        .when(id == "session-where" && !drives_itself(s), |section| {
                            section.child(self.progress(s, events, cx))
                        })
                });
        let panel = ui::tab_stop(v_flex().id("session-rail-scroll"))
            .track_focus(&self.sidebar.panel)
            .role(Role::Group)
            .aria_label(text(cx, "workflows.session.sidebar"))
            .track_scroll(&self.sidebar.scroll)
            .overflow_y_scroll()
            .size_full()
            .min_h_0()
            .border_1()
            .border_color(transparent_black())
            .gap_3()
            .p_3()
            .text_xs()
            .text_color(ui::fg())
            .on_key_down(cx.listener(Self::sidebar_key))
            .children(sections);
        v_flex()
            .min_w_0()
            .relative()
            .debug_selector(|| "session-rail".into())
            .child(panel)
            .vertical_scrollbar(&self.sidebar.scroll)
    }

    fn sidebar_key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if event.keystroke.modifiers.modified() {
            return;
        }
        let key = event.keystroke.key.as_str();
        if key == "escape" {
            self.sidebar.choice = Some(false);
            self.sidebar.toggle.focus(window, cx);
        } else {
            let scroll = &self.sidebar.scroll;
            let line = window.rem_size() * 2.;
            let page = scroll.bounds().size.height - line;
            let (offset, end) = (scroll.offset(), scroll.max_offset().y);
            let read = -offset.y;
            let to = match key {
                "up" => read - line,
                "down" => read + line,
                "pageup" => read - page,
                "pagedown" => read + page,
                "home" => px(0.),
                "end" => end,
                _ => return,
            };
            scroll.set_offset(point(offset.x, -to.max(px(0.)).min(end)));
        }
        cx.stop_propagation();
        cx.notify();
    }
}

#[cfg(test)]
#[path = "sidebar_tests.rs"]
mod tests;
