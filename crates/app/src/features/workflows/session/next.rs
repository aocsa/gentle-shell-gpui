//! What next: the run's chat is the app's own, which the workspace opens beside
//! the run. This asks for it and gives it what the person typed; the run is
//! never told of it.
use super::super::view::fill;
use super::*;
use crate::features::session::SessionView;
use gentle_core::workflows::next::{opening_message, title_line};
use gentle_core::workflows::{field, list, literal, review::comments};
use gpui_kit::component::input::{InputState, Textarea, TextareaState};
use gpui_kit::component::{h_flex, v_flex};
use std::collections::HashMap;

/// The most of a side answer a draft carries, in characters.
const ANSWER_CHARS: usize = 6000;

/// The chat of each run, by machine (empty: this computer) and run id, and
/// whether it was told of the run since the app started: a chat from before
/// may never have got its first message, and would guess which branch it is
/// about.
#[derive(Default)]
pub struct RunChats(pub HashMap<(String, String), (WeakEntity<SessionView>, bool)>);

impl Global for RunChats {}

impl RunChats {
    /// The run of this computer whose chat is `chat`.
    pub fn run_of(chat: &Entity<SessionView>, cx: &App) -> Option<String> {
        let mut chats = cx.try_global::<Self>()?.0.iter();
        let (key, _) = chats.find(|((at, _), held)| at.is_empty() && held.0 == chat.downgrade())?;
        Some(key.1.clone())
    }
}

#[derive(Default)]
pub(super) struct Handoff {
    /// The one input of a finished run.
    input: Option<Entity<TextareaState>>,
    /// The run its draft was brought back for.
    restored: Option<String>,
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
}

/// The run's chat, to open or go to.
#[derive(Clone)]
pub struct Open {
    /// Machine (empty: this computer) and run id.
    pub run: (String, String),
    /// The run's repository folder on that machine.
    pub folder: String,
    /// The person's words, and the first message made of them.
    pub say: Option<(String, String)>,
    /// Put in the chat's composer, never sent.
    pub draft: Option<String>,
}

/// A form to open, filled in; it starts nothing by itself.
#[derive(Clone)]
pub enum Prefill {
    /// Local review of a branch.
    Review {
        folder: String,
        base: String,
        branch: String,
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
}

impl EventEmitter<Next> for WorkflowsView {}

/// Whether the run has nothing left to do by itself or ask.
pub(super) fn finished(s: &Snapshot) -> bool {
    s.ended() && !s.builds_change()
}

/// A ref that can be named inside an instruction: nothing that could read as
/// more words.
fn plain(name: &str) -> bool {
    !name.is_empty() && !name.contains(|c: char| c.is_whitespace() || c.is_control())
}

impl WorkflowsView {
    /// The input of a finished run, with what was typed there before.
    pub(super) fn prepare_next(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.fill_form(window, cx);
        let Some((s, _)) = self.on_screen().filter(|(s, _)| finished(s)) else {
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
        if session.next.restored.as_ref() == Some(&run) {
            return;
        }
        session.next.restored = Some(run);
        if let Some(input) = session.next.input.clone()
            && input.read(cx).value().is_empty()
            && let Some(written) = drafts::get(&key, cx)
        {
            input.update(cx, |s, cx| s.set_value(written, window, cx));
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
                self.implementation.plan_with(plan);
                self.goal
                    .update(cx, |s, cx| s.set_value(goal.clone(), window, cx));
            }
            Prefill::Review { base, branch, .. } => {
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
        held.0.upgrade()
    }

    fn chat_folder(&self, s: &Snapshot) -> Option<String> {
        let root = s.run.repository.as_ref().map(|repo| repo.root.clone());
        // A run that names none works where this computer's tab does.
        let here = || (!self.host.remote()).then(|| self.workspace.clone());
        root.filter(|root| !root.is_empty())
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

    fn chat_facts(&self, s: &Snapshot, cx: &App) -> Vec<String> {
        let rows = (self.pr.key.0 == s.id).then(|| comments(&self.pr.rows, false));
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

    /// Ask the workspace for the run's chat: it sends `words`, after the
    /// run's facts when it is new, and only puts `draft` in its composer.
    fn ask_chat(&mut self, words: Option<String>, draft: Option<String>, cx: &mut Context<Self>) {
        let Some((s, _)) = self.on_screen() else {
            return;
        };
        let busy = self.session.as_ref().is_none_or(|s| s.next.opening);
        if busy || self.chat_refusal(s, cx).is_some() {
            return;
        }
        let (Some(folder), Some(run)) = (self.chat_folder(s), self.run_key()) else {
            return;
        };
        let say = words.map(|words| {
            let message = opening_message(&words, &self.chat_facts(s, cx));
            (words, message)
        });
        if let (Some((words, _)), Some(chat)) = (&say, self.chat(cx))
            && chat.read(cx).holds_another(&opening_message(words, &[]))
        {
            let why = text(cx, "workflows.next.busy");
            if let Some(session) = &mut self.session {
                session.next.failed = Some(why);
            }
            return cx.notify();
        }
        let opening = self.host.machine_id().is_some() && self.chat(cx).is_none();
        if let Some(session) = &mut self.session {
            session.next.waiting = say.as_ref().map(|(words, _)| words.clone());
            session.next.opening = opening;
            session.next.failed = None;
        }
        cx.emit(Next::Chat(Open {
            run,
            folder,
            say,
            draft,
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

    /// "Open a chat" of a run that works or waits: with what is written on the
    /// side line, else with the facts to write above.
    fn open_beside(&mut self, cx: &mut Context<Self>) {
        if self.chat(cx).is_some() {
            return self.ask_chat(None, None, cx);
        }
        let words = self.aside_words(cx);
        if !words.is_empty() {
            return self.ask_chat(Some(words), None, cx);
        }
        let draft = self
            .on_screen()
            .map(|(s, _)| opening_message("", &self.chat_facts(s, cx)));
        self.ask_chat(None, draft, cx);
    }

    /// The side answer and its question, for the person to send from the chat.
    pub(super) fn continue_in_chat(
        &mut self,
        question: &str,
        answer: &str,
        cx: &mut Context<Self>,
    ) {
        let answer: String = answer.chars().take(ANSWER_CHARS).collect();
        let mut facts = vec![format!("Side answer: {answer}")];
        if self.chat(cx).is_none()
            && let Some((s, _)) = self.on_screen()
        {
            facts.extend(self.chat_facts(s, cx));
        }
        self.ask_chat(None, Some(opening_message(question, &facts)), cx);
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
        let delivered = s
            .delivered_branch()
            .filter(|d| plain(&d.branch) && plain(&d.commit));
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
                let prefill = Prefill::Review {
                    folder: repo.root.clone(),
                    base,
                    branch: d.branch,
                };
                steps.push(form("next-review", "workflows.next.review", prefill));
            }
        }
        let builds =
            page.service.builtin(&page.catalog) || page.service.imported(&page.catalog).is_some();
        if s.finished_planning() && builds {
            let title = literal(title_line(&s.run.goal));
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
        let shown = if self.chat(cx).is_some() && next.waiting.is_none() {
            button("next-go", "workflows.next.goToChat")
                .on_click(cx.listener(|view, _, _, cx| view.ask_chat(None, None, cx)))
        } else {
            button("next-open", "workflows.next.openChat")
                .tooltip(text(cx, "workflows.next.beside"))
                .loading(next.opening)
                .disabled(next.opening)
                .on_click(cx.listener(|view, _, _, cx| view.open_beside(cx)))
        };
        Some(shown.into_any_element())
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
