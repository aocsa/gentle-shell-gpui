//! The decision dock: what is asked, in words, and the buttons that answer it.
//! Every button is the Workflows screen's own, so what is sent, what is asked
//! twice and what is refused stay the same.
use super::super::view::{drives_itself, fill, message};
use super::thread::READABLE_REMS;
use super::*;
use crate::shared::{button::ActionButton, language::text, ui};
use gentle_core::transcript::NoticeLevel;
use gentle_core::workflows::{field, list, literal, sidebar::*};
use gpui_kit::component::{h_flex, input::Textarea, v_flex};
use gpui_kit::prelude::FluentBuilder as _;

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

/// The machine is named once runs can be on another one.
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
        Some(step) => fill(cx, to, &[("{step}", literal(step.name()))]),
        None => text(cx, ends),
    })
}

fn stopped(s: &Snapshot, cx: &App) -> Option<String> {
    let reason = s.reason.as_deref()?;
    Some(format!(
        "{}: {}",
        text(cx, "workflows.stopped"),
        literal(reason)
    ))
}

impl WorkflowsView {
    fn note(&self, s: &Snapshot) -> Note {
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
        (open && s.requires_note()).then(|| {
            v_flex()
                .min_w_0()
                .gap_1()
                .child(
                    div()
                        .debug_selector(|| "session-note-help".into())
                        .text_color(ui::muted())
                        .child(help.clone()),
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

    /// What is asked, and what the main answer does where that is certain.
    pub(super) fn question(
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
            return (nothing(), say("workflows.session.nextNone"));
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
            if s.requires_note() {
                let does = leads(
                    s,
                    "rework",
                    "workflows.session.sendMoves",
                    "workflows.session.sendEnds",
                    cx,
                );
                return (ask("workflows.session.whatChanges"), does);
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
            (ask("workflows.session.askAnswers"), None)
        } else if has("confirmed") {
            // Why the ticked topics cannot be confirmed, or where it leads.
            let does = if self.planning.ticked(cx).next().is_none() {
                say("workflows.session.pickTopic")
            } else if self.planning.params(s, "confirmed", cx).is_none() {
                let max = s.current().and_then(|n| n.max.as_u64()).unwrap_or(0);
                Some(text(cx, "workflows.invalidTopics").replace("{n}", &max.to_string()))
            } else {
                leads(
                    s,
                    "confirmed",
                    "workflows.session.confirmMoves",
                    "workflows.session.confirmEnds",
                    cx,
                )
            };
            (ask("workflows.session.askTopics"), does)
        } else if has("approved") {
            let does = leads(
                s,
                "approved",
                "workflows.session.approveMoves",
                "workflows.session.approveEnds",
                cx,
            );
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
        } else if has("rejected") || has("rework") {
            (ask("workflows.session.askDecide"), None)
        } else if has("runs.publish") || has("review.reconcile") {
            (ask("workflows.session.askReconcile"), stopped(s, cx))
        } else if has("runs.resume") {
            (ask("workflows.session.askResume"), stopped(s, cx))
        } else if has("runs.retry") {
            (ask("workflows.session.askRetry"), stopped(s, cx))
        } else if has("runs.step") && s.current().is_some_and(|n| n.r#type == "pull-request") {
            (ask("workflows.session.askRead"), say("workflows.noTurn"))
        } else if has("runs.step") || has("runs.continue") {
            (ask("workflows.session.askStep"), None)
        } else if s.run.status == "paused" {
            (ask("workflows.session.askPaused"), stopped(s, cx))
        } else {
            (nothing(), self.what_follows(s, events, cx))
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

    pub(super) fn dock(&self, s: &Snapshot, events: &[Event], cx: &Context<Self>) -> Div {
        let note = self.note(s);
        let cancelling = self
            .confirm
            .as_ref()
            .filter(|(seq, action)| *seq == s.seq && action.ends_with("cancel"))
            .map(|(_, action)| action.as_str());
        let mut info: Vec<Div> = vec![];
        let mut actions = v_flex()
            .debug_selector(|| "workflow-actions".into())
            .flex_none()
            .min_w_0()
            .gap_2();
        let mut row = h_flex().flex_wrap().gap_2();
        let (ask, does) = if let Some(error) = &self.poll_error {
            info.push(
                ui::notice_card(NoticeLevel::Warning, &message(error, cx))
                    .debug_selector(|| "workflow-connection".into()),
            );
            // Only reads again: nothing that failed is sent from here.
            row = row.child(
                ActionButton::new("session-retry")
                    .small()
                    .primary()
                    .debug_selector(|| "session-retry".into())
                    .label(text(cx, "workflows.retry"))
                    .on_click(cx.listener(|view, _, _, cx| view.refresh(cx))),
            );
            (
                unreachable(None, cx),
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
            actions = self.gate_bars(actions, s, note, cx);
            let offered = s.actions();
            let shown: Vec<&str> = DECISIONS
                .into_iter()
                .filter(|action| offered.contains(action))
                .collect();
            let writing = note == Note::Open && s.requires_note() && shown.contains(&"rework");
            if writing {
                row = row.children(self.send_changes(s, cx).map(ActionButton::primary));
            }
            let mut main = !writing;
            for action in &shown {
                let button = if *action == "rework" && s.requires_note() {
                    if writing {
                        continue;
                    }
                    Some(self.note_opener(s, "workflows.rework", cx))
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
            }
            if writing {
                row = row.child(
                    ActionButton::new("session-back")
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
            self.question(s, events, &shown, cx)
        };
        let estimate = (self.poll_error.is_none() && s.actions().contains(&"runs.continue"))
            .then(|| self.estimate_line(s, cx))
            .flatten();
        let card = ui::card()
            .debug_selector(|| "session-dock".into())
            .w_full()
            .max_w(rems(READABLE_REMS))
            .mx_auto()
            .min_w_0()
            .p_3()
            .gap_2()
            .text_sm()
            .text_color(ui::fg())
            // A side question's answer is read above the decision.
            .children(self.side_card(s, events, cx))
            .child(
                div()
                    .debug_selector(|| "session-ask".into())
                    .min_w_0()
                    .text_base()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(ask),
            )
            .children(does.map(|does| {
                div()
                    .id("session-consequence")
                    .debug_selector(|| "session-consequence".into())
                    .min_w_0()
                    .max_h(rems(4.))
                    .overflow_y_scroll()
                    .text_color(ui::muted())
                    .child(does)
            }))
            // What running these changes may do, at the moment of deciding.
            .children((!s.optimization.is_null() && !s.ended()).then(|| {
                ui::notice_card(NoticeLevel::Warning, &text(cx, "workflows.optAccess"))
                    .flex_none()
                    .debug_selector(|| "session-notice".into())
            }))
            .when(!info.is_empty(), |card| {
                // What is written or explained scrolls; the buttons stay.
                card.child(
                    v_flex()
                        .id("session-dock-info")
                        .min_w_0()
                        .max_h(rems(8.))
                        .overflow_y_scroll()
                        .gap_2()
                        .children(info),
                )
            })
            .child(actions.child(row).children(estimate));
        // The side-question line, under the decision, which it never feeds.
        let card = card.children(self.side_line(cx));
        // The gap keeps the scrolling thread off the dock.
        div()
            .flex_none()
            .min_w_0()
            .px_4()
            .pt_2()
            .pb_3()
            .on_key_down(cx.listener(Self::side_key))
            .child(card)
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
