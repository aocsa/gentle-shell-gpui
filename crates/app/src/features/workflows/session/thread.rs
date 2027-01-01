//! The thread of a session: what came before the current step folds to one
//! line, the current step stays open, and a result opens its output here.
//! Nothing is sent from here but what the current step's own forms send.
use super::super::view::{drives_itself, fill};
use super::document::Look;
use super::option::cited;
use super::*;
use crate::shared::{copy, language::text, ui};
use gentle_core::workflows::document::{repeats, result_name};
use gentle_core::workflows::{Node, field, list, literal};
use gpui_kit::assets::IconName;
use gpui_kit::component::Icon;
use gpui_kit::prelude::FluentBuilder as _;
use std::collections::BTreeSet;

/// The widest a line of the thread and the dock gets, in rems.
pub(super) const READABLE_REMS: f32 = 48.;

#[derive(Default)]
pub(super) struct Thread {
    /// Folds the person turned from how they start.
    turned: BTreeSet<String>,
    /// The anchor to scroll to when it is next drawn.
    jump: Option<String>,
}

/// Where a result is in the thread.
#[derive(Clone)]
pub(in crate::features::workflows) struct Target {
    anchor: String,
    /// The folds that hold it, outermost first, and whether each starts open.
    folds: Vec<(String, bool)>,
}

impl Target {
    /// The output it opens, when it opens one.
    pub(in crate::features::workflows) fn output(&self) -> Option<&str> {
        self.anchor.strip_prefix("output:")
    }
}

impl Thread {
    pub fn show_current(&mut self) {
        self.jump = Some("current".into());
    }

    pub fn open(&self, fold: &str, start: bool) -> bool {
        self.turned.contains(fold) != start
    }

    pub fn toggle(&mut self, fold: &str) {
        if !self.turned.remove(fold) {
            self.turned.insert(fold.to_owned());
        }
    }
}

/// A finished step, with what the run says it made.
pub(super) struct Finished<'a> {
    node: &'a Node,
    outputs: Vec<&'a str>,
    jobs: usize,
}

/// Where each output of a run goes.
pub(super) struct Layout<'a> {
    finished: Vec<Finished<'a>>,
    /// The outputs that lead: the current step's, those under its review, or
    /// an ended run's final ones.
    current: Vec<&'a str>,
    /// Outputs the run ties to no finished step.
    rest: Vec<&'a str>,
    /// The step an ended run's final outputs came from, when they lead.
    last: Option<&'a Node>,
    /// Under the result of an ended run of agent steps, each folded: what
    /// else it made, what was said of the result first.
    after: Vec<&'a str>,
}

/// Whether the goal is one line, which the pane's title then already says.
fn titled(s: &Snapshot) -> bool {
    !s.run.goal.trim().contains('\n')
}

/// A benchmark run whose baseline is measured: it comes before what follows.
pub(in crate::features::workflows) fn baselined(s: &Snapshot) -> bool {
    !list(&s.optimization["baseline"]["units"]).is_empty()
        && field(&s.optimization, "stage") != "baseline"
}

/// The phases approved before now and, once all are merged, this one's tasks.
/// A run another run drives shows them where it is.
fn behind(s: &Snapshot) -> (&[Value], &[Value]) {
    if s.implementation.is_null() || s.builds_change() {
        return (&[], &[]);
    }
    // Where the run's page says what was built, its tasks are there.
    let tasks = match s.shows_work() {
        true => &[],
        false => s.merged_tasks(),
    };
    (s.moved_approvals(), tasks)
}

/// An entry of a Planning run shown beside the files it saves, so that the
/// sidebar can open it.
fn entry(s: &Snapshot, output: &str) -> bool {
    s.run.template.planning && s.artifacts.contains_key(output)
}

/// Whether the current step shows what is decided, or an ended run its result.
/// What no step made then goes with what came before, closed.
fn tucked(s: &Snapshot, layout: &Layout) -> bool {
    let decides = s.run.status == "waiting_approval"
        && s.current().is_some_and(|node| {
            // What is published is decided on its own card.
            node.r#type == "approval" && node.input.is_some() && !node.next.contains_key("publish")
        });
    let shown = !layout.current.is_empty() || s.run.template.planning && !s.sections().is_empty();
    !layout.rest.is_empty() && !drives_itself(s) && (decides || s.ended()) && shown
}

/// Whether the results without a step start open: when they are all there is to
/// look at, at the end of a run or at a gate that names none of them.
fn rest_open(s: &Snapshot, layout: &Layout) -> bool {
    layout.rest.iter().any(|output| !entry(s, output))
        && (s.ended()
            || !drives_itself(s) && s.run.status == "waiting_approval" && layout.current.is_empty())
}

fn first<'a>(outputs: &[&'a str], is: impl Fn(&str) -> bool) -> Option<&'a str> {
    outputs.iter().copied().find(|output| is(output))
}

fn counted(cx: &App, n: usize, one: &'static str, many: &'static str) -> Option<String> {
    let key = if n == 1 { one } else { many };
    (n > 0).then(|| fill(cx, key, &[("{n}", n.to_string())]))
}

/// A line of the thread: the mark of what is finished, its name, what is said
/// at its end, and a chevron where it opens one thing. The columns are the same
/// with and without each.
struct Line {
    marked: bool,
    name: String,
    end: Option<Div>,
    open: Option<bool>,
}

/// What a line says at its end.
fn said_at_end(fold: &str, said: String) -> Div {
    div().child(copy::text(format!("{fold}-end"), said).pressed())
}

fn row(selector: &str, line: Line) -> Stateful<Div> {
    let part = |part: &str| {
        let selector = format!("{selector}-{part}");
        move || selector
    };
    let (mark, named, chevron) = (part("mark"), part("name"), part("chevron"));
    let id = selector.to_owned();
    h_flex()
        .id(SharedString::from(id.clone()))
        .debug_selector(move || id)
        .w_full()
        .min_w_0()
        .gap_2()
        .px_2()
        .py_1()
        .rounded_lg()
        .border_1()
        .border_color(transparent_black())
        .child(div().flex_none().w(rems(1.)).when(line.marked, |d| {
            d.debug_selector(mark).text_color(ui::success()).child("✓")
        }))
        .child(
            div()
                .debug_selector(named)
                .flex_1()
                .min_w_0()
                .font_weight(FontWeight::SEMIBOLD)
                .child(copy::text(format!("{selector}-name"), line.name).pressed()),
        )
        .children(
            line.end
                .map(|end| end.flex_none().text_xs().text_color(ui::muted())),
        )
        .child(
            div()
                .flex_none()
                .w(rems(1.))
                .children(line.open.map(|open| {
                    div().debug_selector(chevron).child(
                        Icon::new(if open {
                            IconName::ChevronDown
                        } else {
                            IconName::ChevronRight
                        })
                        .xsmall()
                        .text_color(ui::muted()),
                    )
                })),
        )
}

/// The findings of a step as one document.
fn findings(s: &Snapshot, name: &str, cx: &App) -> Option<String> {
    let findings = s.structured[name]["findings"].as_array()?;
    let fix = text(cx, "workflows.fix");
    let each = findings.iter().map(|f| {
        format!(
            "**{}** · `{}`\n\n{}\n\n{fix}: {}",
            field(f, "severity"),
            field(f, "where").replace('`', ""),
            field(f, "problem"),
            field(f, "fix")
        )
    });
    (!findings.is_empty()).then(|| each.collect::<Vec<_>>().join("\n\n"))
}

impl WorkflowsView {
    /// Whether a driving run has something behind it to group.
    fn has_earlier(&self, s: &Snapshot) -> bool {
        let (approved, tasks) = behind(s);
        baselined(s) || !approved.is_empty() || !tasks.is_empty()
    }

    /// What a driving run did before now: the words for the line, and the rows
    /// under it.
    fn earlier(&self, s: &Snapshot, cx: &Context<Self>) -> (Vec<String>, Vec<Div>) {
        let (mut words, mut rows) = (vec![], vec![]);
        if baselined(s) {
            words.push(text(cx, "workflows.session.theBaseline"));
            let measured = v_flex()
                .min_w_0()
                .gap_1()
                .children(self.opt_measurement(s, cx))
                .children(self.opt_baseline(s, cx));
            rows.push(measured);
            let findings = cited(s);
            if !findings.is_empty() {
                words.extend(counted(
                    cx,
                    findings.len(),
                    "workflows.session.finding",
                    "workflows.session.findings",
                ));
                let heading = copy::label("analysis", text(cx, "workflows.session.analysis"));
                rows.push(
                    v_flex()
                        .min_w_0()
                        .gap_1()
                        .child(heading)
                        .child(self.findings_list("before", &findings, cx)),
                );
            }
        }
        let (approved, tasks) = behind(s);
        if !approved.is_empty() {
            words.extend(counted(
                cx,
                approved.len(),
                "workflows.session.approvedPhaseCount",
                "workflows.session.approvedPhases",
            ));
            let each = approved.iter().enumerate().map(|(n, approval)| {
                let phase = literal(field(approval, "phase"));
                let commit = literal(field(approval, "commit"));
                let said = copy::text(
                    format!("before-approved-text-{n}"),
                    format!("✓ {phase} · {commit:.12}"),
                )
                .copies(copy::of(format!("✓ {phase} · {commit}")));
                div()
                    .debug_selector(move || format!("before-approved-{n}"))
                    .min_w_0()
                    .child(said)
            });
            let heading = copy::label("before-approved", text(cx, "workflows.implApproved"));
            rows.push(v_flex().min_w_0().child(heading).children(each));
        }
        if !tasks.is_empty() {
            words.extend(counted(
                cx,
                tasks.len(),
                "workflows.session.mergedTask",
                "workflows.session.mergedTasks",
            ));
            rows.push(self.implementation_tasks(v_flex().min_w_0(), s, cx));
        }
        (words, rows)
    }

    /// Whether the thread itself says the goal anywhere.
    pub(super) fn says_goal(&self, s: &Snapshot, events: &[Event]) -> bool {
        !titled(s)
            || !s.history.is_empty()
            || !s.notes.is_empty()
            || !self.layout(s, events).finished.is_empty()
    }

    pub(super) fn layout<'a>(&'a self, s: &'a Snapshot, events: &[Event]) -> Layout<'a> {
        let node = s.current().filter(|_| !s.ended() && !drives_itself(s));
        let done = s.done(events);
        let phases = s.run.template.phases();
        let mut finished: Vec<_> = phases
            .filter(|n| !drives_itself(s) && done.contains(n.id.as_str()))
            .filter(|n| node.is_none_or(|current| !s.current_phase(n) && current.id != n.id))
            .map(|n| Finished {
                node: n,
                outputs: vec![],
                jobs: s.fanouts.get(&n.id).map_or(0, |g| list(&g["items"]).len()),
            })
            .collect();
        let (mut current, mut rest) = (vec![], vec![]);
        for name in self.artifacts.keys().map(String::as_str) {
            if name.starts_with(':') {
                continue;
            }
            let owner = s.output_step(name);
            let under_review = node.is_some_and(|node| {
                // An entry leads only where it is what gets approved.
                if entry(s, name) {
                    return node.r#type == "approval" && node.input.as_deref() == Some(name);
                }
                owner == Some(node.id.as_str())
                    // A Planning document goes by its file's name.
                    || s.run.template.planning
                        && node.r#type == "approval"
                        && node.input.as_deref().is_some_and(|input| name.strip_suffix(".md") == Some(input))
                    // A loop asks about what its own step wrote.
                    || node.r#type == "loop" && owner == node.body.as_deref()
                    || node
                        .input
                        .as_deref()
                        .is_some_and(|input| name.split(" · ").next() == Some(input))
            });
            let step = finished
                .iter_mut()
                .find(|step| Some(step.node.id.as_str()) == owner);
            match step {
                _ if under_review => current.push(name),
                Some(step) => step.outputs.push(name),
                None => rest.push(name),
            }
        }
        // An ended run of agent steps leads with what its last review read,
        // whichever step made it.
        let mut after = vec![];
        let result = (s.ended() && s.of_agent_steps())
            .then(|| s.result(events))
            .flatten();
        if let Some((result, review)) = result {
            for step in &mut finished {
                after.append(&mut step.outputs);
            }
            after.append(&mut rest);
            current = after.extract_if(.., |name| *name == result).collect();
            after.sort_by_key(|name| Some(*name) != review);
        }
        // An ended run leads with what its last step made, where nothing else
        // would stand for its result.
        let mut last = None;
        if s.ended() && current.is_empty() && rest.is_empty() && s.sections().is_empty() {
            let step = finished
                .iter_mut()
                .rev()
                .find(|step| !step.outputs.is_empty());
            if let Some(step) = step {
                current = std::mem::take(&mut step.outputs);
                last = Some(step.node);
            }
        }
        Layout {
            finished,
            current,
            rest,
            last,
            after,
        }
    }

    /// The outputs that lead the current step, or else the ones no step made.
    pub(super) fn leading_outputs(&self, s: &Snapshot, events: &[Event]) -> Vec<String> {
        let layout = self.layout(s, events);
        let names = if layout.current.is_empty() {
            layout.rest
        } else {
            layout.current
        };
        names.into_iter().map(str::to_owned).collect()
    }

    /// Where the output named `name` is drawn, if it is.
    pub(in crate::features::workflows) fn output_target(
        &self,
        s: &Snapshot,
        events: &[Event],
        name: &str,
    ) -> Option<Target> {
        let layout = self.layout(s, events);
        let is = |output: &str| {
            // A Planning run shows its artifacts as the files it would save.
            output.split(" · ").next() == Some(name)
                || s.run.template.planning && output.strip_suffix(".md") == Some(name)
        };
        let (output, folds) = if let Some(output) = first(&layout.current, is) {
            (output, vec![])
        } else if let Some(output) = first(&layout.after, is) {
            (output, vec![(format!("after:{output}"), false)])
        } else if let Some(output) = first(&layout.rest, is) {
            let folds = if tucked(s, &layout) {
                vec![
                    ("before".to_owned(), false),
                    ("before:results".to_owned(), false),
                ]
            } else {
                vec![("results".to_owned(), rest_open(s, &layout))]
            };
            (output, folds)
        } else {
            let (step, output) = layout
                .finished
                .iter()
                .find_map(|step| Some((step, first(&step.outputs, is)?)))?;
            let step = (format!("step:{}", step.node.id), false);
            (output, vec![("before".to_owned(), false), step])
        };
        Some(Target {
            anchor: format!("output:{output}"),
            folds,
        })
    }

    /// The goal's row, which holds the answers.
    pub(in crate::features::workflows) fn answers_target(
        &self,
        s: &Snapshot,
        events: &[Event],
    ) -> Target {
        let mut folds = vec![("goal".to_owned(), false)];
        let layout = self.layout(s, events);
        if !layout.finished.is_empty() || self.has_earlier(s) || tucked(s, &layout) {
            folds.insert(0, ("before".to_owned(), false));
        }
        Target {
            anchor: "goal".into(),
            folds,
        }
    }

    /// The group of what came before.
    pub(in crate::features::workflows) fn before_target() -> Target {
        Target {
            anchor: "before".into(),
            folds: vec![("before".into(), false)],
        }
    }

    pub(in crate::features::workflows) fn anchor_target(anchor: &str) -> Target {
        Target {
            anchor: anchor.into(),
            folds: vec![],
        }
    }

    /// Open what holds a result and scroll to it.
    pub(in crate::features::workflows) fn show_result(&mut self, target: &Target) {
        if let Some(session) = &mut self.session {
            for (fold, start) in &target.folds {
                if !session.thread.open(fold, *start) {
                    session.thread.toggle(fold);
                }
            }
            session.thread.jump = Some(target.anchor.clone());
        }
    }

    /// The current step, which starts at the top of the thread when the run
    /// goes on to it: room is left under it for as long as it is too short.
    fn step_top(&self, element: Div, preceded: bool, cx: &Context<Self>) -> Div {
        let session = self.session.as_ref();
        if !session.is_some_and(|s| s.room.is_some() || s.thread.jump.as_deref() == Some("current"))
        {
            return element;
        }
        let scroll = self.body_scroll.clone();
        let weak = cx.entity().downgrade();
        element.relative().child(
            canvas(
                move |bounds, window, cx| {
                    let viewport = scroll.bounds();
                    if viewport.size.height < window.rem_size() {
                        return;
                    }
                    _ = weak.update(cx, |view, cx| {
                        let Some(session) = &mut view.session else {
                            return;
                        };
                        // A step with nothing in it has only its padding: no
                        // room is made under it, and nothing above is scrolled
                        // away.
                        if bounds.size.height <= window.rem_size() {
                            if session.room.replace(px(0.)) != Some(px(0.)) {
                                cx.notify();
                                window.on_next_frame(|window, _| window.refresh());
                            }
                            return;
                        }
                        // What the thread pads under the step counts too. With
                        // nothing above it, the step is at the top as it is.
                        let under = match preceded {
                            true => bounds.size.height + window.rem_size(),
                            false => viewport.size.height,
                        };
                        let room = (viewport.size.height - under).max(px(0.));
                        if session.room != Some(room) {
                            // It scrolls once the room is there.
                            session.room = Some(room);
                            cx.notify();
                        } else if session.thread.jump.as_deref() == Some("current") {
                            let mut offset = scroll.offset();
                            offset.y = match preceded {
                                true => offset.y + viewport.top() - bounds.top(),
                                false => px(0.),
                            };
                            scroll.set_offset(offset);
                            session.thread.jump = None;
                        } else {
                            return;
                        }
                        window.on_next_frame(|window, _| window.refresh());
                    });
                },
                |_, _, _, _| {},
            )
            .absolute()
            .inset_0(),
        )
    }

    /// `element`, scrolled to the top once when a result asks.
    fn anchored(&self, anchor: &str, element: Div, cx: &Context<Self>) -> Div {
        let wanted = self
            .session
            .as_ref()
            .is_some_and(|s| s.thread.jump.as_deref() == Some(anchor));
        if !wanted {
            return element;
        }
        let scroll = self.body_scroll.clone();
        let weak = cx.entity().downgrade();
        element.relative().child(
            canvas(
                move |bounds, window, cx| {
                    let viewport = scroll.bounds();
                    if viewport.size.height < window.rem_size() {
                        return;
                    }
                    _ = weak.update(cx, |view, _| {
                        let mut offset = scroll.offset();
                        offset.y += viewport.top() - bounds.top();
                        scroll.set_offset(offset);
                        if let Some(session) = &mut view.session {
                            session.thread.jump = None;
                        }
                        window.on_next_frame(|window, _| window.refresh());
                    });
                },
                |_, _, _, _| {},
            )
            .absolute()
            .inset_0(),
        )
    }

    fn is_open(&self, fold: &str, start: bool) -> bool {
        let session = self.session.as_ref();
        session.is_some_and(|s| s.thread.open(fold, start))
    }

    /// A row that is pressed to open or close the fold `id`.
    fn pressed(
        &self,
        id: &str,
        open: bool,
        line: Stateful<Div>,
        name: String,
        cx: &Context<Self>,
    ) -> impl IntoElement + use<> {
        let fold = id.to_owned();
        ui::tab_stop(line)
            .role(Role::Button)
            .aria_label(name)
            .aria_expanded(open)
            .cursor_pointer()
            .hover(|s| s.bg(ui::surface_hover()))
            .on_click(cx.listener(move |view, _, _, cx| {
                if let Some(session) = &mut view.session {
                    session.thread.toggle(&fold);
                    cx.notify();
                }
            }))
            .test_support()
    }

    /// A row that opens to what `body` holds.
    fn fold(
        &self,
        id: &str,
        line: Line,
        start: bool,
        body: impl FnOnce() -> Div,
        cx: &Context<Self>,
    ) -> Div {
        let open = self.is_open(id, start);
        let selector = format!("fold-{}", id.replace(':', "-"));
        let inside = format!("{selector}-body");
        let name = line.name.clone();
        let line = row(
            &selector,
            Line {
                open: Some(open),
                ..line
            },
        );
        v_flex()
            .min_w_0()
            .child(self.pressed(id, open, line, name, cx))
            .when(open, |f| {
                f.child(body().debug_selector(move || inside).pl_8().py_1().gap_2())
            })
    }

    /// The outputs under `step`'s name, each reachable from the results.
    fn outputs(
        &self,
        s: &Snapshot,
        step: Option<&str>,
        names: &[&str],
        cx: &Context<Self>,
    ) -> Vec<Div> {
        names
            .iter()
            .map(|name| {
                let selector = format!("output-{name}");
                let labelled = format!("output-label-{name}");
                let [_, plain] = self.output("output", name, cx);
                let label = copy::label(labelled.clone(), result_name(&literal(name)));
                let body = self.artifacts[*name].read(cx).value();
                let composed = findings(s, name, cx);
                let (file, source) = match &composed {
                    Some(composed) => ("findings.md", composed.as_str()),
                    None => (*name, body.as_ref()),
                };
                let place = ("output", (*name).to_owned());
                let rendered = self
                    .reader()
                    .and_then(|r| r.show(place, file, source, Look::Document, cx));
                let block = v_flex()
                    .debug_selector(move || selector)
                    .min_w_0()
                    .gap_1()
                    // A name that only says the step again is left out.
                    .when(!step.is_some_and(|step| repeats(step, name)), |b| {
                        b.child(label.debug_selector(move || labelled))
                    })
                    .map(|b| match rendered {
                        Some(document) => b.child(document),
                        None => b.child(plain),
                    });
                self.anchored(&format!("output:{name}"), block, cx)
            })
            .collect()
    }

    /// One thing the person said.
    fn said(&self, selector: &'static str, n: usize, body: &str, cx: &App) -> Div {
        let id = match n {
            0 => selector.to_owned(),
            n => format!("{selector}-{n}"),
        };
        let body = SharedString::from(literal(body));
        let you = copy::label(format!("{id}-you"), text(cx, "workflows.session.you"));
        let words = copy::text(format!("{id}-said"), body.clone());
        let block = v_flex()
            .debug_selector(move || selector.into())
            .min_w_0()
            .p_3()
            .gap_1()
            .rounded_lg()
            .bg(ui::raised())
            .child(you)
            .child(div().min_w_0().child(words));
        copy::hover(id, block, copy::of(body), cx)
    }

    /// The goal with what the person answered and noted.
    fn goal_fold(&self, s: &Snapshot, cx: &Context<Self>) -> Div {
        let answers = counted(
            cx,
            s.history.len(),
            "workflows.session.answer",
            "workflows.session.answers",
        );
        let notes = counted(
            cx,
            s.notes.len(),
            "workflows.session.noteCount",
            "workflows.session.noteCounts",
        );
        let count: Vec<_> = answers.into_iter().chain(notes).collect();
        let line = Line {
            marked: false,
            name: text(cx, "workflows.session.yourGoal"),
            end: (!count.is_empty()).then(|| said_at_end("goal", count.join(" · "))),
            open: None,
        };
        let fold = self.fold(
            "goal",
            line,
            false,
            || {
                v_flex()
                    .min_w_0()
                    .child(self.said("session-input", 0, &s.run.goal, cx))
                    .children(s.history.iter().enumerate().flat_map(|(i, pair)| {
                        let question = field(pair, "question");
                        let asked = div()
                            .min_w_0()
                            .text_color(ui::muted())
                            .child(self.prose_or("asked", i, question, cx));
                        let answer = self.said("session-answer", i, field(pair, "answer"), cx);
                        [asked, answer]
                    }))
                    .children(
                        s.notes
                            .iter()
                            .enumerate()
                            .map(|(n, note)| self.said("session-note", n, field(note, "note"), cx)),
                    )
            },
            cx,
        );
        self.anchored("goal", fold, cx)
    }

    fn finished_step(&self, s: &Snapshot, step: &Finished, cx: &Context<Self>) -> Div {
        let name = literal(&step.node.name());
        let mut count: Vec<String> = counted(
            cx,
            step.jobs,
            "workflows.session.task",
            "workflows.session.tasks",
        )
        .into_iter()
        .collect();
        count.extend(counted(
            cx,
            step.outputs.len(),
            "workflows.session.output",
            "workflows.session.outputs",
        ));
        let time = self.time_said(s, &step.node.id, cx);
        let said = count.iter().cloned().chain(time.map(|(time, _)| time));
        let said: Vec<_> = said.collect();
        let line = Line {
            marked: true,
            name: name.clone(),
            end: (!said.is_empty()).then(|| {
                let fold = format!("step-{}", step.node.id);
                said_at_end(&fold, said.join(" · "))
            }),
            open: None,
        };
        // Nothing tied to it: its line says only that it is done.
        if count.is_empty() {
            let selector = format!("fold-step-{}", step.node.id);
            return div().child(row(&selector, line));
        }
        let id = step.node.id.clone();
        self.fold(
            &format!("step:{id}"),
            line,
            false,
            || {
                let body = self.jobs(v_flex().min_w_0(), s, true, Some(&id), cx);
                body.children(self.outputs(s, Some(&name), &step.outputs, cx))
            },
            cx,
        )
    }

    /// What came before, in words and counts the run holds. `goal` when the
    /// goal is inside, `earlier` the words of a driving run.
    fn summary(
        &self,
        s: &Snapshot,
        layout: &Layout,
        goal: bool,
        earlier: Vec<String>,
        cx: &App,
    ) -> String {
        let tucked = if tucked(s, layout) {
            &layout.rest[..]
        } else {
            &[]
        };
        let finished = layout.finished.iter().flat_map(|step| &step.outputs);
        let outputs = finished.chain(tucked);
        let research = outputs
            .clone()
            .filter(|o| o.starts_with("research/"))
            .count();
        let mut parts: Vec<String> = goal
            .then(|| text(cx, "workflows.session.yourGoalPart"))
            .into_iter()
            .collect();
        parts.extend(counted(
            cx,
            s.history.len(),
            "workflows.session.answer",
            "workflows.session.answers",
        ));
        parts.extend(counted(
            cx,
            s.notes.len(),
            "workflows.session.noteCount",
            "workflows.session.noteCounts",
        ));
        parts.extend(earlier);
        parts.extend(counted(
            cx,
            research,
            "workflows.session.researchNote",
            "workflows.session.researchNotes",
        ));
        parts.extend(counted(
            cx,
            outputs.count() - research,
            "workflows.session.output",
            "workflows.session.outputs",
        ));
        // With nothing to count, the steps themselves.
        if parts.len() == 1 && !layout.finished.is_empty() {
            if layout.finished.len() <= 3 {
                let names = layout.finished.iter().map(|f| literal(&f.node.name()));
                parts.extend(names);
            } else {
                parts.extend(counted(
                    cx,
                    layout.finished.len(),
                    "workflows.session.stepDone",
                    "workflows.session.stepsDone",
                ));
            }
        }
        let last = parts.pop().unwrap_or_default();
        let list = if parts.is_empty() {
            last
        } else {
            let values = [("{list}", parts.join(", ")), ("{last}", last)];
            fill(cx, "workflows.session.listAnd", &values)
        };
        fill(cx, "workflows.session.before", &[("{list}", list)])
    }

    /// What the current step is called, where the run has one to show.
    pub(super) fn step_heading(&self, s: &Snapshot, cx: &App) -> Option<String> {
        let node = s.current().filter(|_| !s.ended() && !drives_itself(s))?;
        // Choosing reviewers is often a step with no name but its id.
        Some(if node.id == "choose" && node.label.is_none() {
            text(cx, "workflows.choose")
        } else {
            literal(&node.name())
        })
    }

    /// The goal and what is finished: behind one line once there is something.
    /// `rest` is the results it takes in. `None` when there is nothing to put
    /// above the current step.
    fn before(
        &self,
        s: &Snapshot,
        events: &[Event],
        layout: &Layout,
        rest: Option<Div>,
        cx: &Context<Self>,
    ) -> Option<Div> {
        let list = v_flex().min_w_0().gap_1();
        let goal = self.says_goal(s, events);
        // With nothing behind the run there is only the goal, shown as itself
        // unless the title already says it.
        if layout.finished.is_empty() && !self.has_earlier(s) && rest.is_none() {
            return if !s.history.is_empty() || !s.notes.is_empty() {
                Some(list.child(self.goal_fold(s, cx)))
            } else if goal {
                let said = self.said("session-input", 0, &s.run.goal, cx);
                Some(list.child(self.anchored("goal", said, cx)))
            } else {
                None
            };
        }
        let open = self.is_open("before", false);
        let (word, key) = if open {
            ("fold-before-hide", "workflows.session.hide")
        } else {
            ("fold-before-show", "workflows.session.show")
        };
        let (words, rows) = self.earlier(s, cx);
        let summary = self.summary(s, layout, goal, words, cx);
        let line = row(
            "fold-before",
            Line {
                marked: true,
                name: summary.clone(),
                end: Some(said_at_end("before", text(cx, key)).debug_selector(|| word.into())),
                open: None,
            },
        )
        .text_color(ui::muted());
        let group = list
            .child(self.pressed("before", open, line, summary, cx))
            .when(open, |list| {
                list.child(
                    v_flex()
                        .debug_selector(|| "fold-before-body".into())
                        .min_w_0()
                        .pl_4()
                        .gap_1()
                        .text_color(ui::fg())
                        .children(goal.then(|| self.goal_fold(s, cx)))
                        .children(
                            layout
                                .finished
                                .iter()
                                .map(|step| self.finished_step(s, step, cx)),
                        )
                        .children(rows.into_iter().map(|row| row.px_2()))
                        .children(rest),
                )
            });
        Some(self.anchored("before", group, cx))
    }

    /// The run's inputs, outputs and open questions, oldest first.
    pub(super) fn conversation(&self, s: &Snapshot, events: &[Event], cx: &Context<Self>) -> Div {
        let layout = self.layout(s, events);
        let tucked = tucked(s, &layout);
        // Outside the group, what no step made never hides in it; beside what
        // is decided, it waits there.
        let rest = (!layout.rest.is_empty()).then(|| {
            let count = counted(
                cx,
                layout.rest.len(),
                "workflows.session.output",
                "workflows.session.outputs",
            );
            let line = Line {
                marked: false,
                name: text(cx, "workflows.session.results"),
                end: count.map(|count| said_at_end("results", count)),
                open: None,
            };
            let (fold, open) = match tucked {
                true => ("before:results", false),
                false => ("results", rest_open(s, &layout)),
            };
            self.fold(
                fold,
                line,
                open,
                || {
                    v_flex()
                        .min_w_0()
                        .children(self.outputs(s, None, &layout.rest, cx))
                },
                cx,
            )
        });
        let result = s.ended() && s.of_agent_steps();
        let heading = self
            .step_heading(s, cx)
            .or_else(|| {
                let leads = result && s.result(events).is_some();
                leads.then(|| text(cx, "workflows.session.result"))
            })
            .or_else(|| layout.last.map(|node| literal(&node.name())));
        let at = s.run.node.clone();
        let step = heading.clone().map(|name| {
            div()
                .debug_selector(|| "session-step-heading".into())
                .text_base()
                .font_weight(FontWeight::SEMIBOLD)
                .child(copy::text("step-heading", name))
                .children(self.step_time(s, &at, cx))
        });
        // Only what has something in it takes room: an empty block would
        // leave a gap above the step.
        let proposal = s.run.template.planning.then(|| {
            let proposal = self.proposal(v_flex().min_w_0().gap_2(), s, cx);
            self.anchored("proposal", proposal, cx)
        });
        let (rest, within) = match tucked {
            true => (None, rest),
            false => (rest, None),
        };
        let before = self.before(s, events, &layout, within, cx);
        let preceded = before.is_some() || rest.is_some();
        let current = v_flex()
            .debug_selector(|| "session-current".into())
            .min_w_0()
            .gap_2()
            .when(preceded, |c| c.pt_2())
            .children(step)
            .children(proposal)
            .children(self.outputs(s, heading.as_deref(), &layout.current, cx))
            .children(layout.after.iter().map(|name| {
                let named = result_name(&literal(name));
                let line = Line {
                    marked: false,
                    name: named.clone(),
                    end: None,
                    open: None,
                };
                let body = || {
                    let shown = self.outputs(s, Some(&named), &[*name], cx);
                    v_flex().min_w_0().children(shown)
                };
                self.fold(&format!("after:{name}"), line, false, body, cx)
            }))
            // With nothing made, how it ended.
            .children((result && self.artifacts.is_empty()).then(|| {
                let key = match s.run.status.as_str() {
                    "completed" => "workflows.session.endedEmpty",
                    "failed" => "workflows.session.endedFailed",
                    _ => "workflows.session.endedCancelled",
                };
                div()
                    .debug_selector(|| "session-ended-words".into())
                    .min_w_0()
                    .text_color(ui::muted())
                    .child(copy::text("ended", text(cx, key)))
            }))
            .child(self.anchored("now", self.now_card(s, false, cx), cx));
        let thread = v_flex()
            .w_full()
            .max_w(rems(READABLE_REMS))
            .mx_auto()
            .min_w_0()
            .relative()
            .gap_2()
            .p_4()
            .text_sm()
            .text_color(ui::fg())
            .when(self.reveal_detail, |c| c.child(self.reveal(None, cx)))
            .children(before)
            .children(rest)
            .child(self.step_top(current, preceded, cx));
        v_flex().flex_none().min_w_0().child(thread)
    }
}
