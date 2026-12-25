//! The thread of a session: what came before the current step folds to one
//! line, the current step stays open, and a result opens its output here.
//! Nothing is sent from here but what the current step's own forms send.
use super::super::view::{drives_itself, fill};
use super::document::Look;
use super::*;
use crate::shared::{language::text, ui};
use gentle_core::workflows::document::{is_markdown, repeats};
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
}

/// Whether the results without a step start open: when they are all there is to
/// look at, at the end of a run or at a gate that names none of them.
fn rest_open(s: &Snapshot, layout: &Layout) -> bool {
    s.ended()
        || !drives_itself(s) && s.run.status == "waiting_approval" && layout.current.is_empty()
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
                .child(line.name),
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

/// The findings of a step as one document, when any of them has marks.
fn findings(s: &Snapshot, name: &str, cx: &App) -> Option<String> {
    let findings = s.structured[name]["findings"].as_array()?;
    let marked = findings.iter().any(|f| {
        ["problem", "fix"]
            .iter()
            .any(|key| is_markdown("", field(f, key)))
    });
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
    marked.then(|| each.collect::<Vec<_>>().join("\n\n"))
}

impl WorkflowsView {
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
                owner == Some(node.id.as_str())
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
        }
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
        } else if let Some(output) = first(&layout.rest, is) {
            let results = ("results".to_owned(), rest_open(s, &layout));
            (output, vec![results])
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
        if !self.layout(s, events).finished.is_empty() {
            folds.insert(0, ("before".to_owned(), false));
        }
        Target {
            anchor: "goal".into(),
            folds,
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

    /// `element`, scrolled to the top once when a result or a new state asks.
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
                let [label, plain] = self.output(name);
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
    fn said(&self, selector: &'static str, body: &str, cx: &App) -> Div {
        v_flex()
            .debug_selector(move || selector.into())
            .min_w_0()
            .p_3()
            .gap_1()
            .rounded_lg()
            .bg(ui::raised())
            .child(ui::section_label(text(cx, "workflows.session.you")))
            .child(div().min_w_0().child(literal(body)))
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
            end: (!count.is_empty()).then(|| div().child(count.join(" · "))),
            open: None,
        };
        let fold = self.fold(
            "goal",
            line,
            false,
            || {
                v_flex()
                    .min_w_0()
                    .child(self.said("session-input", &s.run.goal, cx))
                    .children(s.history.iter().enumerate().flat_map(|(i, pair)| {
                        let question = field(pair, "question");
                        let asked = div().min_w_0().text_color(ui::muted());
                        let asked = match self.prose("asked", i, question, cx) {
                            Some(prose) => asked.child(prose),
                            None => asked.child(literal(question)),
                        };
                        let answer = self.said("session-answer", field(pair, "answer"), cx);
                        [asked, answer]
                    }))
                    .children(
                        s.notes
                            .iter()
                            .map(|note| self.said("session-note", field(note, "note"), cx)),
                    )
            },
            cx,
        );
        self.anchored("goal", fold, cx)
    }

    fn finished_step(&self, s: &Snapshot, step: &Finished, cx: &Context<Self>) -> Div {
        let name = literal(step.node.name());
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
        let line = Line {
            marked: true,
            name: name.clone(),
            end: (!count.is_empty()).then(|| div().child(count.join(" · "))),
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

    /// What came before, in words and counts the run holds.
    fn summary(&self, s: &Snapshot, layout: &Layout, cx: &App) -> String {
        let outputs = layout.finished.iter().flat_map(|step| &step.outputs);
        let research = outputs
            .clone()
            .filter(|o| o.starts_with("research/"))
            .count();
        let mut parts = vec![text(cx, "workflows.session.yourGoalPart")];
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
        if parts.len() == 1 {
            if layout.finished.len() <= 3 {
                let names = layout.finished.iter().map(|f| literal(f.node.name()));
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

    /// The goal and the finished steps: behind one line once there is a step.
    fn before(&self, s: &Snapshot, layout: &Layout, cx: &Context<Self>) -> Div {
        let list = v_flex().min_w_0().gap_1();
        // At the first step there is only the goal, shown as itself.
        if layout.finished.is_empty() {
            return if s.history.is_empty() && s.notes.is_empty() {
                let goal = self.said("session-input", &s.run.goal, cx);
                list.child(self.anchored("goal", goal, cx))
            } else {
                list.child(self.goal_fold(s, cx))
            };
        }
        let open = self.is_open("before", false);
        let (word, key) = if open {
            ("fold-before-hide", "workflows.session.hide")
        } else {
            ("fold-before-show", "workflows.session.show")
        };
        let summary = self.summary(s, layout, cx);
        let line = row(
            "fold-before",
            Line {
                marked: true,
                name: summary.clone(),
                end: Some(div().debug_selector(|| word.into()).child(text(cx, key))),
                open: None,
            },
        )
        .text_color(ui::muted());
        list.child(self.pressed("before", open, line, summary, cx))
            .when(open, |list| {
                list.child(
                    v_flex()
                        .debug_selector(|| "fold-before-body".into())
                        .min_w_0()
                        .pl_4()
                        .gap_1()
                        .text_color(ui::fg())
                        .child(self.goal_fold(s, cx))
                        .children(
                            layout
                                .finished
                                .iter()
                                .map(|step| self.finished_step(s, step, cx)),
                        ),
                )
            })
    }

    /// The run's inputs, outputs and open questions, oldest first.
    pub(super) fn conversation(&self, s: &Snapshot, events: &[Event], cx: &Context<Self>) -> Div {
        let layout = self.layout(s, events);
        // Outside the group: what no step made never hides in it.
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
                end: count.map(|count| div().child(count)),
                open: None,
            };
            self.fold(
                "results",
                line,
                rest_open(s, &layout),
                || {
                    v_flex()
                        .min_w_0()
                        .children(self.outputs(s, None, &layout.rest, cx))
                },
                cx,
            )
        });
        let heading = s
            .current()
            .filter(|_| !s.ended() && !drives_itself(s))
            .or(layout.last)
            .map(|node| literal(node.name()));
        let step = heading.clone().map(|name| {
            div()
                .text_base()
                .font_weight(FontWeight::SEMIBOLD)
                .child(name)
        });
        let proposal = self.proposal(v_flex().min_w_0().gap_2(), s, cx);
        let current = v_flex()
            .debug_selector(|| "session-current".into())
            .min_w_0()
            .gap_2()
            .pt_2()
            .children(step)
            .child(self.anchored("proposal", proposal, cx))
            .children(self.outputs(s, heading.as_deref(), &layout.current, cx))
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
            .child(self.before(s, &layout, cx))
            .children(rest)
            .child(self.anchored("current", current, cx));
        v_flex().flex_none().min_w_0().child(thread)
    }
}
