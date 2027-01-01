//! The sidebar of a workflow session: its steps, who works, what is asked of
//! the person and what has been produced, from what the service reports. It
//! only reads; the run is answered in the conversation's dock.
use super::session::Target;
use super::view::fill;
use super::*;
use crate::shared::{button::ActionButton, copy, language::text, ui};
use gentle_core::workflows::document::result_name;
use gentle_core::workflows::kinds;
use gentle_core::workflows::{
    Read, field, list, literal, review::comments, sidebar::*, step_words,
};
use gpui_kit::assets::IconName;
use gpui_kit::component::{Icon, Selectable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;

/// One line of a section: a step carries its mark, a result where it is.
pub(super) struct Row {
    pub text: String,
    /// What it copies, where that cuts a commit short.
    written: Option<String>,
    pub mark: Option<Mark>,
    target: Option<Target>,
}

impl From<String> for Row {
    fn from(text: String) -> Self {
        Self {
            text,
            written: None,
            mark: None,
            target: None,
        }
    }
}

pub(super) struct Section {
    /// Its test name.
    pub id: &'static str,
    heading: Option<&'static str>,
    pub rows: Vec<Row>,
}

/// A step's shape and word, so that neither relies on colour.
fn marked(mark: Mark) -> (&'static str, &'static str, &'static str) {
    match mark {
        Mark::Done => ("✓", "done", "workflows.done"),
        Mark::Current => ("●", "current", "workflows.current"),
        Mark::Upcoming => ("○", "upcoming", "workflows.pending"),
        Mark::Skipped => ("–", "skipped", "workflows.stepSkipped"),
    }
}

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

/// The current step's mark takes the colour of the header's state: waiting
/// for the person, or at work.
pub(super) fn current_color(s: &Snapshot) -> Hsla {
    let waits = s.run.status == "paused"
        || s.run.status == "waiting_approval" && !s.builds_change()
        || s.awaits_step();
    if waits { ui::warning() } else { ui::accent() }
}

/// How to read the steps to come, and the other ways out of this one.
fn upcoming(s: &Snapshot, cx: &App) -> Vec<String> {
    let next = s.upcoming();
    if next == Upcoming::default() {
        return vec![];
    }
    let mut lines = vec![text(cx, next.lead)];
    lines.extend(next.routes.into_iter().map(|(on, to)| {
        let answer = route_key(&on).map_or_else(|| literal(&on), |key| text(cx, key));
        let to = to.unwrap_or_else(|| text(cx, "workflows.session.endOfRun"));
        format!("{answer} → {to}")
    }));
    lines.extend(next.notes.into_iter().map(|key| text(cx, key)));
    lines
}

/// `hash` cuts a commit as it is shown, or keeps it whole to be copied.
fn made(made: Made, hash: fn(String) -> String, cx: &App) -> String {
    let one = |key, name: &'static str, value: String| fill(cx, key, &[(name, value)]);
    match made {
        Made::Artifact(name) => result_name(&name),
        Made::Sections(n) => one("workflows.session.sections", "{n}", n.to_string()),
        Made::Approved(phase, at) => fill(
            cx,
            "workflows.session.approvedPhase",
            &[("{phase}", phase), ("{commit}", hash(at))],
        ),
        Made::Change(change, Some(true)) => one("workflows.session.kept", "{change}", change),
        Made::Change(change, Some(false)) => one("workflows.session.notKept", "{change}", change),
        Made::Change(change, None) => change,
        Made::Branch(branch) => one("workflows.session.branch", "{branch}", branch),
        Made::NothingWon => text(cx, "workflows.optNothing"),
        Made::Offered(at) => one("workflows.session.offered", "{commit}", hash(at)),
        Made::Pushed => text(cx, "workflows.pushed"),
        Made::PullRequest(n) => one("workflows.session.pullRequest", "{n}", n.to_string()),
        Made::ReviewPosted => text(cx, "workflows.public"),
        Made::FixRounds(n) => one("workflows.session.fixRounds", "{n}", n.to_string()),
    }
}

impl WorkflowsView {
    /// The card's name of a workflow the app knows, else its own.
    pub(super) fn workflow_name(&self, s: &Snapshot, cx: &App) -> String {
        let path = s.run.template.path_ids();
        let card = self
            .given_name(s)
            .and_then(|name| kinds::named(name, Some(&path)));
        card.map_or_else(|| self.template_name(s, cx), |kind| text(cx, kind.name))
    }

    /// What the template is called: in the run, else in the list.
    fn given_name<'a>(&'a self, s: &'a Snapshot) -> Option<&'a str> {
        let listed = || {
            let page = self.page.as_ref()?;
            let run = page.runs.iter().find(|run| run.id == s.id)?;
            run.template.as_deref()
        };
        s.run.template.name.as_deref().or_else(listed)
    }

    /// The template's own name, else the listed one, else its kind.
    pub(super) fn template_name(&self, s: &Snapshot, cx: &App) -> String {
        let template = &s.run.template;
        self.given_name(s)
            .map(short)
            .or_else(|| template.kind().name_key().map(|key| text(cx, key)))
            .unwrap_or_else(|| text(cx, "workflows.session.title"))
    }

    /// The phase or round, then every step once with its mark.
    fn steps(&self, s: &Snapshot, events: &[Event], cx: &App) -> Vec<Row> {
        let mut rows: Vec<Row> = vec![];
        let count = |value: &Value| value.as_u64().map(|n| n.to_string());
        if !s.ended() {
            let o = &s.optimization;
            if let Some((x, y)) = count(&o["round"]).zip(count(&o["maxRounds"])) {
                rows.push(fill(cx, "workflows.optRound", &[("{x}", x), ("{y}", y)]).into());
            }
            let i = &s.implementation;
            let phases = list(&i["phases"]);
            if let Some(at) = i["phase"].as_u64()
                && (at as usize) < phases.len()
            {
                let position = [
                    ("{x}", (at + 1).to_string()),
                    ("{y}", phases.len().to_string()),
                ];
                let position = fill(cx, "workflows.implPhase", &position);
                let row = match s.phase_title(at as usize) {
                    Some(title) => format!("{position}: {title}"),
                    None => position,
                };
                rows.push(row.into());
            }
        }
        rows.extend(s.steps(events).into_iter().map(|step| Row {
            written: None,
            text: match step.label {
                Label::Key(key) => text(cx, key),
                // With the time it worked, where the run says it.
                Label::Name(name) => {
                    let mut nodes = s.run.template.phases();
                    let node = nodes.find(|node| literal(&node.name()) == name);
                    match node.and_then(|node| self.time_said(s, &node.id, cx)) {
                        Some((time, _)) => format!("{name} · {time}"),
                        None => name,
                    }
                }
            },
            mark: Some(step.mark),
            target: None,
        }));
        rows
    }

    /// Who works on the run, and how it goes on by itself.
    fn happening(&self, s: &Snapshot, cx: &App) -> Vec<Row> {
        let mut lines = self.agents(s, cx);
        if s.pausing {
            lines.push(text(cx, "workflows.pausing"));
        } else if s.automatic && !s.ended() {
            lines.push(text(cx, "workflows.automatic"));
        }
        if self.poll_error.is_some() && !lines.is_empty() {
            lines.insert(0, text(cx, "workflows.session.received"));
        }
        lines.into_iter().map(Row::from).collect()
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
            let node = literal(
                &s.current()
                    .map_or_else(|| step_words(&s.run.node).into(), |n| n.name()),
            );
            agents.push(format!("{} · {node}", text(cx, "workflows.working")));
        }
        agents
    }

    /// Results, each opening its place in the thread, then what was said.
    fn produced(&self, s: &Snapshot, events: &[Event], cx: &App) -> Vec<Row> {
        let now = || Self::anchor_target("now");
        let planning = s.run.template.planning;
        let files = planning.then(|| s.planning_files().unwrap_or_default());
        // Where an entry is read: as itself, in what its step wrote or with
        // the proposal's diagrams. One with nothing to read is left out.
        let read = |name: &str| {
            // An output with nothing in it is not shown, so has no target.
            let own = || self.output_target(s, events, &literal(name));
            let Some(files) = &files else {
                return own();
            };
            match s.planning_read(name, files) {
                Read::Itself => own(),
                Read::File(file) => self.output_target(s, events, &file),
                Read::Diagrams => Some(Self::anchor_target("proposal")),
                Read::Nowhere => None,
            }
        };
        // A step's name stands for its result while it is its only one.
        let artifacts: Vec<_> = s
            .artifacts
            .keys()
            .filter_map(|name| {
                let target = read(name)?;
                let step = target.output().and_then(|output| s.output_step(output));
                let step = step.map(str::to_owned);
                Some((literal(name), target, step))
            })
            .collect();
        let named = |step: &Option<String>| {
            let step = step.as_ref()?;
            let made = artifacts.iter().filter(|a| a.2.as_ref() == Some(step));
            let node = s.run.template.phases().find(|n| n.id == *step)?;
            (made.count() == 1).then(|| literal(&node.name()))
        };
        let mut rows: Vec<Row> = s
            .produced()
            .into_iter()
            .filter_map(|produced| {
                let (name, target) = match &produced {
                    Made::Artifact(name) => {
                        let found = artifacts.iter().find(|a| a.0 == *name)?;
                        (named(&found.2), Some(found.1.clone()))
                    }
                    Made::Sections(_) => (None, Some(Self::anchor_target("proposal"))),
                    // Approved phases are with what came before.
                    Made::Approved(..) if !s.builds_change() => (None, Some(Self::before_target())),
                    _ => (None, Some(now())),
                };
                let short = |commit: String| format!("{commit:.12}");
                let written = match &produced {
                    Made::Approved(..) | Made::Offered(_) => {
                        Some(made(produced.clone(), |commit| commit, cx))
                    }
                    _ => None,
                };
                Some(Row {
                    written,
                    text: name.unwrap_or_else(|| made(produced, short, cx)),
                    mark: None,
                    target,
                })
            })
            .collect();
        let drafts = if self.pr.key.0 == s.id {
            comments(&self.pr.rows, false).len()
        } else {
            0
        };
        if drafts > 0 {
            let n = [("{n}", drafts.to_string())];
            rows.push(Row {
                written: None,
                text: fill(cx, "workflows.session.drafts", &n),
                mark: None,
                target: Some(now()),
            });
        }
        if !s.history.is_empty() {
            let n = [("{n}", s.history.len().to_string())];
            rows.push(Row {
                written: None,
                text: fill(cx, "workflows.session.yourAnswers", &n),
                mark: None,
                target: Some(self.answers_target(s, events)),
            });
        }
        if rows.is_empty() {
            let key = if s.ended() {
                "workflows.session.nothing"
            } else {
                "workflows.session.noArtifacts"
            };
            rows.push(text(cx, key).into());
        }
        rows
    }

    /// The sections that have something to say, in order.
    pub(super) fn sidebar_sections(
        &self,
        s: &Snapshot,
        events: &[Event],
        cx: &App,
    ) -> Vec<Section> {
        let lines = |lines: Vec<String>| lines.into_iter().map(Row::from).collect();
        let section = |id, heading, rows| Section { id, heading, rows };
        let sections = [
            section(
                "session-where",
                Some("workflows.session.steps"),
                self.steps(s, events, cx),
            ),
            section("session-next", None, lines(upcoming(s, cx))),
            section(
                "session-happening",
                Some("workflows.session.now"),
                self.happening(s, cx),
            ),
            section(
                "session-pending",
                Some("workflows.session.fromYou"),
                // One line: the dock beside it says how to answer.
                lines(s.awaited().into_iter().map(|key| text(cx, key)).collect()),
            ),
            section(
                "session-produced",
                Some("workflows.session.results"),
                self.produced(s, events, cx),
            ),
        ];
        sections
            .into_iter()
            .filter(|section| !section.rows.is_empty())
            .collect()
    }

    /// A step with its mark, a result to open, or a plain line.
    fn sidebar_row(
        &self,
        (n, open): (usize, usize),
        current: Hsla,
        row: Row,
        (id, whole): (String, copy::Source),
        cx: &Context<Self>,
    ) -> AnyElement {
        let written = row.written.unwrap_or_else(|| row.text.clone());
        let words = copy::text(id, row.text.clone())
            .copies(copy::of(written))
            .all(Some(whole));
        if let Some(mark) = row.mark {
            let (glyph, word, key) = marked(mark);
            let (color, bold) = match mark {
                Mark::Done => (ui::success(), false),
                Mark::Current => (current, true),
                _ => (ui::muted(), false),
            };
            let said = format!("{} · {}", row.text, text(cx, key));
            return h_flex()
                .id(("session-step", n))
                .debug_selector(move || format!("session-step-{n}-{word}"))
                .aria_label(said)
                .items_start()
                .gap_2()
                .min_w_0()
                .child(div().flex_none().w(rems(1.)).text_color(color).child(glyph))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .when(bold, |d| d.font_weight(FontWeight::SEMIBOLD))
                        .when(!bold && mark != Mark::Done, |d| d.text_color(ui::muted()))
                        .child(words),
                )
                .into_any_element();
        }
        let Some(target) = row.target else {
            return div().min_w_0().child(words).into_any_element();
        };
        let part = move |part: &'static str| move || format!("session-open-{open}-{part}");
        ui::tab_stop(h_flex().id(("session-open", open)))
            .debug_selector(move || format!("session-open-{open}"))
            .role(Role::Button)
            .aria_label(row.text.clone())
            // The hover reaches past the text, which lines up with the rest.
            .mx(rems(-9. / 16.))
            .px_2()
            .gap_2()
            .items_start()
            .rounded_md()
            .border_1()
            .border_color(transparent_black())
            .cursor_pointer()
            .hover(|s| s.bg(ui::surface_hover()))
            .child(
                div()
                    .debug_selector(part("text"))
                    .flex_1()
                    .min_w_0()
                    .child(words.pressed()),
            )
            .child(
                div()
                    .debug_selector(part("affordance"))
                    .flex_none()
                    .text_color(ui::muted())
                    .child(
                        copy::text(
                            format!("session-open-{open}-word"),
                            text(cx, "workflows.session.open"),
                        )
                        .pressed(),
                    ),
            )
            .on_click(cx.listener(move |view, _, _, cx| {
                view.show_result(&target);
                cx.notify();
            }))
            .test_support()
            .into_any_element()
    }

    /// Opens and closes the sidebar, at any width.
    pub(super) fn sidebar_toggle(&self, shown: bool, cx: &Context<Self>) -> ActionButton {
        ui::tab_stop(ActionButton::new("session-progress-toggle").copyable())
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
        let (mut steps, mut results) = (0, 0);
        let current = current_color(s);
        let sections: Vec<_> = self
            .sidebar_sections(s, events, cx)
            .into_iter()
            .map(|section| {
                let Section { id, heading, rows } = section;
                // Copy all takes the section.
                let whole: Vec<_> = rows
                    .iter()
                    .map(|row| row.written.as_deref().unwrap_or(&row.text))
                    .collect();
                let whole = copy::of(whole.join("\n"));
                let rows: Vec<_> = rows
                    .into_iter()
                    .enumerate()
                    .map(|(at, row)| {
                        let (n, open) = (steps, results);
                        steps += usize::from(row.mark.is_some());
                        results += usize::from(row.target.is_some());
                        let words = (format!("{id}-{at}"), whole.clone());
                        self.sidebar_row((n, open), current, row, words, cx)
                    })
                    .collect();
                v_flex()
                    .flex_none()
                    .min_w_0()
                    .gap_1()
                    .debug_selector(move || id.into())
                    .children(
                        heading.map(|key| copy::label(format!("{id}-heading"), text(cx, key))),
                    )
                    .children(rows)
            })
            .collect();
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
            .children(sections)
            .child(self.about_section(s, events, cx));
        v_flex()
            .min_w_0()
            .relative()
            .debug_selector(|| "session-rail".into())
            .child(panel)
            .child(
                div()
                    .absolute()
                    .inset_0()
                    .child(ui::scrollbar(&self.sidebar.scroll)),
            )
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
