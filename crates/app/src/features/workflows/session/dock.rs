//! The decision dock: what is asked, in words, and the buttons that answer it.
//! Every button is the Workflows screen's own, so what is sent, what is asked
//! twice and what is refused stay the same.
use super::super::view::{drives_itself, fill};
use super::thread::READABLE_REMS;
use super::*;
use super::{GIVES_WAY, Session};
use crate::shared::{button::ActionButton, copy, language::text, ui};
use gentle_core::transcript::NoticeLevel;
use gentle_core::workflows::read::{first_line, unreadable_answer};
use gentle_core::workflows::{field, list, literal, sidebar::*};
use gpui_kit::component::scroll::ScrollbarMode;
use gpui_kit::component::{h_flex, input::Textarea, v_flex};

/// The least a side question's answer keeps in a short pane.
const ANSWER_REMS: f32 = 4.;

/// How a gate's note is written.
#[derive(Clone, Copy, PartialEq)]
pub(in crate::features::workflows) enum Note {
    /// The Workflows screen: the field sits in the run and its button sends.
    Inline,
    /// The dock: a button opens the field.
    Closed,
    /// The field is open in the dock, and sending it is the main action.
    Open,
}

/// The actions a dock can show, the main one first. Pause and cancel are in
/// the header's menu.
const DECISIONS: [&str; 14] = [
    "runs.continue",
    "answers.submit",
    "confirmed",
    "approved",
    "continue",
    "publish",
    "runs.publish",
    "review.reconcile",
    "runs.resume",
    "runs.step",
    "runs.retry",
    "rework",
    "skip",
    "rejected",
];

/// The gate on screen: a note opened for another one stays closed.
pub(super) fn gate(s: &Snapshot) -> String {
    [
        s.id.as_str(),
        s.run.node.as_str(),
        field(&s.implementation["offer"], "commit"),
        field(&s.optimization, "list"),
        field(&s.optimization["offer"], "commit"),
    ]
    .join("\u{1f}")
}

/// A step that has no tries left.
pub(super) fn spent_tries(n: u64, cx: &App) -> String {
    fill(
        cx,
        "workflows.session.spentTries",
        &[("{n}", n.to_string())],
    )
}

/// Another machine is named.
fn unreachable(machine: Option<&str>, cx: &App) -> String {
    match machine {
        Some(machine) => fill(
            cx,
            "workflows.session.unreachableAt",
            &[("{machine}", literal(machine))],
        ),
        None => text(cx, "workflows.session.unreachable"),
    }
}

/// What answering with the route `on` of the current step does, when the
/// template says where it leads.
fn leads(s: &Snapshot, on: &str, to: &'static str, ends: &'static str, cx: &App) -> Option<String> {
    let next = s.current()?.next.get(on)?;
    Some(match s.run.template.phases().find(|n| n.id == *next) {
        Some(step) => fill(cx, to, &[("{step}", literal(&step.name()))]),
        None => text(cx, ends),
    })
}

fn stopped(s: &Snapshot, cx: &App) -> Option<String> {
    if s.reason.as_deref() == Some("operator pause") {
        return Some(text(cx, "workflows.session.youPaused"));
    }
    // The run's page has the rest of a long one.
    let (reason, _) = first_line(s.reason.as_deref()?);
    Some(format!(
        "{}: {}",
        text(cx, "workflows.stopped"),
        literal(&reason)
    ))
}

impl Session {
    /// What another gate says, and an opened note, start at their top.
    pub(super) fn follow_gate(&mut self, s: &Snapshot) {
        let at = gate(s);
        let at = (at.clone(), self.noting.as_deref() == Some(&at));
        if self.docked.0 != at {
            self.docked = (at, Default::default());
        }
    }
}

impl WorkflowsView {
    pub(in crate::features::workflows) fn note(&self, s: &Snapshot) -> Note {
        match &self.session {
            None => Note::Inline,
            Some(session) if session.noting.as_deref() == Some(&gate(s)) => Note::Open,
            Some(_) => Note::Closed,
        }
    }

    pub(in crate::features::workflows) fn close_note(&mut self) {
        if let Some(session) = &mut self.session {
            session.noting = None;
        }
    }

    /// Opens the note of the gate on screen. It sends nothing.
    pub(in crate::features::workflows) fn note_opener(
        &self,
        s: &Snapshot,
        label: &'static str,
        cx: &Context<Self>,
    ) -> ActionButton {
        let shown = gate(s);
        ActionButton::new("session-changes")
            .copyable()
            .small()
            .debug_selector(|| "session-changes".into())
            .label(text(cx, label))
            .disabled(self.sending || self.failure.is_some() || self.poll_error.is_some())
            .on_click(cx.listener(move |view, _, window, cx| {
                view.open_note(shown.clone(), window, cx);
            }))
    }

    /// Open the note of the gate `shown` and focus its field.
    pub(super) fn open_note(&mut self, shown: String, window: &mut Window, cx: &mut Context<Self>) {
        let field = self
            .implementation
            .comment
            .as_ref()
            .filter(|_| self.shows(|s| !s.implementation.is_null()))
            .or(self
                .optimization
                .comment
                .as_ref()
                .filter(|_| self.shows(|s| !s.optimization.is_null())))
            .or(self.planning.fields.first().map(|(field, _)| field))
            .cloned();
        if let Some(session) = &mut self.session {
            session.noting = Some(shown);
        }
        if let Some(field) = field {
            field.focus_handle(cx).focus(window, cx);
        }
        cx.notify();
    }

    fn shows(&self, what: impl Fn(&Snapshot) -> bool) -> bool {
        let detail = self.page.as_ref().and_then(|p| p.detail.as_ref());
        detail.is_some_and(|(s, _)| what(s))
    }

    /// The field the gate on screen takes, in the dock.
    fn note_field(&self, s: &Snapshot, note: Note, cx: &Context<Self>) -> Option<Div> {
        if s.builds_change() {
            return None;
        }
        let open = note == Note::Open;
        if !s.implementation.is_null() {
            return if open && s.offer().is_some() {
                Some(self.comment_box("workflows.implSendBackHint", cx))
            } else {
                s.question()
                    .filter(|q| q.kind != "service")
                    .map(|_| self.comment_box("workflows.implRetryHint", cx))
            };
        }
        if !s.optimization.is_null() {
            let hint = if open && s.pick_list().is_some() {
                "workflows.optListHint"
            } else if open && s.opt_offer().is_some() {
                "workflows.optAnotherHint"
            } else if s.opt_question().is_some_and(|q| q.kind == "unclean") {
                "workflows.optRetryHint"
            } else {
                return None;
            };
            return Some(self.opt_comment(hint, cx));
        }
        let (field, _) = self.planning.fields.first()?;
        let help = text(cx, "workflows.session.noteHelp");
        (open && s.takes_note()).then(|| {
            v_flex()
                .min_w_0()
                .gap_1()
                .child(
                    div()
                        .debug_selector(|| "session-note-help".into())
                        .text_color(ui::muted())
                        .child(copy::text("note-help", help.clone())),
                )
                .child(
                    div()
                        .id("workflow-note")
                        .debug_selector(|| "workflow-note".into())
                        .aria_label(help)
                        .min_w_0()
                        .child(Textarea::new(field).w_full()),
                )
        })
    }

    /// What is asked, and what the main answer does where that is certain,
    /// after why no changes can be asked for, where they cannot.
    pub(super) fn question(
        &self,
        s: &Snapshot,
        events: &[Event],
        offered: &[&str],
        cx: &App,
    ) -> (String, Option<String>) {
        let (ask, does) = self.asked_of(s, events, offered, cx);
        let spent = s
            .spent_rework()
            .filter(|_| s.run.status == "waiting_approval");
        let Some(n) = spent else {
            return (ask, does);
        };
        let why: Vec<_> = [Some(spent_tries(n, cx)), does]
            .into_iter()
            .flatten()
            .collect();
        (ask, Some(why.join(" ")))
    }

    fn asked_of(
        &self,
        s: &Snapshot,
        events: &[Event],
        offered: &[&str],
        cx: &App,
    ) -> (String, Option<String>) {
        let ask = |key| text(cx, key);
        let say = |key| Some(text(cx, key));
        let nothing = || ask("workflows.session.askNothing");
        if s.builds_change() {
            return (nothing(), say("workflows.optChild"));
        }
        if s.ended() {
            return (ask("workflows.session.whatNext"), None);
        }
        // With a note open, the question is about that answer.
        if self.note(s) == Note::Open {
            if s.offer().is_some() {
                return (ask("workflows.session.whatChanges"), None);
            }
            if s.pick_list().is_some() {
                return (ask("workflows.session.askNextList"), None);
            }
            if s.opt_offer().is_some() {
                return (ask("workflows.session.askAnother"), None);
            }
            if s.takes_note() {
                return (
                    ask("workflows.session.whatChanges"),
                    self.follows(s, "rework", cx),
                );
            }
        }
        if s.gate("choose") {
            let reason = self.pr.blocked(cx).map(|key| text(cx, key));
            return (ask("workflows.session.askReviewers"), reason);
        }
        if s.gate("review") {
            let key = if s.local() {
                "workflows.session.askFinish"
            } else if self.pending.is_some() {
                "workflows.session.askPost"
            } else {
                "workflows.session.askReview"
            };
            return (ask(key), None);
        }
        if s.question().is_some() || s.opt_question().is_some() {
            return (ask("workflows.implQuestion"), None);
        }
        if let Some(ticket) = s.offer() {
            let does = if self.pending.as_ref() == Some(&ticket) {
                "workflows.session.offerApprove"
            } else {
                "workflows.session.offerRead"
            };
            return (ask("workflows.session.askOffer"), say(does));
        }
        if s.pick_list().is_some() {
            let proposals = list(&s.optimization["proposals"]);
            let picked = proposals
                .iter()
                .any(|p| self.optimization.picked.contains(field(p, "id")));
            let does = (!proposals.is_empty()).then(|| {
                text(
                    cx,
                    if picked {
                        "workflows.session.pickNext"
                    } else {
                        "workflows.session.tickOne"
                    },
                )
            });
            return (ask("workflows.session.askPick"), does);
        }
        if let Some(ticket) = s.opt_offer() {
            let does = if self.pending.as_ref() == Some(&ticket) {
                "workflows.session.optOfferApprove"
            } else {
                "workflows.session.optOfferRead"
            };
            return (ask("workflows.session.askOptOffer"), say(does));
        }
        let has = |action| offered.contains(&action);
        if has("answers.submit") {
            (ask("workflows.session.askAnswers"), self.goes_on(s, cx))
        } else if has("confirmed") {
            // Why the ticked topics cannot be confirmed, or where it leads.
            let does = if self.planning.ticked(cx).next().is_none() {
                say("workflows.session.pickTopic")
            } else if self.planning.params(s, "confirmed", cx).is_none() {
                let max = s.current().and_then(|n| n.max.as_u64()).unwrap_or(0);
                Some(text(cx, "workflows.invalidTopics").replace("{n}", &max.to_string()))
            } else {
                self.goes_on(s, cx).or_else(|| {
                    leads(
                        s,
                        "confirmed",
                        "workflows.session.confirmMoves",
                        "workflows.session.confirmEnds",
                        cx,
                    )
                })
            };
            (ask("workflows.session.askTopics"), does)
        } else if has("approved") {
            let does = self.follows(s, "approved", cx);
            (ask("workflows.session.askApprove"), does)
        } else if has("continue") {
            (
                ask("workflows.session.askRounds"),
                say("workflows.exhausted"),
            )
        } else if has("publish") {
            (
                ask("workflows.session.askPublish"),
                say("workflows.session.publishDoes"),
            )
        } else if has("rejected") || has("rework") || s.spent_rework().is_some() {
            (ask("workflows.session.askDecide"), None)
        } else if has("runs.publish") || has("review.reconcile") {
            (ask("workflows.session.askReconcile"), stopped(s, cx))
        } else if has("runs.resume") {
            (ask("workflows.session.askResume"), stopped(s, cx))
        } else if has("runs.retry") {
            // The engine's words for it go below, as a detail.
            let unread = s.reason.as_deref().is_some_and(unreadable_answer);
            let does = match unread {
                true => say("workflows.session.unread"),
                false => stopped(s, cx),
            };
            (ask("workflows.session.askRetry"), does)
        } else if has("runs.step") && s.current().is_some_and(|n| n.r#type == "pull-request") {
            (ask("workflows.session.askRead"), say("workflows.noTurn"))
        } else if has("runs.step") || has("runs.continue") {
            (ask("workflows.session.askStep"), None)
        } else if s.run.status == "paused" {
            let asks = match s.spent_tries() {
                Some(n) => spent_tries(n, cx),
                None => ask("workflows.session.askPaused"),
            };
            (asks, stopped(s, cx))
        } else {
            (nothing(), self.what_follows(s, events, cx))
        }
    }

    /// What approving, or asking for changes, does: the run goes on by itself
    /// where an agent comes next, else where it leads.
    fn follows(&self, s: &Snapshot, on: &str, cx: &App) -> Option<String> {
        let approves = on == "approved";
        let (goes, moves, ends) = match approves {
            true => (
                "workflows.approveContinues",
                "workflows.session.approveMoves",
                "workflows.session.approveEnds",
            ),
            false => (
                "workflows.changesContinue",
                "workflows.session.sendMoves",
                "workflows.session.sendEnds",
            ),
        };
        let next = s.current()?.next.get(on)?;
        let mut phases = s.run.template.phases();
        let agent =
            phases.any(|n| n.id == *next && matches!(n.r#type.as_str(), "agent" | "fanout"));
        match agent {
            true => Some(text(cx, goes)),
            false => leads(s, on, moves, ends, cx),
        }
    }

    fn what_follows(&self, s: &Snapshot, events: &[Event], cx: &App) -> Option<String> {
        if s.upcoming() == Upcoming::default() {
            return None;
        }
        // A driven run words its stages as to come; a template's next step is
        // the one on its way ahead.
        let next = if drives_itself(s) {
            s.steps(events)
                .into_iter()
                .find(|step| step.mark == Mark::Upcoming)
                .map(|step| step.label)
        } else {
            s.upcoming().steps.into_iter().next()
        };
        Some(match next {
            Some(step) => {
                let step = match step {
                    Label::Key(key) => text(cx, key),
                    Label::Name(name) => name,
                };
                fill(cx, "workflows.session.next", &[("{step}", step)])
            }
            None if !drives_itself(s) => text(cx, s.upcoming().lead),
            None => return None,
        })
    }

    /// Records the height of one of the dock's two fixed parts.
    fn measure_dock(part: usize, cx: &Context<Self>) -> impl IntoElement + use<> {
        let weak = cx.entity().downgrade();
        canvas(
            move |bounds, window, cx| {
                _ = weak.update(cx, |view, cx| {
                    if let Some(session) = &mut view.session
                        && session.fixed[part] != bounds.size.height
                    {
                        session.fixed[part] = bounds.size.height;
                        cx.notify();
                        window.on_next_frame(|window, _| window.refresh());
                    }
                });
            },
            |_, _, _, _| {},
        )
        .absolute()
        .inset_0()
    }

    pub(super) fn dock(
        &self,
        s: &Snapshot,
        events: &[Event],
        rem: Pixels,
        cx: &Context<Self>,
    ) -> Div {
        let note = self.note(s);
        let cancelling = self
            .confirm
            .as_ref()
            .filter(|(seq, action)| *seq == s.seq && action.ends_with("cancel"))
            .map(|(_, action)| action.as_str());
        let mut info: Vec<Div> = vec![];
        let mut detail = None;
        let mut said = vec![];
        let mut actions = v_flex()
            .debug_selector(|| "workflow-actions".into())
            .flex_none()
            .min_w_0()
            .gap_2();
        let mut row = h_flex().flex_wrap().gap_2();
        let (ask, does) = if let Some(error) = &self.poll_error {
            let said = self.say(error, cx);
            info.push(
                copy::notice("workflow-connection", NoticeLevel::Warning, &said, cx)
                    .debug_selector(|| "workflow-connection".into()),
            );
            info.extend(self.unsure_notice(cx));
            // Only reads again: nothing that failed is sent from here.
            row = row.child(
                ActionButton::new("session-retry")
                    .copyable()
                    .small()
                    .primary()
                    .debug_selector(|| "session-retry".into())
                    .label(text(cx, "workflows.retry"))
                    .on_click(cx.listener(|view, _, _, cx| view.refresh(cx))),
            );
            (
                unreachable(self.host.name(cx).as_deref(), cx),
                Some(text(cx, "workflows.session.lastState")),
            )
        } else if let Some(action) = cancelling {
            row = row
                .children(self.action_button(s, action, cx).map(ActionButton::danger))
                .children(self.keep_button(s, cx));
            (text(cx, "workflows.session.askCancel"), None)
        } else {
            info.extend(self.trouble(cx));
            info.extend(self.note_field(s, note, cx));
            let (words, rows) = self.gate_bars(s, note, cx);
            said = words;
            actions = actions.children(rows);
            let offered = s.actions();
            let shown: Vec<&str> = DECISIONS
                .into_iter()
                .filter(|action| offered.contains(action))
                .collect();
            let writing = note == Note::Open && s.takes_note() && shown.contains(&"rework");
            if writing {
                row = row.children(self.send_changes(s, cx).map(ActionButton::primary));
            }
            let mut main = !writing;
            for action in &shown {
                if *action == "rework" && writing {
                    continue;
                }
                // Where the note is optional, one press goes without it and
                // another button writes it.
                let optional = *action == "rework" && s.takes_note() && !s.requires_note();
                let button = if *action == "rework" && s.requires_note() {
                    Some(self.note_opener(s, "workflows.rework", cx))
                } else if optional && s.changes_were_requested() {
                    let label = text(cx, "workflows.session.fixPoints");
                    self.action_button(s, action, cx).map(|b| b.label(label))
                } else if *action == "confirmed" {
                    let label = self.topics_label(cx);
                    self.action_button(s, action, cx).map(|b| b.label(label))
                } else {
                    self.action_button(s, action, cx)
                };
                if let Some(button) = button {
                    row = row.child(if main { button.primary() } else { button });
                    main = false;
                }
                if optional {
                    row = row.child(self.note_opener(s, "workflows.session.addNote", cx));
                }
            }
            if writing {
                row = row.child(
                    ActionButton::new("session-back")
                        .copyable()
                        .small()
                        .ghost()
                        .debug_selector(|| "session-back".into())
                        .label(text(cx, "workflows.back"))
                        .on_click(cx.listener(|view, _, _, cx| {
                            view.close_note();
                            cx.notify();
                        })),
                );
            }
            row = row.children(self.keep_button(s, cx));
            detail = s
                .reason
                .as_deref()
                .filter(|reason| shown.contains(&"runs.retry") && unreadable_answer(reason))
                .map(|reason| literal(&first_line(reason).0));
            self.question(s, events, &shown, cx)
        };
        let estimate = (self.poll_error.is_none() && s.actions().contains(&"runs.continue"))
            .then(|| self.estimate_line(s, cx))
            .flatten();
        // What the decision rests on: it scrolls, under a bar that stays in
        // sight, and the buttons never leave.
        let access = (!s.optimization.is_null() && !s.ended()).then(|| {
            // What running these changes may do, at the moment of deciding.
            let said = text(cx, "workflows.optAccess");
            copy::notice("session-notice", NoticeLevel::Warning, &said, cx)
                .flex_none()
                .debug_selector(|| "session-notice".into())
        });
        let warned = access.is_some() || !said.is_empty();
        let least = if warned { 3. } else { 1.25 };
        let does = does.map(|does| {
            div()
                .debug_selector(|| "session-consequence".into())
                .flex_none()
                .min_w_0()
                .text_color(ui::muted())
                .child(
                    div()
                        .id("session-consequence-text")
                        .debug_selector(|| "session-consequence-text".into())
                        .role(Role::Label)
                        .aria_label(does.clone())
                        .child(copy::text("consequence", does)),
                )
                .into_any_element()
        });
        let info: Vec<_> = info
            .into_iter()
            .map(IntoElement::into_any_element)
            .collect();
        let mut words: Vec<AnyElement> = does.into_iter().collect();
        words.extend(detail.map(|reason| {
            div()
                .debug_selector(|| "session-reason".into())
                .flex_none()
                .min_w_0()
                .text_xs()
                .text_color(ui::muted())
                .child(copy::text("reason", reason))
                .into_any_element()
        }));
        words.extend(access.map(IntoElement::into_any_element));
        words.extend(said);
        // A note being written, or what went wrong, comes first.
        if note == Note::Open || self.failure.is_some() {
            words.splice(..0, info);
        } else {
            words.extend(info);
        }
        // A side question's answer is read above the decision and gives way
        // before it.
        let answer = self.side_card(s, events, cx).map(|answer| {
            div()
                .id("side-answer")
                .min_w_0()
                .min_h(rems(ANSWER_REMS))
                .overflow_y_scroll()
                .child(answer)
        });
        let scroll = self.session.as_ref().map(|session| &session.docked.1);
        let words = scroll.filter(|_| !words.is_empty()).map(|scroll| {
            div()
                .relative()
                .flex()
                .flex_col()
                .min_w_0()
                .min_h(rems(least))
                .child(
                    v_flex()
                        .id("session-dock-text")
                        .debug_selector(|| "session-dock-text".into())
                        .min_w_0()
                        .min_h_0()
                        .max_h(rems(16.))
                        .overflow_y_scroll()
                        .track_scroll(scroll)
                        .gap_2()
                        .pr_3()
                        .children(words),
                )
                .child(
                    div()
                        .absolute()
                        .inset_0()
                        .child(ui::scrollbar(scroll).mode(ScrollbarMode::Always)),
                )
        });
        // The question, the buttons, a little of the words, and the space
        // around them: below this the thread gives way instead.
        let floor = self.session.as_ref().and_then(|session| {
            let [ask, buttons, line] = session.fixed;
            let around = if words.is_some() { least + 0.5 } else { 0. }
                + if answer.is_some() {
                    ANSWER_REMS + 0.5
                } else {
                    0.
                }
                + 3.25;
            (buttons > px(0.)).then(|| ask + buttons + line + rem * around + px(2.))
        });
        let card = ui::card()
            .min_h_0()
            .debug_selector(|| "session-dock".into())
            .w_full()
            .max_w(rems(READABLE_REMS))
            .mx_auto()
            .min_w_0()
            .p_3()
            .gap_2()
            .text_sm()
            .text_color(ui::fg())
            .children(answer)
            .child(
                div()
                    .debug_selector(|| "session-ask".into())
                    .relative()
                    .flex_none()
                    .min_w_0()
                    .text_base()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(copy::text("ask", ask))
                    .child(Self::measure_dock(0, cx)),
            )
            .children(words)
            .child(
                actions
                    .relative()
                    .child(row)
                    .children(estimate)
                    .child(Self::measure_dock(1, cx)),
            );
        // Under the decision, which neither feeds: a side question while the
        // run goes, and the run's chat.
        let aside = (!super::next::finished(s))
            .then(|| self.side_line(s, cx))
            .flatten();
        let next = self.next_line(s, cx);
        let card = card.children((aside.is_some() || next.is_some()).then(|| {
            v_flex()
                .relative()
                .flex_none()
                .min_w_0()
                .gap_2()
                .children(aside)
                .children(next)
                .child(Self::measure_dock(2, cx))
        }));
        // The gap keeps the scrolling thread off the dock.
        let mut dock = v_flex()
            .min_h(floor.unwrap_or_default())
            .min_w_0()
            .px_4()
            .pt_2()
            .pb_3()
            .on_key_down(cx.listener(Self::side_key))
            .child(card);
        // In a short pane the dock's words give way first, then the thread.
        dock.style().flex_shrink = Some(GIVES_WAY);
        dock
    }

    /// "Confirm 2 topics", by the ticked ones.
    fn topics_label(&self, cx: &App) -> String {
        let ticked = self.planning.ticked(cx).count();
        let key = match ticked {
            0 => "workflows.session.confirmNone",
            1 => "workflows.session.confirmOne",
            _ => "workflows.session.confirmMany",
        };
        text(cx, key).replace("{n}", &ticked.to_string())
    }

    /// The send-back of a gate that requires a note.
    fn send_changes(&self, s: &Snapshot, cx: &Context<Self>) -> Option<ActionButton> {
        Some(
            self.action_button(s, "rework", cx)?
                .label(text(cx, "workflows.session.sendChanges")),
        )
    }
}
