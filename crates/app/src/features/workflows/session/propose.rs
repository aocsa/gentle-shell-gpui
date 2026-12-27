//! What the run's chat proposes for the step that waits: a card in the chat,
//! drawn here because the run knows its step and its fields. Only a press of
//! the person acts, and by the same paths as the run's own buttons.
use super::super::view::message;
use super::dock::{gate, spent_tries};
use super::document::no_image;
use super::*;
use gentle_core::workflows::implementation::valid_feedback;
use gentle_core::workflows::nesting::nests_too_deep;
use gentle_core::workflows::options::asked;
use gentle_core::workflows::review::comments;
use gentle_core::workflows::step::{Edit, Proposal, Step, Takes, revisions, unmade};
use gentle_core::workflows::{complete, field, list, valid_topics};
use gpui_kit::component::text::TextView;
use std::collections::{BTreeMap, BTreeSet, VecDeque};

/// The most of a question shown over its answer, in characters.
const ASKED_CHARS: usize = 140;

/// What a card can do now.
#[derive(Default)]
struct Offer {
    /// The button that sends it, and whether it can be pressed.
    send: Option<(String, bool)>,
    /// The button that puts it in the step's own fields.
    edit: Option<&'static str>,
    /// Why it cannot be sent as it is.
    why: Option<String>,
}

/// A line of the card: what it is about, and what is proposed.
type Row = (Option<String>, String);

/// A card the person sent something of.
struct Used {
    card: Proposal,
    /// The step it was sent at, without what its comments add to its name.
    base: String,
    /// All it sends was taken.
    sent: bool,
    /// The changes to comments it was asked to make, by their place, those
    /// the service took, and the revisions they are good for.
    asked: BTreeSet<usize>,
    made: BTreeSet<usize>,
    then: BTreeMap<u64, u64>,
    /// Why its last change to a comment was not taken.
    failed: Option<String>,
}

#[derive(Default)]
pub(super) struct Cards {
    used: Vec<Used>,
    /// Which card the request on its way is of, and which change of it.
    sending: Option<(usize, Option<usize>)>,
    /// Changes to comments still to be made, one after another.
    queue: VecDeque<usize>,
    /// Counted up as a card changes, for the chat to draw it again.
    pub(super) changed: u64,
}

impl Cards {
    /// The pane shows another run: what was left to change is not made.
    pub(super) fn leave(&mut self) {
        self.queue.clear();
    }
}

impl WorkflowsView {
    fn used(&self, found: &Proposal) -> Option<&Used> {
        let used = self.session.as_ref()?.next.cards.used.iter();
        used.into_iter().find(|used| used.card == *found)
    }

    /// The step `found` is for, while it waits: the one it names, or the one
    /// its own changes to the comments left.
    fn proposed_step(&self, found: &Proposal) -> Option<(&Snapshot, Step)> {
        let (s, _) = self.on_screen()?;
        let now = self.waiting_step(s)?;
        let left = || {
            let used = self.used(found)?;
            let same = s.waiting_step()?.id == used.base;
            let rows = self.pr.comments_of(s)?;
            (same && unmade(&found.comments, &used.made, &used.then, rows).is_some()).then_some(())
        };
        (now.id == found.step || left().is_some()).then_some((s, now))
    }

    /// The places of the changes of `found` that can still be made.
    fn unmade_edits(&self, found: &Proposal) -> Vec<usize> {
        let written = comments(&self.pr.rows, false);
        let there = |id: u64| written.iter().any(|row| row["id"] == id);
        let unmade = self
            .used(found)
            .and_then(|used| unmade(&found.comments, &used.made, &used.then, &self.pr.rows));
        let places = unmade.unwrap_or_else(|| (0..found.comments.len()).collect());
        places
            .into_iter()
            .filter(|at| found.comments[*at].comment().is_none_or(there))
            .collect()
    }

    /// Whether the step `found` was made for still waits, with its comments no
    /// longer those it was made for.
    fn comments_moved_on(&self, found: &Proposal) -> bool {
        let node = |id: &str| id.rsplit_once('-').map(|(node, _)| node.to_owned());
        let now = self.on_screen().and_then(|(s, _)| self.waiting_step(s));
        now.is_some_and(|now| {
            matches!(now.takes, Takes::Comments { .. }) && node(&now.id) == node(&found.step)
        })
    }

    /// Whether the comments are what stands between a card and its step.
    fn reading_comments(&self) -> bool {
        self.on_screen().is_some_and(|(s, _)| {
            let comments = s
                .waiting_step()
                .is_some_and(|step| matches!(step.takes, Takes::Comments { .. }));
            comments && self.pr.comments_of(s).is_none()
        })
    }

    fn proposal_idle(&self) -> bool {
        !self.sending && self.failure.is_none() && self.poll_error.is_none()
    }

    /// The card of an answer the chat proposes. Only the `newest` one of a
    /// step that still waits can be used.
    pub(super) fn proposal_card(
        &self,
        found: &Proposal,
        newest: bool,
        cx: &Context<Self>,
    ) -> AnyElement {
        let used = self.used(found);
        let waiting = self.proposed_step(found);
        // What was asked and lost may be there all the same.
        let sent = used.is_some_and(|used| {
            used.sent
                || used.failed.is_some() && waiting.is_some() && self.unmade_edits(found).is_empty()
        });
        let failed = used.and_then(|used| used.failed.as_ref());
        let failed = failed.filter(|_| !sent);
        let reading = waiting.is_none() && self.reading_comments();
        let (rows, offer) = match &waiting {
            Some((s, step)) => (
                self.proposal_rows(s, found, cx),
                self.proposal_offer(s, step, found, cx),
            ),
            None => {
                let mut rows = self.bare_rows(found, cx);
                rows.extend(self.edit_rows(found, cx));
                (rows, Offer::default())
            }
        };
        let state = if sent {
            Some("workflows.ask.sent")
        } else if waiting.is_none() && !reading {
            Some(match self.comments_moved_on(found) {
                true => "workflows.ask.changed",
                false => "workflows.ask.over",
            })
        } else if !newest {
            Some("workflows.ask.replaced")
        } else {
            None
        };
        let quiet = |id: &'static str, said: String| {
            div()
                .debug_selector(move || id.into())
                .min_w_0()
                .text_xs()
                .text_color(ui::muted())
                .child(copy::text(id, said))
        };
        let said = |n: usize, said: String| {
            let id = SharedString::from(format!("{}-{n}", found.step));
            if nests_too_deep(&said) {
                return div()
                    .min_w_0()
                    .child(copy::text(id, said))
                    .into_any_element();
            }
            TextView::markdown(id, said)
                .selectable(true)
                .style(ui::prose_style())
                .list_style(ui::prose_list_style())
                .image_source(|_| no_image())
                .into_any_element()
        };
        let rows = rows.into_iter().enumerate().map(|(n, (about, words))| {
            v_flex()
                .min_w_0()
                .debug_selector(move || format!("proposal-row-{n}"))
                .children(about.map(|about| {
                    div()
                        .min_w_0()
                        .text_xs()
                        .text_color(ui::muted())
                        .child(copy::text(format!("proposal-about-{n}"), about))
                }))
                .child(said(n, words))
        });
        let mut card = ui::card()
            .debug_selector(|| "proposal".into())
            .w_full()
            .min_w_0()
            .p_3()
            .gap_2()
            .text_sm()
            .text_color(ui::fg())
            .child(copy::label(
                "proposal-title",
                text(cx, "workflows.ask.proposed"),
            ))
            .children(rows)
            .children(
                failed
                    .map(|error| quiet("proposal-failed", error.clone()).text_color(ui::warning())),
            );
        if let Some(state) = state {
            return card
                .child(quiet("proposal-state", text(cx, state)))
                .into_any_element();
        }
        let idle = self.proposal_idle();
        let mut buttons = h_flex().flex_wrap().gap_2();
        let shown = std::rc::Rc::new(found.clone());
        let press = |send: bool| {
            let shown = shown.clone();
            cx.listener(move |view, event: &ClickEvent, window, cx| {
                if event.click_count() <= 1 {
                    view.use_proposal(&shown, send, window, cx);
                }
            })
        };
        if let Some((label, ready)) = offer.send {
            let ready = ready && idle;
            buttons = buttons.child(
                ui::tab_stop(ActionButton::new("proposal-send").copyable())
                    .small()
                    .primary()
                    .debug_selector(move || {
                        let off = if ready { "" } else { "-disabled" };
                        format!("proposal-send{off}")
                    })
                    .label(label)
                    .loading(self.sending)
                    .disabled(!ready)
                    .on_click(press(true)),
            );
        }
        if let Some(label) = offer.edit {
            buttons = buttons.child(
                ui::tab_stop(ActionButton::new("proposal-edit").copyable())
                    .small()
                    .debug_selector(|| "proposal-edit".into())
                    .label(text(cx, label))
                    .disabled(!idle)
                    .on_click(press(false)),
            );
        }
        if let Some(why) = offer.why {
            card = card.child(quiet("proposal-why", why));
        }
        card.child(buttons).into_any_element()
    }

    /// What is proposed, by itself: the step it was for is not on screen.
    fn bare_rows(&self, found: &Proposal, cx: &App) -> Vec<Row> {
        let mut rows: Vec<Row> = vec![];
        for (n, answer) in found.answers.iter().enumerate() {
            rows.push((Some(format!("{}.", n + 1)), literal(answer)));
        }
        let mut all = |words: Vec<String>| {
            if !words.is_empty() {
                rows.push((None, words.join("\n")));
            }
        };
        let topics = found.topics.iter().map(|(name, complex)| {
            let level = match complex {
                true => "workflows.complex",
                false => "workflows.simple",
            };
            format!("- {} · {}", literal(name), text(cx, level))
        });
        all(topics.collect());
        let named = |names: &[String]| names.iter().map(|n| format!("- {}", literal(n))).collect();
        all(named(&found.pick));
        all(named(&found.reviewers));
        for said in [&found.note, &found.summary] {
            if !said.is_empty() {
                all(vec![literal(said)]);
            }
        }
        if found.approve {
            all(vec![text(cx, "workflows.ask.approve")]);
        }
        rows
    }

    /// The changes to a review's comments, each with the one it is for.
    fn edit_rows(&self, found: &Proposal, cx: &App) -> Vec<Row> {
        let mut rows = vec![];
        let written = comments(&self.pr.rows, false);
        let title = |id: u64| {
            let row = written.iter().find(|row| row["id"] == id);
            row.map(|row| gentle_core::markdown::code_spans(&literal(field(row, "title"))).0)
        };
        for edit in &found.comments {
            let (key, id, said) = match edit {
                Edit::Delete(id) => ("workflows.ask.delete", Some(*id), String::new()),
                Edit::Change {
                    comment,
                    title,
                    body,
                    severity,
                } => {
                    let title = title.as_ref().map(|said| format!("**{}**", literal(said)));
                    let rest = [body, severity].into_iter().flatten();
                    let said = title.into_iter().chain(rest.map(|part| literal(part)));
                    let said = said.collect::<Vec<_>>().join("\n\n");
                    ("workflows.ask.change", Some(*comment), said)
                }
                Edit::Add {
                    file,
                    line,
                    title,
                    body,
                    severity,
                } => {
                    let line = line.map(|line| format!(":{line}")).unwrap_or_default();
                    let place = literal(&format!("{file}{line}"));
                    let said = format!("**{}** ({severity})\n\n{}", literal(title), literal(body));
                    let about = text(cx, "workflows.ask.add").replace("{place}", &place);
                    rows.push((Some(about), said));
                    continue;
                }
            };
            let id = id.unwrap_or_default();
            let about = text(cx, key).replace("{id}", &id.to_string());
            let about = match title(id) {
                Some(title) => format!("{about} · {title}"),
                None => about,
            };
            rows.push((Some(about), said));
        }
        rows
    }

    /// What is proposed, with what each part of it answers.
    fn proposal_rows(&self, s: &Snapshot, found: &Proposal, cx: &App) -> Vec<Row> {
        let mut rows: Vec<Row> = vec![];
        for (n, answer) in found.answers.iter().enumerate() {
            let question = s.questions.get(n).map(|question| {
                let question = literal(question);
                let said = asked(&question).map_or(question.clone(), |asked| asked.question);
                let line = said.lines().next().unwrap_or_default();
                let line = &gentle_core::markdown::code_spans(line).0;
                match line.char_indices().nth(ASKED_CHARS) {
                    Some((at, _)) => format!("{}. {}…", n + 1, &line[..at]),
                    None => format!("{}. {line}", n + 1),
                }
            });
            let answer = match answer.is_empty() {
                true => text(cx, "workflows.ask.open"),
                false => literal(answer),
            };
            rows.push((question, answer));
        }
        let mut bare = found.clone();
        bare.answers.clear();
        // Ideas and reviewers by their names, not by their keys.
        let name = |key: &String, among: &[Value], id: &str, label: &str| {
            let row = among.iter().find(|row| field(row, id) == key);
            let said = row.map_or(key.as_str(), |row| field(row, label));
            said.trim_start_matches("Reviewer: ").to_owned()
        };
        let ideas = list(&s.optimization["proposals"]);
        for key in &mut bare.pick {
            *key = name(key, ideas, "id", "title");
        }
        let reviewers = list(&self.pr.catalog["reviewers"]);
        for key in &mut bare.reviewers {
            *key = name(key, reviewers, "key", "label");
        }
        rows.extend(self.bare_rows(&bare, cx));
        rows.extend(self.edit_rows(found, cx));
        rows
    }

    fn proposal_offer(&self, s: &Snapshot, step: &Step, found: &Proposal, cx: &App) -> Offer {
        let say = |key: &'static str| text(cx, key);
        let count = |key: &'static str, n: usize| text(cx, key).replace("{n}", &n.to_string());
        let unfit = || Offer {
            why: Some(say("workflows.ask.unfit")),
            ..Default::default()
        };
        let noted = || valid_feedback(&found.note);
        // A note would go back to a step that cannot run again.
        if let Some(n) = s
            .spent_rework()
            .filter(|_| !found.note.is_empty() && !found.approve)
        {
            return Offer {
                why: Some(spent_tries(n, cx)),
                ..Default::default()
            };
        }
        match step.takes {
            Takes::Answers(n) => {
                if found.answers.len() != n || found.answers.iter().all(String::is_empty) {
                    return unfit();
                }
                let ready = complete(&found.answers, n);
                Offer {
                    send: Some((say("workflows.ask.sendAnswers"), ready)),
                    edit: Some("workflows.ask.edit"),
                    why: (!ready).then(|| say("workflows.ask.someOpen")),
                }
            }
            Takes::Topics(most) => {
                let names: Vec<_> = found.topics.iter().map(|(name, _)| name.clone()).collect();
                if !valid_topics(&names, most) {
                    return unfit();
                }
                Offer {
                    send: Some((count("workflows.ask.confirmTopics", names.len()), true)),
                    edit: Some("workflows.ask.edit"),
                    why: None,
                }
            }
            Takes::Decision { .. } if found.approve => Offer {
                send: Some((say("workflows.ask.approve"), true)),
                ..Default::default()
            },
            Takes::Note if noted() && s.takes_note() && !s.requires_note() => Offer {
                send: Some((say("workflows.ask.sendChanges"), true)),
                edit: Some("workflows.ask.edit"),
                why: None,
            },
            Takes::Decision { notes: true } if noted() => Offer {
                send: Some((say("workflows.ask.sendChanges"), true)),
                edit: Some("workflows.ask.edit"),
                why: None,
            },
            Takes::Note | Takes::Pick if noted() => {
                // An offer is sent back only once it was read beside.
                let ticket = s.offer().or_else(|| s.opt_offer());
                let read = ticket.is_none() || self.pending == ticket;
                let send = read.then(|| (say("workflows.ask.sendNote"), true));
                Offer {
                    why: send.is_none().then(|| say("workflows.ask.readFirst")),
                    send,
                    edit: Some("workflows.ask.edit"),
                }
            }
            Takes::Pick if !found.pick.is_empty() => {
                let ideas = list(&s.optimization["proposals"]);
                let known = |id: &&String| ideas.iter().any(|idea| field(idea, "id") == *id);
                let n = found.pick.iter().filter(known).count();
                if n == 0 {
                    return unfit();
                }
                Offer {
                    send: Some((count("workflows.ask.tryIdeas", n), true)),
                    edit: Some("workflows.ask.edit"),
                    why: None,
                }
            }
            Takes::Reviewers if !found.reviewers.is_empty() => Offer {
                edit: Some("workflows.ask.tick"),
                why: Some(say("workflows.ask.ticksOnly")),
                send: None,
            },
            Takes::Comments { posts } => {
                let n = self.unmade_edits(found).len();
                let summary = posts && !found.summary.is_empty();
                if n == 0 && !summary {
                    return unfit();
                }
                // Never on revisions that are being read again.
                let read = self.pr.comments_read(s);
                Offer {
                    send: (n > 0).then(|| (count("workflows.ask.apply", n), read)),
                    edit: summary.then_some("workflows.ask.useText"),
                    why: summary.then(|| say("workflows.ask.summaryStays")),
                }
            }
            _ => unfit(),
        }
    }

    /// Put `found` in the step's own fields, and `send` it as its button
    /// would. Nothing happens for a step that is over.
    fn use_proposal(
        &mut self,
        found: &Proposal,
        send: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.proposal_idle() {
            return;
        }
        let Some((s, step)) = self.proposed_step(found) else {
            return cx.notify();
        };
        let offer = self.proposal_offer(s, &step, found, cx);
        let allowed = match send {
            true => offer.send.is_some_and(|(_, ready)| ready),
            false => offer.edit.is_some(),
        };
        if !allowed {
            return;
        }
        let noting = (!found.note.is_empty() && self.note_opens(s)).then(|| gate(s));
        // Changes to comments have their own button; the summary, which the
        // person may have written, is replaced only by its own.
        if !(send && matches!(step.takes, Takes::Comments { .. })) {
            self.write_proposal(&step, found, window, cx);
        }
        if send {
            self.send_card(&step, found, window, cx);
            return cx.notify();
        }
        // The person goes on in the run's own pane, once it is in front.
        if let Some(session) = &mut self.session {
            session.next.goes_on = Some((step.takes, noting));
        }
        cx.emit(Next::Here);
        cx.notify();
    }

    /// Send `found`, and keep which request on its way is of its card: it
    /// says it was sent once that was taken.
    fn send_card(
        &mut self,
        step: &Step,
        found: &Proposal,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let unmade = self.unmade_edits(found);
        let then = revisions(&self.pr.rows);
        let base = self.on_screen().and_then(|(s, _)| s.waiting_step());
        let base = base.map(|step| step.id).unwrap_or_default();
        let comments = matches!(step.takes, Takes::Comments { .. });
        let Some(session) = &mut self.session else {
            return;
        };
        let cards = &mut session.next.cards;
        let at = cards.used.iter().position(|used| used.card == *found);
        let at = at.unwrap_or_else(|| {
            cards.used.push(Used {
                card: found.clone(),
                base: base.clone(),
                sent: false,
                asked: BTreeSet::new(),
                made: BTreeSet::new(),
                then: BTreeMap::new(),
                failed: None,
            });
            cards.used.len() - 1
        });
        let used = &mut cards.used[at];
        used.failed = None;
        cards.changed += 1;
        let first = comments.then(|| {
            // What is there already is made.
            let every = 0..found.comments.len();
            used.made = every.filter(|place| !unmade.contains(place)).collect();
            used.asked = unmade.iter().copied().collect();
            (used.base, used.then) = (base, then);
            cards.queue = unmade.into_iter().collect();
            cards.queue.front().copied()
        });
        cards.sending = Some((at, first.flatten()));
        match first {
            Some(first) => {
                let request = first.and_then(|place| self.edit_request(at, place));
                if request.is_some() {
                    self.send(request, window, cx);
                }
            }
            None => self.send_proposal(step, found, window, cx),
        }
        if !self.sending
            && let Some(session) = &mut self.session
        {
            session.next.cards.sending = None;
        }
    }

    /// Whether the request about to leave is a change a card makes.
    pub(in crate::features::workflows) fn card_changes_comments(&self) -> bool {
        let sending = self.session.as_ref().and_then(|s| s.next.cards.sending);
        sending.is_some_and(|(_, place)| place.is_some())
    }

    /// The answer to the request on its way, where it is a card's, with the
    /// comments read after a change to them. Gives the next change to make.
    pub(in crate::features::workflows) fn card_answered(
        &mut self,
        answer: &Result<Snapshot, Error>,
        comments: Option<Value>,
        cx: &App,
    ) -> Option<Request> {
        let cards = &mut self.session.as_mut()?.next.cards;
        let (at, place) = cards.sending.take()?;
        cards.changed += 1;
        let used = cards.used.get_mut(at)?;
        let Some(place) = place else {
            used.sent = answer.is_ok();
            return None;
        };
        if let Err(error) = answer {
            used.failed = Some(message(error, cx));
            cards.queue.clear();
            // It may have been made all the same.
            self.pr.read_again();
            return None;
        }
        used.made.insert(place);
        if let Some(comments) = comments {
            used.then = revisions(&comments);
        }
        used.sent = used.asked.is_subset(&used.made);
        cards.queue.pop_front();
        let next = *cards.queue.front()?;
        cards.sending = Some((at, Some(next)));
        self.edit_request(at, next)
    }

    /// The next change could not leave: no answer is waited for.
    pub(in crate::features::workflows) fn card_stopped(&mut self) {
        if let Some(session) = &mut self.session {
            session.next.cards.sending = None;
            session.next.cards.queue.clear();
        }
    }

    /// This pane came to the front for a proposal to be edited: its field
    /// takes the keyboard.
    pub fn edit_proposal(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let goes_on = self.session.as_mut().and_then(|s| s.next.goes_on.take());
        let field = match goes_on {
            Some((_, Some(shown))) => return self.open_note(shown, window, cx),
            Some((Takes::Comments { .. }, _)) => self.pr.summary(),
            Some((Takes::Note, _)) => self.note_of_run(),
            Some((Takes::Answers(_) | Takes::Topics(_) | Takes::Decision { .. }, _)) => {
                self.planning.fields.first().map(|(field, _)| field.clone())
            }
            _ => None,
        };
        if let Some(field) = field {
            self.seek = Some(field.entity_id());
            field.focus_handle(cx).focus(window, cx);
            cx.notify();
        }
    }

    /// Whether the note of this step sits behind a button of the dock.
    fn note_opens(&self, s: &Snapshot) -> bool {
        let read = |ticket: Option<Ticket>| ticket.is_some() && self.pending == ticket;
        s.takes_note() || s.pick_list().is_some() || read(s.offer()) || read(s.opt_offer())
    }

    /// Where the note of the step on screen is written.
    fn note_of_run(&self) -> Option<Entity<gpui_kit::component::input::TextareaState>> {
        let (s, _) = self.on_screen()?;
        if s.takes_note() {
            return self.planning.fields.first().map(|(field, _)| field.clone());
        }
        match s.implementation.is_null() {
            false => self.implementation.comment.clone(),
            true => self.optimization.comment.clone(),
        }
    }

    fn write_proposal(
        &mut self,
        step: &Step,
        found: &Proposal,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // Undoable, for what the person had written.
        let write = |field: &Entity<gpui_kit::component::input::TextareaState>,
                     said: &str,
                     window: &mut Window,
                     cx: &mut Context<Self>| {
            let said = said.to_owned();
            field.update(cx, |field, cx| field.replace_all(said, window, cx));
        };
        match step.takes {
            Takes::Answers(_) => {
                let fields = self.planning.fields.clone();
                for ((field, _), answer) in fields.iter().zip(&found.answers) {
                    if !answer.is_empty() {
                        write(field, answer, window, cx);
                    }
                }
            }
            Takes::Topics(_) => self.planning.set_topics(&found.topics, window, cx),
            Takes::Decision { .. } if !found.note.is_empty() => {
                if let Some((field, _)) = self.planning.fields.first().cloned() {
                    write(&field, &found.note, window, cx);
                }
            }
            Takes::Note | Takes::Pick if !found.note.is_empty() => {
                if let Some(field) = self.note_of_run() {
                    write(&field, &found.note, window, cx);
                }
            }
            Takes::Pick => self.optimization.pick_only(&found.pick),
            Takes::Reviewers => self.pr.tick_only(&found.reviewers, cx),
            Takes::Comments { posts: true } if !found.summary.is_empty() => {
                if let Some(field) = self.pr.summary() {
                    write(&field, &found.summary, window, cx);
                }
            }
            _ => {}
        }
    }

    /// Send it by the request its own button makes.
    fn send_proposal(
        &mut self,
        step: &Step,
        found: &Proposal,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let sends_back = self.on_screen().is_some_and(|(s, _)| s.takes_note());
        let action = match step.takes {
            // A text to publish, or one a reviewer read, goes back like any other.
            Takes::Note if sends_back => Some("rework"),
            Takes::Answers(_) => Some("answers.submit"),
            Takes::Topics(_) => Some("confirmed"),
            Takes::Decision { .. } if found.approve => Some("approved"),
            Takes::Decision { .. } => Some("rework"),
            _ => None,
        };
        if let Some(action) = action {
            let shown = self.on_screen().map(|(s, _)| {
                let offered = s.actions().contains(&action);
                offered.then(|| {
                    let mut shown = self.shown_action(s, action, cx);
                    // The card sends its note with the note box closed too.
                    if step.takes == Takes::Note {
                        shown.params = self.planning.params(s, action, cx);
                    }
                    shown
                })
            });
            if let Some(shown) = shown.flatten().filter(|shown| shown.ready()) {
                self.act(&shown, window, cx);
            }
            return;
        }
        let Some((s, _)) = self.on_screen() else {
            return;
        };
        let request = if s.offer().is_some() {
            self.decision("implementation.send_back", cx)
        } else if s.question().is_some() {
            self.decision("implementation.retry", cx)
        } else if s.pick_list().is_some() {
            let method = match found.note.is_empty() {
                true => "optimization.pick",
                false => "optimization.send_back",
            };
            self.optimization_decision(method, cx)
        } else if s.opt_offer().is_some() {
            self.optimization_decision("optimization.round", cx)
        } else {
            self.optimization_decision("optimization.retry", cx)
        };
        if request.is_some() {
            self.send(request, window, cx);
        }
    }

    /// The request of one change of a card to the review's comments.
    fn edit_request(&self, card: usize, place: usize) -> Option<Request> {
        let (s, _) = self.on_screen()?;
        let used = self.session.as_ref()?.next.cards.used.get(card)?;
        let edit = used.card.comments.get(place)?;
        let revision = edit
            .comment()
            .map_or(Some(0), |id| used.then.get(&id).copied())?;
        let mut params = json!({"id":s.id,"revision":revision});
        let method = match edit {
            Edit::Delete(id) => {
                params["comment"] = json!(id);
                "comments.delete"
            }
            Edit::Change {
                comment,
                title,
                body,
                severity,
            } => {
                params["comment"] = json!(comment);
                for (name, said) in [("title", title), ("body", body), ("severity", severity)] {
                    if let Some(said) = said {
                        params[name] = json!(said);
                    }
                }
                "comments.edit"
            }
            Edit::Add {
                file,
                line,
                title,
                body,
                severity,
            } => {
                params["comment"] = Value::Null;
                params["title"] = json!(title);
                params["body"] = json!(body);
                params["severity"] = json!(severity);
                params["file"] = json!((!file.is_empty()).then_some(file));
                let line = line.filter(|_| !file.is_empty());
                params["line"] = json!(line);
                if line.is_some() {
                    params["side"] = json!("RIGHT");
                }
                "comments.add"
            }
        };
        Some(Request::new(method, params))
    }
}
