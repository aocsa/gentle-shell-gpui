//! What next: the run's chat is the app's own, which the workspace opens beside
//! the run. This asks for it and gives it what the person typed; the run is
//! never told of it.
use super::super::view::fill;
use super::propose::Cards;
use super::*;
use crate::features::session::{Added, SessionView};
use gentle_core::workflows::next::{as_words, run_context};
use gentle_core::workflows::read::{is_pr_store, plain_title};
use gentle_core::workflows::step::{Proposal, Step, Takes};
use gentle_core::workflows::{field, list, literal, review::comments};
use gpui_kit::component::input::{InputState, Textarea, TextareaState};
use gpui_kit::component::{h_flex, v_flex};
use std::collections::HashMap;
use std::rc::Rc;

/// The most of a side answer a draft carries, in characters.
const ANSWER_CHARS: usize = 6000;

/// The chat of each run, by machine (empty: this computer) and run id.
#[derive(Default)]
pub struct RunChats(pub HashMap<(String, String), WeakEntity<SessionView>>);

impl Global for RunChats {}

impl RunChats {
    /// The run of this computer whose chat is `chat`.
    pub fn run_of(chat: &Entity<SessionView>, cx: &App) -> Option<String> {
        let mut chats = cx.try_global::<Self>()?.0.iter();
        let (key, _) = chats.find(|((at, _), held)| at.is_empty() && **held == chat.downgrade())?;
        Some(key.1.clone())
    }
}

/// What the cards of a chat's proposals depend on.
#[derive(PartialEq)]
struct Drawn {
    step: Option<String>,
    idle: bool,
    /// The change offered was read.
    read: bool,
    /// The review's comments are those of the run as it is.
    loaded: bool,
    cards: u64,
}

#[derive(Default)]
pub(super) struct Handoff {
    /// The one input of a finished run.
    input: Option<Entity<TextareaState>>,
    /// The run its draft was brought back for.
    restored: Option<String>,
    /// The run was finished when last drawn.
    was_finished: bool,
    /// Words the chat does not have yet.
    waiting: Option<String>,
    /// A chat was asked of another machine and has not opened.
    opening: bool,
    /// Why there is no chat, or why it has not got the words.
    failed: Option<String>,
    /// A next step's form, until it is filled in.
    prefill: Option<Prefill>,
    watch: Option<Subscription>,
    closed: Option<Subscription>,
    /// The chat whose proposals this pane draws, and what its cards showed.
    drawn: Option<(EntityId, Drawn)>,
    /// The workspace was asked for a chat from before the app started.
    looked: Option<String>,
    /// What the person sent from the cards of proposals.
    pub(super) cards: Cards,
    /// What a proposal goes on in, once this pane is in front, and the note
    /// of its gate to open.
    pub(super) goes_on: Option<(Takes, Option<String>)>,
}

impl Handoff {
    /// The pane shows another run: nothing typed or awaited for the one
    /// before goes with it. Its drafts are kept under its own name.
    pub(super) fn leave(&mut self) {
        let mut cards = std::mem::take(&mut self.cards);
        cards.leave();
        let prefill = self.prefill.take();
        *self = Handoff {
            cards,
            prefill,
            ..Default::default()
        };
    }
}

/// The run's chat, to open or go to.
#[derive(Clone)]
pub struct Open {
    /// Machine (empty: this computer) and run id.
    pub run: (String, String),
    /// The run's repository folder on that machine.
    pub folder: String,
    /// The person's words, to send.
    pub say: Option<String>,
    /// What the chat is told of the run with its next message.
    pub added: Added,
    /// Put in the chat's composer, never sent.
    pub draft: Option<String>,
    /// Open one when there is none.
    pub start: bool,
}

/// A form to open, filled in; it starts nothing by itself.
#[derive(Clone)]
pub enum Prefill {
    /// Local review of a branch.
    Review {
        folder: String,
        base: String,
        branch: String,
        goal: String,
    },
    /// Implementation of a finished plan.
    Build {
        folder: String,
        plan: String,
        goal: String,
    },
}

#[derive(Clone)]
pub enum Next {
    Chat(Open),
    Form(Prefill),
    /// Link the chat of this run (machine and id), if a pane still has it.
    Find((String, String)),
    /// Bring the run's own pane to the front.
    Here,
}

impl EventEmitter<Next> for WorkflowsView {}

/// Whether the run has nothing left to do by itself or ask.
pub(super) fn finished(s: &Snapshot) -> bool {
    s.ended() && !s.builds_change()
}

/// A ref that can be named inside an instruction: letters, digits and the
/// signs refs have, so nothing reads as more words, a command or an option.
fn plain(name: &str) -> bool {
    !name.is_empty()
        && !name.starts_with(['-', '#'])
        && name
            .chars()
            .all(|c| c.is_alphanumeric() || "._/-+@=,#".contains(c))
}

/// The step that waits, whatever changes about it; else the run.
fn step_of(s: &Snapshot) -> String {
    let step = s.waiting_step();
    step.map_or_else(|| told_of(s, None), |step| step.id)
}

/// What a chat was told of: a step that waits, the end, or the run at work.
fn told_of(s: &Snapshot, step: Option<&Step>) -> String {
    match step {
        Some(step) => step.id.clone(),
        None if s.ended() => format!("{} ended", s.id),
        None => format!("{} works", s.id),
    }
}

impl WorkflowsView {
    /// The input of a finished run, with what was typed there before.
    pub(super) fn prepare_next(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.fill_form(window, cx);
        self.keep_chat(cx);
        let Some((s, _)) = self.on_screen().filter(|(s, _)| finished(s)) else {
            if let Some(session) = &mut self.session {
                session.next.was_finished = false;
            }
            return;
        };
        let run = s.id.clone();
        if self
            .session
            .as_ref()
            .is_some_and(|s| s.next.input.is_none())
        {
            let placeholder = text(cx, "workflows.next.placeholder");
            let input = cx.new(|cx| {
                TextareaState::new(window, cx)
                    .auto_grow(1, 10)
                    .submit_on_enter(true)
                    .placeholder(placeholder)
            });
            cx.subscribe(&input, |view, input, event: &InputEvent, cx| match event {
                InputEvent::PressEnter { shift: false, .. } => view.send_next(cx),
                InputEvent::Change => {
                    if let Some(run) = view.selected.clone() {
                        let written = input.read(cx).value();
                        drafts::set(view.at(&run, "next".into()), &written, cx);
                    }
                    cx.notify();
                }
                _ => {}
            })
            .detach();
            if let Some(session) = &mut self.session {
                session.next.input = Some(input);
            }
        }
        let key = self.at(&run, "next".into());
        let Some(session) = &mut self.session else {
            return;
        };
        let ended = !std::mem::replace(&mut session.next.was_finished, true);
        let Some(input) = session.next.input.clone() else {
            return;
        };
        if session.next.restored.as_ref() != Some(&run) {
            session.next.restored = Some(run);
            if input.read(cx).value().is_empty()
                && let Some(written) = drafts::get(&key, cx)
            {
                input.update(cx, |s, cx| s.set_value(written, window, cx));
            }
        }
        // What was being written to the run at work goes on here, unless this
        // has words of its own.
        let aside = self.aside_words(cx);
        if ended && !aside.is_empty() && input.read(cx).value().is_empty() {
            drafts::set(key, &aside, cx);
            input.update(cx, |s, cx| s.set_value(aside.clone(), window, cx));
            self.clear_aside(&aside, window, cx);
        }
    }

    /// Open on the form `prefill` asks for, filled in once it can be.
    pub fn prefill(&mut self, prefill: Prefill, cx: &mut Context<Self>) {
        if let Some(session) = &mut self.session {
            session.next.prefill = Some(prefill);
            cx.notify();
        }
    }

    fn fill_form(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(prefill) = self.session.as_ref().and_then(|s| s.next.prefill.clone()) else {
            return;
        };
        let Some(page) = &self.page else {
            return;
        };
        // The template that stands for it, when the built-in one does not.
        let wanted = match &prefill {
            Prefill::Build { .. } => page.service.imported(&page.catalog),
            Prefill::Review { .. } => page.service.local_review(&page.catalog),
        }
        .cloned();
        match &wanted {
            Some(wanted) => {
                self.implementation.chosen = false;
                self.optimization.chosen = false;
                if page.revision != *wanted {
                    if self.choice.as_ref() != Some(wanted) {
                        self.choice = Some(wanted.clone());
                        self.generation += 1;
                        self.refresh(cx);
                    }
                    return;
                }
            }
            None => match prefill {
                Prefill::Build { .. } if page.service.builtin(&page.catalog) => {
                    self.implementation.chosen = true;
                    self.optimization.chosen = false;
                }
                // Not offered, or not read yet.
                _ => return,
            },
        }
        let set = |field: &Entity<InputState>, value: &str, window: &mut Window, cx: &mut App| {
            field.update(cx, |s, cx| s.set_value(literal(value), window, cx));
        };
        match &prefill {
            Prefill::Build { plan, goal, .. } => {
                self.implementation.plan_with(plan, goal);
                self.goal
                    .update(cx, |s, cx| s.set_value(goal.clone(), window, cx));
            }
            Prefill::Review {
                base, branch, goal, ..
            } => {
                self.goal
                    .update(cx, |s, cx| s.set_value(goal.clone(), window, cx));
                let key = page.form_key();
                let Some(form) = self.forms.get(&key) else {
                    return;
                };
                let (base_field, branch_field) = (form.base.clone(), form.branch.clone());
                if let Some(field) = base_field {
                    set(&field, base, window, cx);
                }
                if let Some(field) = branch_field {
                    set(&field, branch, window, cx);
                }
            }
        }
        if let Some(session) = &mut self.session {
            session.next.prefill = None;
        }
        cx.notify();
    }

    fn run_key(&self) -> Option<(String, String)> {
        let machine = self.host.machine_id().unwrap_or_default();
        Some((machine.to_owned(), self.selected.clone()?))
    }

    /// The run's chat, while it is open.
    fn chat(&self, cx: &App) -> Option<Entity<SessionView>> {
        let held = cx.try_global::<RunChats>()?.0.get(&self.run_key()?)?;
        held.upgrade()
    }

    /// The chat beside the run draws its proposals as this run's, and is told
    /// with its next message of a step that waits, and of the end.
    fn keep_chat(&mut self, cx: &mut Context<Self>) {
        let Some(run) = self.run_key() else {
            return;
        };
        let Some(chat) = self.chat(cx) else {
            if let Some(session) = &mut self.session
                && session.next.looked.as_ref() != Some(&run.1)
            {
                session.next.looked = Some(run.1.clone());
                cx.emit(Next::Find(run));
            }
            return;
        };
        let Some((s, events)) = self.on_screen() else {
            return;
        };
        let step = self.waiting_step(s);
        // A step still being read is told once it was.
        let reading = s.waiting_step().is_some()
            && !step.as_ref().is_some_and(|step| self.step_read(s, step));
        let added = {
            let chat = chat.read(cx);
            let news = step.is_some() || s.ended() || !chat.told_something() || chat.holds_added();
            let of = told_of(s, step.as_ref());
            let settled = chat.settled(&of, &step_of(s));
            (!reading && news && !settled).then(|| self.added(s, events, cx))
        };
        let idle = !self.sending && self.failure.is_none() && self.poll_error.is_none();
        let loaded = self.pr.comments_read(s);
        let step = step.map(|step| step.id);
        let Some(session) = &mut self.session else {
            return;
        };
        let state = Drawn {
            step,
            idle,
            read: self.pending.is_some(),
            loaded,
            cards: session.next.cards.changed,
        };
        let drawn = session.next.drawn.take();
        let same_chat = drawn
            .as_ref()
            .is_some_and(|(id, _)| *id == chat.entity_id());
        let changed = drawn.as_ref().is_none_or(|(_, was)| *was != state);
        session.next.drawn = Some((chat.entity_id(), state));
        let owner = cx.entity();
        // Not while this pane is drawn: the chat may be drawing its own cards.
        cx.defer(move |cx| {
            chat.update(cx, |chat, cx| {
                if !same_chat {
                    let view = owner.downgrade();
                    let draw = Rc::new(move |found: &Proposal, newest: bool, cx: &mut App| {
                        view.update(cx, |view, cx| view.proposal_card(found, newest, cx))
                            .ok()
                    });
                    chat.draw_proposals(&owner, draw, cx);
                } else if changed {
                    chat.proposals_changed(cx);
                }
                if let Some(added) = added {
                    chat.add_to_next(added, cx);
                }
            });
        });
    }

    /// What the chat is told of the run as it is now.
    fn added(&self, s: &Snapshot, events: &[Event], cx: &App) -> Added {
        let step = self.waiting_step(s).filter(|step| self.step_read(s, step));
        let guide = step.as_ref().map(Step::guide);
        let shown = step.as_ref().map(|_| self.step_shown(s, events, cx));
        let label = match &step {
            Some(_) => self.step_name(s, events, cx),
            None => text(cx, "workflows.ask.thisRun"),
        };
        Added {
            label,
            text: run_context(
                &self.chat_facts(s, cx),
                guide.as_deref().zip(shown.as_deref()),
            ),
            of: told_of(s, step.as_ref()),
            step: match &step {
                Some(_) => step_of(s),
                None => told_of(s, None),
            },
        }
    }

    /// The step that waits, a review's named by its comments too; `None`
    /// while those have not been read at all.
    pub(super) fn waiting_step(&self, s: &Snapshot) -> Option<Step> {
        let step = s.waiting_step()?;
        match step.takes {
            Takes::Comments { .. } => Some(step.about(self.pr.comments_of(s)?)),
            _ => Some(step),
        }
    }

    /// Whether what the chat is told of `step` has been read.
    fn step_read(&self, s: &Snapshot, step: &Step) -> bool {
        match step.takes {
            Takes::Comments { .. } => self.pr.comments_read(s),
            Takes::Reviewers => !self.pr.catalog.is_null() || self.pr.error.is_some(),
            _ if s.offer().is_some() => {
                let commit = field(&s.implementation["offer"], "commit");
                let diff = &self.implementation.diff;
                diff.key.0 == s.id && diff.key.1 == commit && diff.text.is_some()
            }
            _ => true,
        }
    }

    fn chat_folder(&self, s: &Snapshot) -> Option<String> {
        let root = s.run.repository.as_ref().map(|repo| repo.root.clone());
        // A run that names none works where this computer's tab does, and so
        // does a review of a pull request, not in the engine's copy.
        let here = || (!self.host.remote()).then(|| self.workspace.clone());
        root.filter(|root| !root.is_empty() && !is_pr_store(root))
            .or_else(|| self.repository())
            .or_else(here)
            .filter(|folder| !folder.is_empty())
    }

    /// Why no chat can be opened for this run.
    fn chat_refusal(&self, s: &Snapshot, cx: &App) -> Option<String> {
        let machine = self.host.machine_id();
        let refused = machine.and_then(|m| crate::features::remote::chat_refusal(m, cx));
        let refused = refused.or_else(|| {
            self.chat_folder(s)
                .is_none()
                .then_some("workflows.next.noFolder")
        });
        refused.map(|key| text(cx, key))
    }

    /// Whether the run's chat is open and has what was written here.
    pub(super) fn chat_is_open(&self, cx: &App) -> bool {
        let session = self.session.as_ref();
        self.chat(cx).is_some() && session.is_some_and(|s| s.next.waiting.is_none())
    }

    /// Whether the run on screen can have a chat.
    pub(super) fn may_chat(&self, cx: &App) -> bool {
        self.on_screen()
            .is_some_and(|(s, _)| self.chat_refusal(s, cx).is_none())
    }

    fn chat_facts(&self, s: &Snapshot, cx: &App) -> Vec<String> {
        let rows = self
            .pr
            .comments_read(s)
            .then(|| comments(&self.pr.rows, false));
        let findings = rows.into_iter().flatten().map(|comment| {
            let place = &comment["placement"];
            format!(
                "Open finding ({}, {}:{}): {}. {}",
                field(comment, "severity"),
                field(place, "file"),
                place["line"].as_u64().unwrap_or_default(),
                field(comment, "title"),
                field(comment, "body")
            )
        });
        s.run_facts(&self.workflow_name(s, cx), findings.collect())
    }

    /// Ask the workspace for the run's chat: it sends `words`, with what the
    /// chat was not told of the run yet, and only puts `draft` in its composer.
    pub(super) fn ask_chat(
        &mut self,
        words: Option<String>,
        draft: Option<String>,
        cx: &mut Context<Self>,
    ) {
        let Some((s, events)) = self.on_screen() else {
            return;
        };
        let busy = self.session.as_ref().is_none_or(|s| s.next.opening);
        if busy || self.chat_refusal(s, cx).is_some() {
            return;
        }
        let (Some(folder), Some(run)) = (self.chat_folder(s), self.run_key()) else {
            return;
        };
        let added = self.added(s, events, cx);
        let chat = self.chat(cx);
        let say = words.as_deref().map(as_words);
        if let (Some(say), Some(chat)) = (&say, &chat)
            && chat.read(cx).holds_another(say)
        {
            let why = text(cx, "workflows.next.busy");
            if let Some(session) = &mut self.session {
                session.next.failed = Some(why);
            }
            return cx.notify();
        }
        let start = chat.is_none();
        let opening = self.host.machine_id().is_some() && start;
        if let Some(session) = &mut self.session {
            session.next.waiting = words;
            session.next.opening = opening;
            session.next.failed = None;
        }
        cx.emit(Next::Chat(Open {
            run,
            folder,
            say,
            added,
            draft,
            start,
        }));
        cx.notify();
    }

    /// Send what is typed in the finished run's input.
    fn send_next(&mut self, cx: &mut Context<Self>) {
        let input = self.session.as_ref().and_then(|s| s.next.input.as_ref());
        let words = input.map(|input| input.read(cx).value().trim().to_owned());
        if let Some(words) = words.filter(|words| !words.is_empty()) {
            self.ask_chat(Some(words), None, cx);
        }
    }

    /// The line of a run that works or waits: what is written there goes to
    /// the chat, which opens when there is none.
    pub(super) fn ask_line(&mut self, cx: &mut Context<Self>) {
        let words = self.aside_words(cx);
        self.ask_chat((!words.is_empty()).then_some(words), None, cx);
    }

    /// The side answer and its question, for the person to send from the chat.
    pub(super) fn continue_in_chat(
        &mut self,
        question: &str,
        answer: &str,
        cx: &mut Context<Self>,
    ) {
        let answer: String = answer.chars().take(ANSWER_CHARS).collect();
        let answer = answer.lines().map(|line| format!("> {line}\n"));
        let draft = format!("{}\n\n{}", as_words(question), answer.collect::<String>());
        self.ask_chat(None, Some(draft), cx);
    }

    /// The workspace has the chat: the words leave this pane once it does.
    pub fn chat_opened(
        &mut self,
        chat: &Entity<SessionView>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let watch = cx.observe_in(chat, window, |view, chat, window, cx| {
            view.chat_has(&chat, window, cx)
        });
        let closed = cx.observe_release(chat, |view, _, cx| {
            if let Some(session) = &mut view.session {
                session.next.waiting = None;
                session.next.failed = None;
                cx.notify();
            }
        });
        if let Some(session) = &mut self.session {
            session.next.opening = false;
            session.next.watch = Some(watch);
            session.next.closed = Some(closed);
        }
        self.chat_has(chat, window, cx);
    }

    /// There is no chat, or it cannot take the words: they stay where typed.
    pub fn chat_failed(&mut self, why: String, cx: &mut Context<Self>) {
        if let Some(session) = &mut self.session {
            session.next.opening = false;
            session.next.waiting = None;
            session.next.failed = Some(why);
            cx.notify();
        }
    }

    fn chat_has(
        &mut self,
        chat: &Entity<SessionView>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (holds, stuck) = {
            let chat = chat.read(cx);
            (chat.pending_request().is_some(), chat.cannot_start())
        };
        let Some(session) = &mut self.session else {
            return;
        };
        if !holds && session.next.failed.take().is_some() {
            cx.notify();
        }
        let Some(words) = session.next.waiting.clone() else {
            return;
        };
        if holds {
            session.next.failed = stuck.then(|| text(cx, "workflows.next.chatFailed"));
            cx.notify();
            return;
        }
        session.next.waiting = None;
        session.next.watch = None;
        if let Some(input) = session.next.input.clone()
            && input.read(cx).value().trim() == words
        {
            input.update(cx, |s, cx| s.set_value("", window, cx));
            if let Some(run) = self.selected.clone() {
                drafts::set(self.at(&run, "next".into()), "", cx);
            }
        }
        self.clear_aside(&words, window, cx);
        cx.notify();
    }

    /// The one-click steps of a finished run, each only where it can work.
    fn next_steps(&self, s: &Snapshot, cx: &Context<Self>) -> Vec<ActionButton> {
        let Some(page) = &self.page else {
            return vec![];
        };
        let can_chat = self.chat_refusal(s, cx).is_none();
        let button = |id: &'static str, label: &'static str| {
            ui::tab_stop(ActionButton::new(id).copyable())
                .small()
                .debug_selector(move || id.into())
                .label(text(cx, label))
        };
        let say = |id, label, words: String| {
            button(id, label).on_click(
                cx.listener(move |view, _, _, cx| view.ask_chat(Some(words.clone()), None, cx)),
            )
        };
        let form = |id, label, prefill: Prefill| {
            button(id, label).on_click(cx.listener(move |_, _, _, cx| {
                cx.emit(Next::Form(prefill.clone()));
            }))
        };
        let mut steps = vec![];
        let delivered = s.delivered_branch().filter(|d| {
            [&d.branch, &d.commit, &d.base_commit]
                .iter()
                .all(|n| plain(n))
        });
        if let Some(d) = delivered {
            let base = match plain(&d.base_branch) {
                true => d.base_branch,
                false => d.base_commit.clone(),
            };
            if can_chat {
                let values = [
                    ("{branch}", d.branch.clone()),
                    ("{commit}", d.commit),
                    ("{base}", base.clone()),
                    ("{start}", d.base_commit),
                ];
                steps.push(say(
                    "next-pr",
                    "workflows.next.openPr",
                    fill(cx, "workflows.next.prSays", &values),
                ));
                steps.push(say(
                    "next-merge",
                    "workflows.next.merge",
                    fill(cx, "workflows.next.mergeSays", &values),
                ));
            }
            let reviews = page.service.fixes && page.service.local_review(&page.catalog).is_some();
            if let Some(repo) = s.run.repository.as_ref().filter(|_| reviews) {
                let title = literal(&plain_title(&s.run.goal));
                let prefill = Prefill::Review {
                    folder: repo.root.clone(),
                    base,
                    branch: d.branch,
                    goal: fill(cx, "workflows.next.reviewGoal", &[("{title}", title)]),
                };
                steps.push(form("next-review", "workflows.next.review", prefill));
            }
        }
        let builds =
            page.service.builtin(&page.catalog) || page.service.imported(&page.catalog).is_some();
        if s.finished_planning() && builds {
            let title = literal(&plain_title(&s.run.goal));
            let prefill = Prefill::Build {
                folder: self.chat_folder(s).unwrap_or_default(),
                plan: s.id.clone(),
                goal: fill(cx, "workflows.next.buildGoal", &[("{title}", title)]),
            };
            steps.push(form("next-build", "workflows.next.build", prefill));
        }
        // A review whose fixes agents made: the branch that holds them.
        let fixed = list(&s.fixes).iter().rev().find(|round| {
            let comments = list(&round["comments"]);
            comments.iter().any(|c| c["state"] == "addressed_by_agents")
        });
        let base = s.local_review["baseRef"].as_str().unwrap_or_default();
        let base = base.strip_prefix("refs/heads/").unwrap_or(base);
        if let Some(branch) = fixed.map(|round| field(round, "branch"))
            && s.local()
            && s.run.status == "completed"
            && can_chat
            && plain(branch)
            && plain(base)
        {
            let values = [("{branch}", branch.to_owned()), ("{base}", base.to_owned())];
            steps.push(say(
                "next-pr",
                "workflows.next.openPr",
                fill(cx, "workflows.next.fixesPrSays", &values),
            ));
        }
        steps
    }

    /// The way to the chat of a run that works or waits, for its side line.
    pub(super) fn chat_button(&self, s: &Snapshot, cx: &Context<Self>) -> Option<AnyElement> {
        let next = &self.session.as_ref()?.next;
        if finished(s) || self.chat_refusal(s, cx).is_some() {
            return None;
        }
        let button = |id: &'static str, label: &'static str| {
            ui::tab_stop(ActionButton::new(id).copyable())
                .small()
                .debug_selector(move || id.into())
                .label(text(cx, label))
        };
        // One button: it asks what is written, else it shows the chat.
        let written = !self.aside_words(cx).is_empty();
        let (id, label) = if written {
            ("next-ask", "workflows.ask.send")
        } else if self.chat(cx).is_some() && next.waiting.is_none() {
            ("next-go", "workflows.next.goToChat")
        } else {
            ("next-open", "workflows.next.openChat")
        };
        let shown = button(id, label)
            .tooltip(text(cx, "workflows.next.beside"))
            .loading(next.opening)
            .disabled(next.opening)
            .on_click(cx.listener(|view, _, _, cx| view.ask_line(cx)));
        Some(shown.into_any_element())
    }

    /// What one often wants from the chat at this step, in a press.
    pub(super) fn suggestions(&self, s: &Snapshot, cx: &Context<Self>) -> Option<Div> {
        let next = &self.session.as_ref()?.next;
        let quiet = next.opening || next.waiting.is_some() || !self.aside_words(cx).is_empty();
        if quiet || self.chat_refusal(s, cx).is_some() {
            return None;
        }
        let step = self
            .waiting_step(s)
            .filter(|step| self.step_read(s, step))?;
        let asks: &[(&str, &str)] = match step.takes {
            Takes::Answers(_) => &[
                ("workflows.suggest.answers", "workflows.suggest.answersSays"),
                ("workflows.suggest.choices", "workflows.suggest.choicesSays"),
            ],
            Takes::Topics(_) => &[("workflows.suggest.topics", "workflows.suggest.topicsSays")],
            Takes::Decision { .. } if s.run.template.planning => &[
                ("workflows.suggest.plan", "workflows.suggest.planSays"),
                ("workflows.suggest.risks", "workflows.suggest.risksSays"),
                ("workflows.suggest.smaller", "workflows.suggest.smallerSays"),
            ],
            Takes::Decision { notes: true } => {
                &[("workflows.suggest.text", "workflows.suggest.textSays")]
            }
            Takes::Decision { .. } => {
                &[("workflows.suggest.text", "workflows.suggest.textOnlySays")]
            }
            Takes::Nothing | Takes::Note if s.ticket().is_some() => {
                &[("workflows.suggest.publish", "workflows.suggest.publishSays")]
            }
            Takes::Note if s.offer().is_some() => &[
                ("workflows.suggest.change", "workflows.suggest.changeSays"),
                ("workflows.suggest.look", "workflows.suggest.lookSays"),
            ],
            Takes::Note if s.opt_offer().is_some() => {
                &[("workflows.suggest.numbers", "workflows.suggest.numbersSays")]
            }
            Takes::Note if s.takes_note() && !s.requires_note() => {
                &[("workflows.suggest.next", "workflows.suggest.nextSays")]
            }
            Takes::Note => &[("workflows.suggest.stopped", "workflows.suggest.stoppedSays")],
            Takes::Pick => &[("workflows.suggest.first", "workflows.suggest.firstSays")],
            Takes::Reviewers => &[(
                "workflows.suggest.reviewers",
                "workflows.suggest.reviewersSays",
            )],
            Takes::Comments { .. } => &[
                ("workflows.suggest.matter", "workflows.suggest.matterSays"),
                ("workflows.suggest.shorter", "workflows.suggest.shorterSays"),
            ],
            Takes::Nothing => return None,
        };
        let row = asks.iter().enumerate().map(|(n, (label, says))| {
            let says = text(cx, says);
            ui::tab_stop(ActionButton::new(("suggest", n)).copyable())
                .xsmall()
                .ghost()
                .debug_selector(move || format!("suggest-{n}"))
                .label(text(cx, label))
                .on_click(cx.listener(move |view, _, _, cx| {
                    view.ask_chat(Some(says.clone()), None, cx);
                }))
        });
        let row: Vec<_> = row.collect();
        Some(
            h_flex()
                .debug_selector(|| "suggestions".into())
                .flex_wrap()
                .gap_1()
                .min_w_0()
                .children(row),
        )
    }

    /// The bottom of the run: its chat and, once finished, what comes next.
    pub(super) fn next_line(&self, s: &Snapshot, cx: &Context<Self>) -> Option<Div> {
        let next = &self.session.as_ref()?.next;
        let button = |id: &'static str, label: &'static str| {
            ui::tab_stop(ActionButton::new(id).copyable())
                .small()
                .debug_selector(move || id.into())
                .label(text(cx, label))
        };
        let note = |id: &'static str, said: String| {
            div()
                .debug_selector(move || id.into())
                .min_w_0()
                .text_xs()
                .text_color(ui::muted())
                .child(copy::text(id, said))
        };
        let finished = finished(s);
        let refusal = self.chat_refusal(s, cx);
        let open = self.chat(cx).is_some() && next.waiting.is_none();
        let go = || {
            button("next-go", "workflows.next.goToChat")
                .on_click(cx.listener(|view, _, _, cx| view.ask_chat(None, None, cx)))
        };
        let mut row = h_flex().flex_wrap().gap_2().min_w_0();
        let mut line = v_flex().flex_none().min_w_0().gap_1();
        // A short pane keeps a working run's sentences out of the way.
        let tall = self.session.as_ref().is_some_and(|s| s.side.room() >= 45.);
        if let Some(why) = refusal.as_ref().filter(|_| finished || tall) {
            line = line.child(note("next-off", why.clone()));
        } else if !finished {
            // Its button sits on the side line.
        } else if open {
            row = row.child(go());
        } else if let Some(input) = &next.input {
            let empty = input.read(cx).value().trim().is_empty();
            line = line.child(
                div()
                    .debug_selector(|| "next-input".into())
                    .min_w_0()
                    .child(Textarea::new(input).w_full()),
            );
            row = row.child(
                button("next-send", "workflows.next.send")
                    .loading(next.opening)
                    .disabled(empty || next.opening)
                    .on_click(cx.listener(|view, _, _, cx| view.send_next(cx))),
            );
        }
        if finished {
            row = row.children(self.next_steps(s, cx));
        }
        if finished {
            line = line.child(row);
        }
        // Else it is in the button's tooltip alone.
        let beside = !finished && !open && refusal.is_none() && tall;
        if beside {
            line = line.child(note("next-note", text(cx, "workflows.next.beside")));
        }
        if next.opening || next.waiting.is_some() && next.failed.is_none() {
            line = line.child(note("next-waiting", text(cx, "workflows.next.opening")));
        }
        if let Some(why) = &next.failed {
            line = line.child(note("next-failed", why.clone()).text_color(ui::warning()));
        }
        let said = next.opening || next.waiting.is_some() || next.failed.is_some();
        let off = refusal.is_some() && tall;
        (finished || said || beside || off).then_some(line)
    }

    #[cfg(test)]
    pub(super) fn next_draft(&self, cx: &App) -> String {
        let input = self.session.as_ref().and_then(|s| s.next.input.as_ref());
        input.map_or_else(String::new, |input| input.read(cx).value().to_string())
    }
}
