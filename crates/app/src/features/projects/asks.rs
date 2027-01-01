//! What an agent of a project asks the person (`docs/projects.md`,
//! "Questions"): the engine keeps each question until it is settled, and a
//! person answers or declines it with `project_answer`, from the panel
//! (under its thread's row) or from a card above the composer of the
//! agent's own chat. The first answer counts; a later one is told that the
//! question is settled, and that is said where it was given.
//!
//! Two kinds come: a project's question (`method` none), with its choices
//! and the person's own words always; and a dialog of Gentle Shell itself,
//! such as the permission for a guarded command, typed by its `method`.
//!
//! The original's rules: a long question and many choices are cut until
//! shown whole, and an answer goes only once all of it was shown; a decline
//! at any time. Of more than two open questions, the rest show on request.
//! Where the original measures what its box cuts off, this cuts at fixed
//! lengths ([`CUT_LETTERS`], [`CUT_CHOICES`]), the same at every width.
//! Shown whole, the words and the choices scroll in bounds of their own, so
//! that the buttons under them are always in reach.

use std::collections::{HashMap, HashSet};

use gentle_core::command_center::own_words;
use gentle_core::projects::reviews::Reviews;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::{Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use pi_rpc::UiAnswer;
use pi_rpc::remote::relay::projects::{ProjectView, QuestionView, RunView};

use super::Projects;
use crate::shared::{button::ActionButton, language, ui};

/// How many questions of one agent show before it is asked for.
pub(super) const ASKS: usize = 2;

/// Where a question's words and its choices are cut until shown whole.
pub(super) const CUT_LETTERS: usize = 240;
pub(super) const CUT_CHOICES: usize = 4;

/// The most a question's words and its choices take, in rems, before they
/// scroll in their own bounds: a long question (a provider's consent) shown
/// whole leaves its choices, own words, Decline and Submit in reach.
const TEXT_MAX_REMS: f32 = 10.;
const CHOICES_MAX_REMS: f32 = 16.;

/// How a question is answered.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Method {
    /// A project's question: one of its choices, or the person's own words.
    Choices,
    /// A dialog's list; `own` is the choice that asks for the person's words.
    Select { own: Option<String> },
    /// Yes or no.
    Confirm,
    /// The person's words.
    Words,
}

/// A question as it is shown.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Ask {
    pub dialog: String,
    pub text: String,
    pub method: Method,
    pub options: Vec<String>,
    /// Gentle AI's review question: the option that skips it
    /// (`super::reviews`).
    pub skip: Option<usize>,
}

impl Ask {
    /// Whether the person's words answer it.
    fn takes_words(&self) -> bool {
        matches!(
            self.method,
            Method::Choices | Method::Words | Method::Select { own: Some(_) }
        )
    }
}

/// The open questions of `session` in `view`, the oldest first: a thread's,
/// or the orchestrator's own.
pub(crate) fn questions_of<'a>(view: &'a ProjectView, session: &str) -> Vec<&'a QuestionView> {
    if session == view.session {
        return own_questions(view);
    }
    let Some(thread) = view.threads.iter().find(|t| t.session == session) else {
        return Vec::new();
    };
    if thread.questions.is_empty() {
        // A server from before several questions: its one.
        return thread.question.iter().collect();
    }
    thread.questions.iter().collect()
}

/// The orchestrator's own open questions.
fn own_questions(view: &ProjectView) -> Vec<&QuestionView> {
    view.questions.iter().collect()
}

/// `question` as it is shown and answered.
pub(super) fn ask_of(question: &QuestionView, cx: &App) -> Ask {
    let options = question.options.clone();
    let method = match question.method.as_deref() {
        None => Method::Choices,
        Some("select") => Method::Select {
            own: own_words(&options).map(str::to_string),
        },
        Some("confirm") => Method::Confirm,
        Some(_) => Method::Words,
    };
    let options = match &method {
        Method::Select { own } => (options.iter())
            .filter(|option| Some(*option) != own.as_ref())
            .cloned()
            .collect(),
        Method::Confirm => vec![
            language::text(cx, "projects.ask.yes"),
            language::text(cx, "projects.ask.no"),
        ],
        Method::Words => Vec::new(),
        Method::Choices => options,
    };
    // Under the question, what a dialog adds, or why the agent asks.
    let under = question
        .message
        .as_deref()
        .or(question.why.as_deref())
        .filter(|under| !under.is_empty());
    let text = match under {
        Some(under) => format!("{}\n{under}", question.text),
        None => question.text.clone(),
    };
    let skip = match &method {
        Method::Select { own: None } => super::reviews::skip_of(&question.text, &options),
        _ => None,
    };
    Ask {
        dialog: question.dialog.clone(),
        text,
        method,
        options,
        skip,
    }
}

/// What of a question is cut off until it is shown whole.
pub(super) fn cut(ask: &Ask) -> (bool, bool) {
    (
        ask.text.chars().count() > CUT_LETTERS,
        ask.options.len() > CUT_CHOICES,
    )
}

/// Why an answer can't go yet, or what it is.
#[derive(Debug)]
pub(super) enum Answer {
    /// Part of the question wasn't shown yet.
    ReadFirst,
    /// Nothing chosen or written.
    Nothing,
    /// This answer, and the words that wait for the question it opens.
    Give(UiAnswer, Option<String>),
}

/// The answer to `ask`, from the choice at `chosen` and `words`, once the
/// whole of it was `seen`. Words written win over a choice.
pub(super) fn answer(ask: &Ask, seen: bool, chosen: Option<usize>, words: &str) -> Answer {
    let (words_cut, choices_cut) = cut(ask);
    if (words_cut || choices_cut) && !seen {
        return Answer::ReadFirst;
    }
    let words = words.trim();
    let choice = chosen
        .filter(|at| *at < ask.options.len())
        .map(|at| ask.options[at].clone());
    match &ask.method {
        Method::Choices => match (words.is_empty(), choice) {
            (false, _) => Answer::Give(UiAnswer::Value(words.to_string()), None),
            (true, Some(choice)) => Answer::Give(UiAnswer::Value(choice), None),
            (true, None) => Answer::Nothing,
        },
        Method::Select { own } => match (choice, own) {
            (_, Some(own)) if !words.is_empty() => {
                Answer::Give(UiAnswer::Value(own.clone()), Some(words.to_string()))
            }
            (Some(choice), _) => Answer::Give(UiAnswer::Value(choice), None),
            _ => Answer::Nothing,
        },
        Method::Confirm => match chosen {
            Some(at) => Answer::Give(UiAnswer::Confirmed(at == 0), None),
            None => Answer::Nothing,
        },
        Method::Words if !words.is_empty() => {
            Answer::Give(UiAnswer::Value(words.to_string()), None)
        }
        Method::Words => Answer::Nothing,
    }
}

/// Where the questions are drawn, which names their parts for automation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Place {
    /// Under a thread's row in the panel: `project-thread-<session>-…`, the
    /// second and later `…-ask<n>-…`.
    Row,
    /// Above the composer of the agent's chat: `project-ask-<question>-…`.
    Card,
}

/// The open questions of one agent of a project, and what the person has
/// chosen and written for each.
pub(crate) struct AskView {
    project: String,
    session: String,
    place: Place,
    /// Shown whole now, and shown whole once, by dialog.
    whole: HashSet<String>,
    seen: HashSet<String>,
    /// An answer was tried before all of it was shown.
    early: HashSet<String>,
    chosen: HashMap<String, usize>,
    words: HashMap<String, Entity<InputState>>,
    /// Every question shows, not only the first ones.
    all: bool,
    sending: HashSet<String>,
    /// What its server said of an answer that didn't count, by dialog.
    said: HashMap<String, String>,
    /// Where each question's words are scrolled, by dialog.
    scrolls: HashMap<String, ScrollHandle>,
    /// The review questions whose "Don't ask for code reviews in this project" is
    /// on, by dialog.
    skip_project: HashSet<String>,
}

impl AskView {
    pub(crate) fn new(project: &str, session: &str, place: Place) -> Self {
        Self {
            project: project.into(),
            session: session.into(),
            place,
            whole: HashSet::new(),
            seen: HashSet::new(),
            early: HashSet::new(),
            chosen: HashMap::new(),
            words: HashMap::new(),
            all: false,
            sending: HashSet::new(),
            said: HashMap::new(),
            scrolls: HashMap::new(),
            skip_project: HashSet::new(),
        }
    }

    /// The open questions, as the project's view says them now.
    pub(crate) fn asks(&self, cx: &App) -> Vec<Ask> {
        let Some(view) = super::get(cx).and_then(|p| p.view(&self.project)) else {
            return Vec::new();
        };
        (questions_of(view, &self.session).into_iter())
            .map(|question| ask_of(question, cx))
            .collect()
    }

    /// Whether Submit can be pressed for `ask`: something is chosen or
    /// written. What was cut off is said when it is pressed.
    pub(crate) fn ready(&self, ask: &Ask, cx: &App) -> bool {
        let words = self.words_of(&ask.dialog, cx);
        let chosen = self.chosen.get(&ask.dialog).copied();
        matches!(answer(ask, true, chosen, &words), Answer::Give(..))
    }

    fn words_of(&self, dialog: &str, cx: &App) -> String {
        (self.words.get(dialog))
            .map_or_else(String::new, |input| input.read(cx).value().to_string())
    }

    /// The id of part `part` of question `ask`, the `at`-th shown.
    fn id(&self, at: usize, ask: &Ask, part: &str) -> String {
        match (self.place, at) {
            (Place::Card, _) => format!("project-ask-{}-{part}", ask.dialog),
            (Place::Row, 0) => format!("project-thread-{}-{part}", self.session),
            (Place::Row, at) => format!("project-thread-{}-ask{at}-{part}", self.session),
        }
    }

    fn submit(&mut self, ask: &Ask, cx: &mut Context<Self>) {
        let words = self.words_of(&ask.dialog, cx);
        let seen = self.seen.contains(&ask.dialog);
        match answer(ask, seen, self.chosen.get(&ask.dialog).copied(), &words) {
            Answer::ReadFirst => {
                self.early.insert(ask.dialog.clone());
            }
            Answer::Nothing => {}
            Answer::Give(given, later) => {
                self.forget_words(&ask.dialog, cx);
                if let Some(words) = later
                    && cx.has_global::<Projects>()
                {
                    let waiting = Waiting {
                        list: ask.dialog.clone(),
                        open: self.asks(cx).into_iter().map(|ask| ask.dialog).collect(),
                        to: None,
                        words,
                    };
                    (cx.global_mut::<Projects>().words).insert(self.session.clone(), waiting);
                }
                let skips_project = self.skips_project(ask, cx);
                self.give(ask, given, cx);
                if skips_project {
                    super::reviews::skip_project(&self.project, cx);
                }
            }
        }
        cx.notify();
    }

    /// The skip of review question `ask` is chosen, in a session whose
    /// project asks, so our control counts: whether it does.
    fn skip_counts(&self, ask: &Ask, cx: &App) -> bool {
        ask.skip.is_some()
            && self.chosen.get(&ask.dialog).copied() == ask.skip
            && super::reviews::home_of(&self.session, cx)
                .is_some_and(|(_, reviews)| reviews == Reviews::Ask)
    }

    /// Whether the answer to `ask` also skips reviews in the whole project.
    fn skips_project(&self, ask: &Ask, cx: &App) -> bool {
        self.skip_counts(ask, cx) && self.skip_project.contains(&ask.dialog)
    }

    /// The answer to list `dialog` changed or didn't count: no question comes
    /// for the words written for it, which are still in its field.
    fn forget_words(&self, dialog: &str, cx: &mut App) {
        if cx.has_global::<Projects>() {
            (cx.global_mut::<Projects>().words)
                .retain(|session, waiting| *session != self.session || waiting.list != dialog);
        }
    }

    /// Declines `ask`: allowed at any time.
    fn decline(&mut self, ask: &Ask, cx: &mut Context<Self>) {
        self.forget_words(&ask.dialog, cx);
        self.give(ask, UiAnswer::Cancelled, cx);
        cx.notify();
    }

    /// Sends `given` through the project's home, wherever the agent runs,
    /// and waits for what it says: settled by another answer, refused, or
    /// lost before it said, the question says so.
    fn give(&mut self, ask: &Ask, given: UiAnswer, cx: &mut Context<Self>) {
        let dialog = ask.dialog.clone();
        self.said.remove(&dialog);
        let reply = super::client::answer_thread(&self.project, &self.session, &dialog, given, cx);
        let reply = match reply {
            Ok(reply) => reply,
            Err(why) => {
                self.forget_words(&dialog, cx);
                self.said.insert(dialog, why);
                return;
            }
        };
        self.sending.insert(dialog.clone());
        cx.spawn(async move |this, cx| {
            let said = reply.recv().await.ok();
            let _ = this.update(cx, |this, cx| {
                this.sending.remove(&dialog);
                match said {
                    Some(said) if said["type"] == "project_answered" => {}
                    Some(said) => {
                        this.forget_words(&dialog, cx);
                        let why = said["message"].as_str().map_or_else(
                            || language::text(cx, "projects.ask.not_sent"),
                            str::to_string,
                        );
                        this.said.insert(dialog, why);
                    }
                    None => {
                        let why = language::text(cx, "projects.ask.not_sent");
                        this.said.insert(dialog, why);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// The field for the person's own words of `ask`, made on first use.
    fn words_field(&mut self, ask: &Ask, window: &mut Window, cx: &mut Context<Self>) {
        if !ask.takes_words() || self.words.contains_key(&ask.dialog) {
            return;
        }
        // Words on their way to it are in its field too, should they not count.
        let passed = super::get(cx)
            .and_then(|p| p.words.get(&self.session))
            .filter(|waiting| waiting.to.as_ref() == Some(&ask.dialog))
            .map(|waiting| waiting.words.clone());
        let input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(language::text(cx, "projects.ask.own_words"))
                .default_value(passed.unwrap_or_default())
        });
        // Words written make an answer: Submit follows them.
        cx.subscribe_in(
            &input,
            window,
            |_, input, event: &InputEvent, window, cx| {
                if let InputEvent::Change = event {
                    // An answer holds as many characters as a question.
                    super::hold_to(input, gentle_core::projects::model::GOAL_MAX, window, cx);
                    cx.notify();
                }
            },
        )
        .detach();
        self.words.insert(ask.dialog.clone(), input);
    }

    fn one(&self, at: usize, ask: &Ask, cx: &mut Context<Self>) -> Stateful<Div> {
        let id = |part: &str| self.id(at, ask, part);
        let scroll = (self.scrolls.get(&ask.dialog).cloned()).unwrap_or_default();
        let (words_cut, choices_cut) = cut(ask);
        let whole = self.whole.contains(&ask.dialog);
        let text: String = if words_cut && !whole {
            let mut cut: String = ask.text.chars().take(CUT_LETTERS).collect();
            cut.push('…');
            cut
        } else {
            ask.text.clone()
        };
        let mut column = v_flex()
            .id(SharedString::from(id("ask")))
            .debug_selector({
                let id = id("ask");
                move || id
            })
            .role(Role::Group)
            .aria_label(ask.text.clone())
            .w_full()
            .gap_1p5()
            .child(
                // A long question, shown whole, scrolls in its own bounds,
                // with a bar that says so: its choices and buttons stay in
                // reach under it.
                div()
                    .relative()
                    .flex_none()
                    .child(
                        div()
                            .id(SharedString::from(id("text")))
                            .debug_selector({
                                let id = id("text");
                                move || id
                            })
                            .max_h(rems(TEXT_MAX_REMS))
                            .overflow_y_scroll()
                            .track_scroll(&scroll)
                            .child(
                                div()
                                    .text_size(rems(13. / 16.))
                                    .text_color(ui::fg())
                                    .whitespace_normal()
                                    .child(text),
                            ),
                    )
                    .vertical_scrollbar(&scroll),
            );
        // "Show more" stands where what is cut ends: under the text, or
        // under the choices when only they are cut.
        let more = (words_cut || choices_cut || whole).then(|| {
            let dialog = ask.dialog.clone();
            let label = language::text(
                cx,
                if whole {
                    "projects.less"
                } else {
                    "projects.more"
                },
            );
            h_flex().child(ui::tab_stop(
                ActionButton::new(SharedString::from(id("more")))
                    .ghost()
                    .xsmall()
                    .label(label)
                    .debug_selector({
                        let id = id("more");
                        move || id
                    })
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if whole {
                            this.whole.remove(&dialog);
                        } else {
                            this.whole.insert(dialog.clone());
                            this.seen.insert(dialog.clone());
                        }
                        cx.notify();
                    })),
            ))
        });
        let (more_after_text, more_after_choices) = if words_cut {
            (more, None)
        } else {
            (None, more)
        };
        column = column.children(more_after_text);
        let chosen = self.chosen.get(&ask.dialog).copied();
        let count = if choices_cut && !whole {
            CUT_CHOICES
        } else {
            ask.options.len()
        };
        // Many long choices, shown whole, scroll in theirs the same way.
        let mut choices = v_flex()
            .id(SharedString::from(id("choices")))
            .debug_selector({
                let id = id("choices");
                move || id
            })
            .max_h(rems(CHOICES_MAX_REMS))
            .overflow_y_scroll()
            .gap_px()
            .role(Role::RadioGroup);
        for (n, option) in ask.options.iter().take(count).enumerate() {
            let picked = chosen == Some(n);
            let dialog = ask.dialog.clone();
            let selector = id(&format!("answer-{n}"));
            choices = choices.child(
                ui::tab_stop(
                    h_flex()
                        .id(SharedString::from(selector.clone()))
                        .debug_selector(move || selector)
                        .role(Role::RadioButton)
                        .aria_label(option.clone())
                        .aria_toggled(picked.into())
                        .gap_2()
                        .px_1()
                        .py_0p5()
                        .rounded_md()
                        .border_1()
                        .border_color(transparent_black())
                        .cursor_pointer()
                        .hover(|s| s.bg(ui::surface_hover()))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.chosen.insert(dialog.clone(), n);
                            cx.notify();
                        })),
                )
                .child(radio(picked))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .text_size(rems(13. / 16.))
                        .whitespace_normal()
                        .child(option.clone()),
                ),
            );
        }
        // Ours, under the provider's choices: it counts only with the skip.
        let control =
            (ask.skip.is_some()
                && super::reviews::home_of(&self.session, cx)
                    .is_some_and(|(_, reviews)| reviews == Reviews::Ask))
            .then(|| {
                let active = self.skip_counts(ask, cx);
                let on = active && self.skip_project.contains(&ask.dialog);
                let dialog = ask.dialog.clone();
                super::reviews::control(SharedString::from(id("skip-project")), on, active, cx)
                    .when(active, |this| {
                        this.on_click(cx.listener(move |this, _, _, cx| {
                            if !this.skip_project.remove(&dialog) {
                                this.skip_project.insert(dialog.clone());
                            }
                            cx.notify();
                        }))
                    })
            });
        column = column
            .child(choices)
            .children(control)
            .children(more_after_choices);
        if let Some(input) = self.words.get(&ask.dialog) {
            column = column.child(
                ui::field()
                    .id(SharedString::from(id("words")))
                    .role(Role::Group)
                    .aria_label(language::text(cx, "projects.ask.own_words"))
                    .h(rems(30. / 16.))
                    .debug_selector({
                        let id = id("words");
                        move || id
                    })
                    .child(Input::new(input).appearance(false).small()),
            );
        }
        if self.early.contains(&ask.dialog) && !self.seen.contains(&ask.dialog) {
            column = column.child(
                div()
                    .id(SharedString::from(id("read-first")))
                    .debug_selector({
                        let id = id("read-first");
                        move || id
                    })
                    .role(Role::Status)
                    .text_xs()
                    .text_color(ui::warning())
                    .whitespace_normal()
                    .child(language::text(cx, "projects.ask.read_first")),
            );
        }
        if let Some(why) = self.said.get(&ask.dialog) {
            column = column.child(
                div()
                    .id(SharedString::from(id("said")))
                    .debug_selector({
                        let id = id("said");
                        move || id
                    })
                    .role(Role::Status)
                    .text_xs()
                    .text_color(ui::danger())
                    .whitespace_normal()
                    .child(why.clone()),
            );
        }
        let sending = self.sending.contains(&ask.dialog);
        let given = self.ready(ask, cx);
        let mut actions = h_flex().w_full().gap_2();
        // Why Submit waits, where it waits.
        let waits = (!given && !sending).then(|| {
            let (words_cut, choices_cut) = cut(ask);
            let key = if (words_cut || choices_cut) && !self.seen.contains(&ask.dialog) {
                "projects.ask.waits_whole"
            } else {
                "projects.ask.waits_answer"
            };
            let words = language::text(cx, key);
            div()
                .id(SharedString::from(id("waits")))
                .debug_selector({
                    let id = id("waits");
                    move || id
                })
                .role(Role::Note)
                .aria_label(words.clone())
                .flex_1()
                .min_w_0()
                .text_xs()
                .text_color(ui::faint())
                .whitespace_normal()
                .child(words)
        });
        let spacer = waits.is_none().then(|| div().flex_1());
        actions = actions.children(waits).children(spacer);
        let (declined, submitted) = (ask.clone(), ask.clone());
        let actions = actions
            .child(ui::tab_stop(
                ActionButton::new(SharedString::from(id("decline")))
                    .ghost()
                    .small()
                    .label(language::text(cx, "projects.ask.decline"))
                    .disabled(sending)
                    .debug_selector({
                        let id = id("decline");
                        move || id
                    })
                    .on_click(cx.listener(move |this, _, _, cx| this.decline(&declined, cx))),
            ))
            .child(ui::tab_stop(
                ActionButton::new(SharedString::from(id("submit")))
                    .primary()
                    .small()
                    .label(language::text(cx, "projects.ask.submit"))
                    .loading(sending)
                    // As the original: Submit waits until something is chosen
                    // or written.
                    .disabled(!given)
                    .debug_selector({
                        let id = id("submit");
                        move || id
                    })
                    .on_click(cx.listener(move |this, _, _, cx| this.submit(&submitted, cx))),
            ));
        column.child(actions)
    }
}

impl Render for AskView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let asks = self.asks(cx);
        if asks.is_empty() {
            return div().into_any_element();
        }
        let shown = if self.all {
            asks.len()
        } else {
            asks.len().min(ASKS)
        };
        for ask in &asks[..shown] {
            self.words_field(ask, window, cx);
            self.scrolls.entry(ask.dialog.clone()).or_default();
        }
        let mut column = v_flex().w_full().gap_3();
        for (at, ask) in asks[..shown].iter().enumerate() {
            column = column.child(self.one(at, ask, cx));
        }
        if asks.len() > shown {
            let more = asks.len() - shown;
            let label = if more == 1 {
                language::text(cx, "projects.ask.more_one")
            } else {
                language::text(cx, "projects.ask.more_many").replace("{}", &more.to_string())
            };
            let selector = match self.place {
                Place::Row => format!("project-thread-{}-asks-more", self.session),
                Place::Card => format!("project-ask-{}-asks-more", self.session),
            };
            column = column.child(
                h_flex().child(ui::tab_stop(
                    ActionButton::new(SharedString::from(selector.clone()))
                        .ghost()
                        .xsmall()
                        .label(label)
                        .debug_selector(move || selector)
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.all = true;
                            cx.notify();
                        })),
                )),
            );
        }
        match self.place {
            Place::Row => column.into_any_element(),
            // In the chat: a card of its own above the composer, named by
            // what it is, never taken for the person's words.
            Place::Card => v_flex()
                .debug_selector(|| "project-ask-card".into())
                .w_full()
                .gap_2()
                .p_3()
                .rounded_xl()
                .bg(ui::surface())
                .border_1()
                .border_color(ui::border_strong())
                .child(
                    div()
                        .text_xs()
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(ui::warning())
                        .child(language::text(cx, "projects.stand.needs")),
                )
                .child(column)
                .into_any_element(),
        }
    }
}

/// The person's own words for a dialog's list, until the question which that
/// list opens in its agent is settled.
#[derive(Clone)]
pub(super) struct Waiting {
    /// The list, and the questions open when it was answered: none of those
    /// asks for the words.
    list: String,
    open: Vec<String>,
    /// The question they were sent to.
    to: Option<String>,
    words: String,
}

/// Sends each of the person's [`Waiting`] words to the question their list
/// opened, once it is there.
pub(super) fn pass_words(cx: &mut App) {
    let Some(projects) = super::get(cx).filter(|p| !p.words.is_empty()) else {
        return;
    };
    for (session, mut waiting) in projects.words.clone() {
        let Some(projects) = super::get(cx) else {
            return;
        };
        let Some((project, view)) = (projects.of_session(&session))
            .and_then(|(project, _)| Some((project.to_string(), projects.view(project)?)))
        else {
            continue;
        };
        let questions = questions_of(view, &session);
        let open = |dialog: &String| questions.iter().any(|q| q.dialog == *dialog);
        let asks = questions.iter().find(|q| {
            matches!(q.method.as_deref(), Some("input" | "editor"))
                && !waiting.open.contains(&q.dialog)
        });
        // A run that ended won't ask any more.
        let ended = (view.threads.iter())
            .any(|thread| thread.session == session && thread.run != RunView::Busy);
        let over = match &waiting.to {
            Some(to) => !open(to),
            None => asks.is_none() && ended && !open(&waiting.list),
        };
        if over {
            cx.global_mut::<Projects>().words.remove(&session);
            continue;
        }
        let Some(to) = (asks.map(|q| q.dialog.clone()))
            .filter(|_| waiting.to.is_none() && !open(&waiting.list))
        else {
            continue;
        };
        let words = UiAnswer::Value(waiting.words.clone());
        waiting.to = Some(to.clone());
        cx.global_mut::<Projects>()
            .words
            .insert(session.clone(), waiting);
        // Words that don't arrive are in that question's field.
        let _ = super::client::answer_thread(&project, &session, &to, words, cx);
    }
}

/// A choice's round mark, filled once chosen.
pub(super) fn radio(picked: bool) -> Div {
    div()
        .flex_none()
        .size(rems(14. / 16.))
        .rounded_full()
        .border_1()
        .border_color(if picked {
            ui::accent()
        } else {
            ui::border_strong()
        })
        .flex()
        .items_center()
        .justify_center()
        .when(picked, |d| {
            d.child(div().size(rems(6. / 16.)).rounded_full().bg(ui::accent()))
        })
}

#[cfg(test)]
mod tests {
    // Not a glob: GPUI exports a `test` attribute that would shadow `#[test]`.
    use super::{Answer, Ask, CUT_CHOICES, Method, answer, cut};
    use pi_rpc::UiAnswer;

    fn ask(text: &str, options: usize, method: Method) -> Ask {
        Ask {
            dialog: "d".into(),
            text: text.into(),
            method,
            options: (0..options).map(|n| format!("choice {n}")).collect(),
            skip: None,
        }
    }

    /// A short question is answered at once; a long one, or one with many
    /// choices, only once it was shown whole.
    #[test]
    fn a_cut_question_is_answered_only_once_shown_whole() {
        let short = ask("Ship it?", 2, Method::Choices);
        assert_eq!(cut(&short), (false, false));
        assert!(matches!(
            answer(&short, false, Some(1), ""),
            Answer::Give(UiAnswer::Value(v), None) if v == "choice 1"
        ));
        assert!(matches!(answer(&short, false, None, ""), Answer::Nothing));
        let long = ask(&"word ".repeat(60), 2, Method::Choices);
        assert_eq!(cut(&long), (true, false));
        assert!(matches!(
            answer(&long, false, Some(0), ""),
            Answer::ReadFirst
        ));
        assert!(matches!(answer(&long, true, Some(0), ""), Answer::Give(..)));
        let many = ask("Which?", CUT_CHOICES + 1, Method::Choices);
        assert_eq!(cut(&many), (false, true));
        assert!(matches!(
            answer(&many, false, Some(0), ""),
            Answer::ReadFirst
        ));
    }

    /// A project's question takes the person's words over a choice; a
    /// dialog's list gives them to the question its own-words choice opens.
    #[test]
    fn own_words_answer_a_project_question_and_wait_for_a_dialog() {
        let asked = ask("Which?", 2, Method::Choices);
        assert!(matches!(
            answer(&asked, false, Some(0), "  blue  "),
            Answer::Give(UiAnswer::Value(v), None) if v == "blue"
        ));
        let list = ask(
            "Which?",
            2,
            Method::Select {
                own: Some("Type your answer".into()),
            },
        );
        assert!(matches!(
            answer(&list, false, None, "  blue  "),
            Answer::Give(UiAnswer::Value(v), Some(words)) if v == "Type your answer" && words == "blue"
        ));
        let confirm = ask("Go?", 2, Method::Confirm);
        assert!(matches!(
            answer(&confirm, false, Some(1), ""),
            Answer::Give(UiAnswer::Confirmed(false), None)
        ));
    }
}
