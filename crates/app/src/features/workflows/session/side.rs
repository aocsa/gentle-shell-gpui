//! "Ask on the side": one line under the dock's decision, and its answer in a
//! card above it. Its state is its own: it reads what the session shows and
//! writes only a draft the person asks it to write, so it never decides,
//! submits or changes a run.
use super::super::view::fill;
use super::about::copy_button;
use super::dock::gate;
use super::*;
use crate::features::side_question::{self, Error as AskError};
use crate::features::workflows::drafts;
use crate::shared::{button::ActionButton, copy, language::text, ui};
use gentle_core::workflows::{field, list, literal, review::comments, sidebar::Mark};
use gpui_kit::assets::IconName;
use gpui_kit::component::input::{Input, InputState, TextareaState};
use gpui_kit::component::{Icon, Sizable as _, h_flex, v_flex};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

/// The exchanges a pane keeps, in memory only.
const KEPT: usize = 5;

#[derive(Default)]
pub(super) struct Side {
    field: Option<Entity<InputState>>,
    /// Whether this computer can ask, once checked.
    available: Option<bool>,
    checking: bool,
    /// Questions asked so far, which numbers them.
    asks: u64,
    asking: Option<Asking>,
    kept: Vec<Exchange>,
    /// The one the card shows.
    shown: Option<usize>,
    /// Where its answer is scrolled to.
    scroll: ScrollHandle,
    /// The pane's height in rems, once drawn.
    room: f32,
}

impl Side {
    /// The pane's height in rems, once drawn.
    pub(super) fn room(&self) -> f32 {
        self.room
    }

    /// Take the pane's height; whether it changed.
    pub(super) fn fit(&mut self, height: Pixels, rem: Pixels) -> bool {
        let room = f32::from(height) / f32::from(rem);
        std::mem::replace(&mut self.room, room) != room
    }
}

/// The step a question was about: the run's node and what it was called.
#[derive(Clone, PartialEq)]
struct Step {
    node: String,
    name: String,
}

struct Asking {
    n: u64,
    question: String,
    step: Step,
    cancel: Arc<AtomicBool>,
}

/// Stopped, or left behind by a closed pane: the run that answers it ends.
impl Drop for Asking {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Relaxed);
    }
}

struct Exchange {
    n: u64,
    question: String,
    step: Step,
    answer: Result<String, AskError>,
}

/// One named part of the context.
fn part(name: &'static str, lines: Vec<String>) -> (&'static str, String) {
    (name, lines.join("\n"))
}

impl WorkflowsView {
    /// The field, and whether this computer can ask.
    pub(super) fn prepare_side(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(session) = &mut self.session else {
            return;
        };
        if session.side.field.is_none() {
            let placeholder = text(cx, "workflows.ask.placeholder");
            let input = cx.new(|cx| InputState::new(window, cx).placeholder(placeholder));
            // What was written for this run and not sent comes back.
            let run = self.selected.clone();
            let written = run.and_then(|run| {
                let machine = self.host.machine_id().unwrap_or_default();
                drafts::get(&[machine.to_owned(), run, "ask".into()], cx)
            });
            if let Some(written) = written {
                input.update(cx, |s, cx| s.set_value(written, window, cx));
            }
            cx.subscribe_in(
                &input,
                window,
                |view, _, event: &InputEvent, window, cx| match event {
                    // To the run's chat; a quick answer where it has none.
                    InputEvent::PressEnter { .. } => match view.may_chat(cx) {
                        true if view.aside_words(cx).is_empty() => {}
                        true => view.ask_line(cx),
                        false => view.ask_aside(window, cx),
                    },
                    InputEvent::Change => {
                        view.keep_aside(cx);
                        cx.notify();
                    }
                    _ => {}
                },
            )
            .detach();
            session.side.field = Some(input);
        }
        if session.side.available.is_none() && !session.side.checking {
            session.side.checking = true;
            let check = side_question::checked(cx);
            cx.spawn(async move |this, cx| {
                let available = check.await;
                _ = this.update(cx, |view, cx| {
                    if let Some(session) = &mut view.session {
                        session.side.available = Some(available);
                        cx.notify();
                    }
                });
            })
            .detach();
        }
    }

    /// The run on screen with its events.
    pub(super) fn on_screen(&self) -> Option<(&Snapshot, &[Event])> {
        let (s, events) = self.page.as_ref()?.detail.as_ref()?;
        (self.selected.as_ref() == Some(&s.id)).then_some((s, events))
    }

    pub(super) fn aside_words(&self, cx: &App) -> String {
        let side = self.session.as_ref().map(|session| &session.side);
        let input = side.and_then(|side| side.field.as_ref());
        input.map_or_else(String::new, |input| {
            input.read(cx).value().trim().to_owned()
        })
    }

    /// The chat has `words`: they leave the side line.
    pub(super) fn clear_aside(&self, words: &str, window: &mut Window, cx: &mut Context<Self>) {
        let side = self.session.as_ref().map(|session| &session.side);
        if let Some(input) = side.and_then(|side| side.field.as_ref())
            && input.read(cx).value().trim() == words
        {
            input.update(cx, |state, cx| state.set_value("", window, cx));
            self.keep_aside(cx);
        }
    }

    /// Keep what is written on the side line with its run.
    fn keep_aside(&self, cx: &mut Context<Self>) {
        let side = self.session.as_ref().map(|session| &session.side);
        let input = side.and_then(|side| side.field.as_ref());
        if let (Some(input), Some(run)) = (input, &self.selected) {
            let written = input.read(cx).value();
            drafts::set(self.at(run, "ask".into()), &written, cx);
        }
    }

    fn step_of(&self, s: &Snapshot, events: &[Event], cx: &App) -> Step {
        let name = self.step_heading(s, cx).or_else(|| {
            let sections = self.sidebar_sections(s, events, cx);
            let rows = sections.into_iter().flat_map(|section| section.rows);
            rows.into_iter()
                .find(|row| row.mark == Some(Mark::Current))
                .map(|row| row.text)
        });
        Step {
            node: s.run.node.clone(),
            name: name.unwrap_or_else(|| self.workflow_name(s, cx)),
        }
    }

    fn ask_aside(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(side) = self.session.as_ref().map(|session| &session.side) else {
            return;
        };
        let (Some(true), None, Some(input)) = (side.available, &side.asking, &side.field) else {
            return;
        };
        let question = input.read(cx).value().trim().to_owned();
        let Some((s, events)) = self.on_screen().filter(|_| !question.is_empty()) else {
            return;
        };
        let context = self.side_context(s, events, cx);
        let step = self.step_of(s, events, cx);
        let cancel = Arc::new(AtomicBool::new(false));
        let reply = side_question::start(context, question.clone(), cancel.clone(), cx);
        let Some(session) = &mut self.session else {
            return;
        };
        session.side.asks += 1;
        let n = session.side.asks;
        session.side.asking = Some(Asking {
            n,
            question,
            step,
            cancel,
        });
        cx.spawn_in(window, async move |this, cx| {
            let answer = reply.await;
            _ = this.update_in(cx, |view, window, cx| view.answered(n, answer, window, cx));
        })
        .detach();
        cx.notify();
    }

    fn answered(
        &mut self,
        n: u64,
        answer: Result<String, AskError>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(side) = self.session.as_mut().map(|session| &mut session.side) else {
            return;
        };
        // Stopped, or of a run this pane no longer shows.
        if side.asking.as_ref().is_none_or(|asking| asking.n != n) {
            return;
        }
        let Some(asking) = side.asking.take() else {
            return;
        };
        let answered = answer.is_ok().then(|| asking.question.clone());
        side.kept.push(Exchange {
            n,
            question: asking.question.clone(),
            step: asking.step.clone(),
            answer,
        });
        if side.kept.len() > KEPT {
            side.kept.remove(0);
        }
        // The answered question leaves the field; anything else typed stays.
        if let Some(question) = answered {
            self.clear_aside(&question, window, cx);
        }
        self.show_exchange(Some(usize::MAX), cx);
    }

    /// Show the kept exchange at `at`, held within them, or none.
    fn show_exchange(&mut self, at: Option<usize>, cx: &mut Context<Self>) {
        if let Some(session) = &mut self.session {
            let side = &mut session.side;
            let last = side.kept.len().checked_sub(1);
            side.shown = at.zip(last).map(|(at, last)| at.min(last));
            side.scroll = ScrollHandle::new();
            cx.notify();
        }
    }

    /// The step on screen, as the thread calls it.
    pub(super) fn step_name(&self, s: &Snapshot, events: &[Event], cx: &App) -> String {
        self.step_of(s, events, cx).name
    }

    /// What the session shows of the run, as it may be sent from this
    /// computer: the engine cleans and bounds it. No changed file, run detail
    /// or folder outside the repository goes in.
    fn side_context(&self, s: &Snapshot, events: &[Event], cx: &App) -> String {
        let root = s.run.repository.as_ref().map(|repo| repo.root.as_str());
        gentle_core::side_question::context(&self.side_parts(s, events, cx), root)
    }

    /// What the run's chat is told of the step that waits. It works on the
    /// run's own machine and folder, so it gets the plan or the change whole,
    /// and not what it is told of the run anyway.
    pub(super) fn step_shown(&self, s: &Snapshot, events: &[Event], cx: &App) -> String {
        let mut parts = self.side_parts(s, events, cx);
        parts.retain(|(name, body)| {
            !matches!(*name, "Goal" | "Progress") && !body.trim().is_empty()
        });
        // Before the outputs, which can be long.
        let at = parts.len().min(2);
        let commit = field(&s.implementation["offer"], "commit");
        if s.offer().is_some()
            && self.implementation.diff.has(&s.id, commit)
            && let Some(patch) = self.implementation.patch()
        {
            let said = "The offered commit is not in the folder yet: this is its patch.";
            parts.insert(at, ("The change", format!("{said}\n{patch}")));
        }
        let sections: Vec<_> = s
            .sections()
            .iter()
            .map(|section| {
                format!(
                    "### {}\n{}",
                    field(section, "title"),
                    field(section, "body")
                )
            })
            .collect();
        if !sections.is_empty() {
            parts.insert(at, ("The plan", sections.join("\n\n")));
        }
        let parts = parts
            .into_iter()
            .map(|(name, body)| format!("## {name}\n{body}"));
        parts.collect::<Vec<_>>().join("\n\n")
    }

    /// The parts of what the session shows, the most relevant first.
    fn side_parts(&self, s: &Snapshot, events: &[Event], cx: &App) -> Vec<(&'static str, String)> {
        let step = self.step_of(s, events, cx);
        let actions = s.actions();
        let (ask, does) = self.question(s, events, &actions, cx);
        let mut now = vec![
            format!("Workflow: {}", self.workflow_name(s, cx)),
            format!("Step: {}", step.name),
            format!("State: {}", s.run.status),
        ];
        if self.poll_error.is_some() {
            now.push("The connection is lost: this is the last state received.".into());
        } else {
            now.push(format!("Asked of the person: {ask}"));
            now.extend(does);
        }
        let mut said: Vec<String> = s
            .history
            .iter()
            .flat_map(|pair| {
                [
                    format!("Question: {}", field(pair, "question")),
                    format!("Answer: {}", field(pair, "answer")),
                ]
            })
            .collect();
        said.extend(
            s.notes
                .iter()
                .map(|note| format!("Note: {}", field(note, "note"))),
        );
        let progress = self
            .sidebar_sections(s, events, cx)
            .into_iter()
            .flat_map(|section| section.rows)
            .map(|row| match row.mark {
                Some(Mark::Done) => format!("done: {}", row.text),
                Some(Mark::Current) => format!("current: {}", row.text),
                Some(Mark::Upcoming) => format!("to come: {}", row.text),
                Some(Mark::Skipped) => format!("skipped: {}", row.text),
                None => row.text,
            })
            .collect();
        vec![
            part("Now", now),
            part("Options", self.shown_options(s, cx)),
            part("Current output or offer", self.shown_output(s, events, cx)),
            part("Goal", vec![s.run.goal.clone()]),
            part("Answers and notes", said),
            part("Progress", progress),
        ]
    }

    /// The choices the current step offers, with what is ticked.
    fn shown_options(&self, s: &Snapshot, cx: &App) -> Vec<String> {
        let tick = |ticked: bool| if ticked { "[x]" } else { "[ ]" };
        let mut lines: Vec<String> = s
            .questions
            .iter()
            .map(|question| format!("Open question: {question}"))
            .collect();
        if s.current().is_some_and(|node| node.r#type == "items") {
            let ticked: Vec<_> = self.planning.ticked(cx).map(|(name, _)| name).collect();
            lines.extend(self.planning.fields.iter().map(|(input, _)| {
                let name = input.read(cx).value().to_string();
                format!("{} {name}", tick(ticked.contains(&name)))
            }));
        }
        for proposal in list(&s.optimization["proposals"]) {
            let id = field(proposal, "id");
            let ticked = tick(self.optimization.picked.contains(id));
            lines.push(format!("{ticked} {id} {}", field(proposal, "title")));
            lines.extend(
                [
                    field(proposal, "mechanism"),
                    field(proposal, "predictedGain"),
                    field(&proposal["killCriteria"], "text"),
                ]
                .into_iter()
                .filter(|said| !said.is_empty())
                .map(str::to_owned),
            );
        }
        for idea in list(&s.optimization["rejected"]) {
            let (title, reason) = (field(idea, "title"), field(idea, "reason"));
            lines.push(format!("Not offered: {title} ({reason})"));
        }
        if self.pr.key.0 == s.id {
            for reviewer in list(&self.pr.catalog["reviewers"]) {
                let key = field(reviewer, "key");
                let ticked = tick(self.pr.selected.contains(key));
                let (label, focus) = (field(reviewer, "label"), field(reviewer, "focus"));
                lines.push(format!("{ticked} {label} (key {key}): {focus}"));
            }
            lines.extend(comments(&self.pr.rows, false).into_iter().map(|comment| {
                let place = &comment["placement"];
                format!(
                    "Comment {} ({}) {} {}:{}\n{}",
                    comment["id"],
                    field(comment, "severity"),
                    field(comment, "title"),
                    field(place, "file"),
                    place["line"].as_u64().unwrap_or_default(),
                    field(comment, "body")
                )
            }));
        }
        lines
    }

    /// The offer or question on screen, then the outputs that lead the step.
    fn shown_output(&self, s: &Snapshot, events: &[Event], cx: &App) -> Vec<String> {
        let mut lines = vec![];
        if s.offer().is_some() {
            let offer = &s.implementation["offer"];
            lines.push(format!(
                "Offered commit {:.12} of phase {}",
                field(offer, "commit"),
                field(offer, "phase")
            ));
            lines.extend(
                list(&offer["results"])
                    .iter()
                    .map(|result| format!("{}: exit {}", field(result, "name"), result["code"])),
            );
            let omits = list(&offer["omits"]).iter();
            lines.extend(omits.map(|omitted| format!("Left out: {omitted}")));
        }
        let o = &s.optimization;
        if s.opt_offer().is_some() {
            let commit = field(&o["offer"], "commit");
            lines.push(format!("Offered commit {commit:.12}"));
        }
        for change in list(&o["changes"]) {
            let kept = change["kept"].as_bool();
            lines.push(format!(
                "Change {}: {} (kept: {kept:?})",
                field(change, "id"),
                field(change, "decision")
            ));
            lines.extend(list(&change["units"]).iter().map(|unit| {
                format!(
                    "{}: {} before, {} after",
                    field(unit, "name"),
                    unit["before"],
                    unit["after"]
                )
            }));
        }
        for question in [s.question(), s.opt_question()].into_iter().flatten() {
            lines.push(format!("The run asks: {}", question.reason));
        }
        let mut names = self.leading_outputs(s, events);
        let section = format!(":section{}", self.planning.section);
        if s.run.template.planning && self.artifacts.contains_key(&section) {
            names.push(section);
        }
        for name in names {
            if let Some(body) = self.artifacts.get(&name) {
                let title = name.trim_start_matches(':');
                lines.push(format!("### {title}\n{}", body.read(cx).value()));
            }
        }
        lines
    }

    /// Where the person writes a change request or a send-back note now, and
    /// whether the dock must open it first; `None` where no note exists.
    fn side_note(&self, s: &Snapshot) -> Option<(Entity<TextareaState>, bool)> {
        let cancelling = self
            .confirm
            .as_ref()
            .is_some_and(|(seq, action)| *seq == s.seq && action.ends_with("cancel"));
        if self.poll_error.is_some()
            || self.sending
            || self.failure.is_some()
            || cancelling
            || s.ended()
            || s.builds_change()
        {
            return None;
        }
        // An offer is sent back only once it was read here.
        let read = |ticket: Option<Ticket>| ticket.is_some() && self.pending == ticket;
        if !s.implementation.is_null() {
            let offered = read(s.offer());
            let asked = s.question().is_some_and(|q| q.kind != "service");
            let input = self.implementation.comment.clone();
            return input
                .filter(|_| offered || asked)
                .map(|input| (input, offered));
        }
        let o = &s.optimization;
        if !o.is_null() {
            // As the bar offers another round.
            let more = !matches!(
                (o["round"].as_u64(), o["maxRounds"].as_u64()),
                (Some(round), Some(max)) if round >= max
            );
            let opens = s.pick_list().is_some() || read(s.opt_offer()) && more;
            let unclean = s.opt_question().is_some_and(|q| q.kind == "unclean");
            let input = self.optimization.comment.clone();
            return input
                .filter(|_| opens || unclean)
                .map(|input| (input, opens));
        }
        (s.takes_note() && s.actions().contains(&"rework"))
            .then(|| self.planning.fields.first())
            .flatten()
            .map(|(input, _)| (input.clone(), true))
    }

    /// Add the answer to the note's draft, for the person to edit and send.
    fn use_in_note(&mut self, n: u64, window: &mut Window, cx: &mut Context<Self>) {
        let answer = self.session.as_ref().and_then(|session| {
            let exchange = session.side.kept.iter().find(|e| e.n == n)?;
            exchange.answer.clone().ok()
        });
        let target = self.on_screen().and_then(|(s, _)| {
            let (input, opens) = self.side_note(s)?;
            Some((input, opens.then(|| gate(s))))
        });
        let Some((answer, (input, opens))) = answer.zip(target) else {
            return;
        };
        if let Some(shown) = opens {
            self.open_note(shown, window, cx);
        }
        input.update(cx, |state, cx| {
            let written = state.value();
            let draft = match written.trim_end() {
                "" => answer,
                written => format!("{written}\n\n{answer}"),
            };
            state.set_value(draft, window, cx);
        });
        input.focus_handle(cx).focus(window, cx);
        cx.notify();
    }

    /// Escape closes the answer; the field takes the focus.
    pub(super) fn side_key(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if event.keystroke.key != "escape" || event.keystroke.modifiers.modified() {
            return;
        }
        let Some(side) = self.session.as_ref().map(|session| &session.side) else {
            return;
        };
        if side.shown.is_none() {
            return;
        }
        let input = side.field.clone();
        self.show_exchange(None, cx);
        if let Some(input) = input {
            input.focus_handle(cx).focus(window, cx);
        }
        cx.stop_propagation();
    }

    /// The exchange on show, above the decision. Its text scrolls, its
    /// buttons stay.
    pub(super) fn side_card(
        &self,
        s: &Snapshot,
        events: &[Event],
        cx: &Context<Self>,
    ) -> Option<Div> {
        let side = &self.session.as_ref()?.side;
        let at = side.shown?;
        let exchange = side.kept.get(at)?;
        let n = exchange.n;
        let small = |id: &'static str| {
            ui::tab_stop(ActionButton::new(id).copyable())
                .small()
                .ghost()
                .debug_selector(move || id.into())
        };
        let turn = |id, icon, label, to: usize| {
            small(id)
                .icon(Icon::new(icon))
                .tooltip(text(cx, label))
                .on_click(cx.listener(move |view, _, _, cx| view.show_exchange(Some(to), cx)))
        };
        let kept = side.kept.len();
        let head = h_flex()
            .gap_1()
            .min_w_0()
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(copy::label("side-title", text(cx, "sideQuestion.title"))),
            )
            .children((kept > 1).then(|| {
                h_flex()
                    .flex_none()
                    .gap_1()
                    .child(turn(
                        "side-previous",
                        IconName::ChevronLeft,
                        "sideQuestion.previous",
                        at.saturating_sub(1),
                    ))
                    .child(
                        div()
                            .debug_selector(move || format!("side-exchange-{n}"))
                            .text_xs()
                            .text_color(ui::muted())
                            .child(copy::text("side-count", format!("{}/{kept}", at + 1))),
                    )
                    .child(turn(
                        "side-next",
                        IconName::ChevronRight,
                        "sideQuestion.next",
                        at + 1,
                    ))
            }))
            .child(
                small("side-close")
                    .label(text(cx, "sideQuestion.close"))
                    .on_click(cx.listener(|view, _, _, cx| view.show_exchange(None, cx))),
            );
        let elsewhere = (exchange.step != self.step_of(s, events, cx)).then(|| {
            let step = [("{step}", exchange.step.name.clone())];
            div()
                .debug_selector(|| "side-step".into())
                .min_w_0()
                .text_xs()
                .text_color(ui::warning())
                .child(copy::text(
                    "side-about",
                    fill(cx, "sideQuestion.about", &step),
                ))
        });
        let body = match &exchange.answer {
            Ok(answer) => self.prose_or("side", n, answer, cx),
            Err(why) => {
                // Its first line says it; the rest is there to read or copy.
                let detail = literal(why.detail().unwrap_or_default());
                let mut lines = detail
                    .lines()
                    .map(str::trim)
                    .filter(|line| !line.is_empty());
                let first = lines.next().unwrap_or_default().to_owned();
                let said = text(cx, AskError::key(why)).replace("{detail}", &first);
                let notice = copy::notice("side-error", NoticeLevel::Error, said.trim_end(), cx)
                    .debug_selector(|| "side-error".into());
                let rest = lines.next().is_some().then(|| {
                    let whole = SharedString::from(detail.clone());
                    self.detail_fold(
                        format!("side-error:{n}"),
                        text(cx, "workflows.ask.errorDetails"),
                        || {
                            let words = copy::text("side-error-rest", whole.clone());
                            let well = ui::well_box().p_2().min_w_0().text_xs().child(words);
                            copy::hover("side-error-whole", well, copy::of(whole.clone()), cx)
                        },
                        cx,
                    )
                });
                v_flex()
                    .min_w_0()
                    .gap_1()
                    .child(notice)
                    .children(rest)
                    .into_any_element()
            }
        };
        // The card grows with its answer up to half of the pane; the rest of
        // the card takes about this much.
        const AROUND_REMS: f32 = 9.;
        let tall = (side.room * 0.5 - AROUND_REMS).max(2.);
        let asked = if side.room < 45. { 1.5 } else { 3. };
        let answered = exchange.answer.as_ref().ok().cloned();
        let actions = answered.map(|answer| {
            let noted = self.side_note(s).map(|_| {
                small("side-use")
                    .secondary()
                    .label(text(cx, "sideQuestion.useInNote"))
                    .on_click(
                        cx.listener(move |view, _, window, cx| view.use_in_note(n, window, cx)),
                    )
            });
            let question = exchange.question.clone();
            let said = answer.clone();
            let onward = small("side-chat")
                .secondary()
                .label(text(cx, "workflows.next.continue"))
                .on_click(
                    cx.listener(move |view, _, _, cx| view.continue_in_chat(&question, &said, cx)),
                );
            let copy = copy_button("side-copy", text(cx, "session.view.copy"), answer);
            h_flex()
                .flex_wrap()
                .gap_2()
                .children(noted)
                .child(onward)
                .child(copy)
        });
        Some(
            v_flex()
                .debug_selector(|| "side-card".into())
                .flex_none()
                .min_w_0()
                .gap_1()
                .p_2()
                .rounded_lg()
                .bg(ui::raised())
                .child(head)
                .child(
                    div()
                        .id("side-question")
                        .debug_selector(|| "side-question".into())
                        .min_w_0()
                        .max_h(rems(asked))
                        .overflow_y_scroll()
                        .text_color(ui::muted())
                        .child({
                            let asked = literal(&exchange.question);
                            let words = copy::text("side-asked", asked.clone());
                            copy::hover("side-asked-block", div().child(words), copy::of(asked), cx)
                        }),
                )
                .children(elsewhere)
                .child(
                    div()
                        .relative()
                        .min_w_0()
                        .child(
                            div()
                                .id("side-answer")
                                .debug_selector(|| "side-answer".into())
                                .min_w_0()
                                .max_h(rems(tall))
                                .overflow_y_scroll()
                                .track_scroll(&side.scroll)
                                .pr_3()
                                .child(body),
                        )
                        .child(
                            div()
                                .absolute()
                                .inset_0()
                                .child(ui::scrollbar(&side.scroll)),
                        ),
                )
                .children(actions),
        )
    }

    /// The line under the decision: what is written there goes to the run's
    /// chat, or to a quick answer here. `None` where neither can be asked.
    pub(super) fn side_line(&self, s: &Snapshot, cx: &Context<Self>) -> Option<Div> {
        let session = self.session.as_ref()?;
        let side = &session.side;
        let chat = self.chat_button(s, cx);
        // With its chat open, that is where one writes.
        let beside = chat.is_some() && self.chat_is_open(cx) && self.aside_words(cx).is_empty();
        let quick = side.available == Some(true) && !beside;
        if chat.is_none() && !quick {
            // Where no quick answer can be had, why not.
            return side.available.map(|_| {
                div()
                    .debug_selector(|| "side-unavailable".into())
                    .flex_none()
                    .min_w_0()
                    .text_xs()
                    .text_color(ui::muted())
                    .child(copy::text(
                        "side-unavailable",
                        text(cx, AskError::key(&AskError::Unavailable)),
                    ))
            });
        }
        let input = side.field.as_ref()?;
        let empty = input.read(cx).value().trim().is_empty();
        let asking = side.asking.is_some();
        let label = text(cx, "workflows.ask.placeholder");
        let framed = ui::field()
            .id("side-field")
            .debug_selector(|| "side-field".into())
            .aria_label(label)
            .flex_1()
            .min_w(rems(if chat.is_some() { 8. } else { 12. }))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(Input::new(input).appearance(false).small()),
            );
        // A short pane keeps to the line and what it asks.
        let tall = side.room >= 45.;
        let ask = (quick && (tall || chat.is_none())).then(|| {
            // The only way to ask where the run has no chat.
            let main = chat.is_none();
            let label = match main {
                true => "sideQuestion.ask",
                false => "workflows.ask.quick",
            };
            ui::tab_stop(ActionButton::new("side-ask").copyable())
                .small()
                .when(!main, |b| b.ghost())
                .debug_selector(|| "side-ask".into())
                .label(text(cx, label))
                .tooltip(text(cx, "sideQuestion.help"))
                .loading(asking)
                .disabled(empty || asking)
                .on_click(cx.listener(|view, _, window, cx| view.ask_aside(window, cx)))
        });
        let stop = asking.then(|| {
            ui::tab_stop(ActionButton::new("side-stop").copyable())
                .small()
                .debug_selector(|| "side-stop".into())
                .label(text(cx, "sideQuestion.stop"))
                .on_click(cx.listener(|view, _, _, cx| {
                    if let Some(session) = &mut view.session {
                        session.side.asking = None;
                        cx.notify();
                    }
                }))
        });
        let kept = side.kept.len();
        let earlier = (side.shown.is_none() && kept > 0).then(|| {
            let n = [("{n}", kept.to_string())];
            ui::tab_stop(ActionButton::new("side-earlier").copyable())
                .small()
                .ghost()
                .debug_selector(|| "side-earlier".into())
                .label(fill(cx, "sideQuestion.earlier", &n))
                .on_click(cx.listener(|view, _, _, cx| view.show_exchange(Some(usize::MAX), cx)))
        });
        let suggested = self.suggestions(s, cx).filter(|_| tall);
        let line = h_flex()
            .flex_wrap()
            .gap_2()
            .min_w_0()
            .children((!beside).then_some(framed))
            .children(chat)
            .children(ask)
            .children(stop)
            .children(earlier);
        Some(
            v_flex()
                .flex_none()
                .min_w_0()
                .gap_1()
                .child(line)
                .children(suggested),
        )
    }

    #[cfg(test)]
    pub(super) fn aside_draft(&self, cx: &App) -> String {
        let side = self.session.as_ref().map(|session| &session.side);
        let input = side.and_then(|side| side.field.as_ref());
        input.map_or_else(String::new, |input| input.read(cx).value().to_string())
    }

    #[cfg(test)]
    pub(super) fn aside_focused(&self, window: &Window, cx: &App) -> bool {
        let side = self.session.as_ref().map(|session| &session.side);
        let input = side.and_then(|side| side.field.as_ref());
        input.is_some_and(|input| input.focus_handle(cx).is_focused(window))
    }
}
