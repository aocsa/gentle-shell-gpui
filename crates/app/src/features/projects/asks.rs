//! What a thread asks the person, answered under its row: the thread's own
//! question, so an answer here is the one given in the thread. It goes the
//! way every answer to a session without a tab goes (`answer` to the
//! session's server, as the Command center sends it).
//!
//! The original's rules: a long question and many choices are cut until
//! shown whole, and an answer goes only once all of it was shown; a decline
//! at any time. Of more than two questions of one thread, the rest show on
//! request. Where the original measures what its box cuts off, this cuts at
//! fixed lengths ([`CUT_LETTERS`], [`CUT_CHOICES`]), the same at every width.

use std::collections::{HashMap, HashSet};

use gentle_core::command_center::own_words;
use gentle_core::remote_machines::THIS_MACHINE;
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::{Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use pi_rpc::UiAnswer;
use pi_rpc::remote::relay;
use pi_rpc::remote::relay::projects::QuestionView;

use super::Projects;
use crate::features::remote;
use crate::shared::{button::ActionButton, language, ui};

/// How many questions of one thread show before it is asked for.
pub(super) const ASKS: usize = 2;

/// Where a question's words and its choices are cut until shown whole.
pub(super) const CUT_LETTERS: usize = 240;
pub(super) const CUT_CHOICES: usize = 4;

/// How a question is answered.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Method {
    /// One of its choices; `own` is the one that asks for the person's words.
    Select { own: Option<String> },
    /// Yes or no.
    Confirm,
    /// The person's words.
    Words,
}

/// A question as the panel shows it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Ask {
    pub dialog: String,
    pub text: String,
    pub method: Method,
    pub options: Vec<String>,
    /// Its form can't be read here: it is answered in the thread.
    pub unreadable: bool,
    /// The project whose home answers it, for a thread on another machine;
    /// none for one here, answered on its own session.
    pub home: Option<String>,
}

/// The questions thread `session` asks, the oldest first: its view's, with
/// its form; a view from an older server carries none, and then the form its
/// server's session list carries (which cuts a long one) is used.
// The view carries one question per thread (`ThreadView::question`); the
// original shows each open one. More come here once the view lists them.
pub(super) fn asks_of(
    session: &str,
    question: Option<&QuestionView>,
    home: Option<&str>,
    cx: &App,
) -> Vec<Ask> {
    let Some(question) = question else {
        return Vec::new();
    };
    let listed = remote::listed_session(THIS_MACHINE, session, cx)
        .and_then(|info| info.question.clone())
        .filter(|listed| listed.id == question.dialog);
    let (method, message, options, unreadable) = match (&question.method, listed) {
        (Some(method), _) => (
            method.clone(),
            question.message.clone().unwrap_or_default(),
            question.options.clone(),
            false,
        ),
        (None, Some(listed)) => (listed.method, listed.message, listed.options, listed.cut),
        (None, None) => {
            return vec![Ask {
                dialog: question.dialog.clone(),
                text: question.text.clone(),
                method: Method::Words,
                options: Vec::new(),
                unreadable: true,
                home: home.map(str::to_string),
            }];
        }
    };
    let method = match method.as_str() {
        "select" => Method::Select {
            own: own_words(&options).map(str::to_string),
        },
        "confirm" => Method::Confirm,
        _ => Method::Words,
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
    };
    let text = if message.is_empty() {
        question.text.clone()
    } else {
        format!("{}\n{message}", question.text)
    };
    vec![Ask {
        dialog: question.dialog.clone(),
        text,
        method,
        options,
        unreadable,
        home: home.map(str::to_string),
    }]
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
/// whole of it was `seen`.
pub(super) fn answer(ask: &Ask, seen: bool, chosen: Option<usize>, words: &str) -> Answer {
    let (words_cut, choices_cut) = cut(ask);
    if (words_cut || choices_cut) && !seen {
        return Answer::ReadFirst;
    }
    let words = words.trim();
    match &ask.method {
        Method::Select { own } => match (chosen, own) {
            (Some(at), _) if at < ask.options.len() => {
                Answer::Give(UiAnswer::Value(ask.options[at].clone()), None)
            }
            (_, Some(own)) if !words.is_empty() => {
                Answer::Give(UiAnswer::Value(own.clone()), Some(words.to_string()))
            }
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

/// What the panel keeps of the questions it shows.
#[derive(Default)]
pub(super) struct AskState {
    /// Shown whole now, and shown whole once, by dialog.
    whole: HashSet<String>,
    seen: HashSet<String>,
    /// An answer was tried before all of it was shown.
    early: HashSet<String>,
    chosen: HashMap<String, usize>,
    words: HashMap<String, Entity<InputState>>,
    /// The threads whose every question shows.
    all: HashSet<String>,
    sending: HashSet<String>,
    /// Why an answer didn't go, by dialog.
    failed: HashMap<String, String>,
}

impl AskState {
    pub(super) fn show_whole(&mut self, dialog: &str, whole: bool) {
        if whole {
            self.whole.insert(dialog.into());
            self.seen.insert(dialog.into());
        } else {
            self.whole.remove(dialog);
        }
    }

    pub(super) fn choose(&mut self, dialog: &str, at: usize) {
        self.chosen.insert(dialog.into(), at);
    }

    pub(super) fn show_all(&mut self, session: &str) {
        self.all.insert(session.into());
    }

    fn words_of(&self, dialog: &str, cx: &App) -> String {
        (self.words.get(dialog))
            .map_or_else(String::new, |input| input.read(cx).value().to_string())
    }

    /// Sends the answer to `ask` of thread `session`, or says why not: what
    /// its server will say of it, when it went.
    pub(super) fn submit(&mut self, session: &str, ask: &Ask, cx: &mut App) -> Option<Reply> {
        let words = self.words_of(&ask.dialog, cx);
        let seen = self.seen.contains(&ask.dialog);
        match answer(ask, seen, self.chosen.get(&ask.dialog).copied(), &words) {
            Answer::ReadFirst => {
                self.early.insert(ask.dialog.clone());
                None
            }
            Answer::Nothing => None,
            Answer::Give(given, later) => {
                if let Some(later) = later
                    && cx.has_global::<Projects>()
                {
                    cx.global_mut::<Projects>()
                        .words
                        .insert(session.into(), (ask.dialog.clone(), later));
                }
                self.give(session, ask, &given, cx)
            }
        }
    }

    /// Declines `ask`: allowed at any time.
    pub(super) fn decline(&mut self, session: &str, ask: &Ask, cx: &mut App) -> Option<Reply> {
        self.give(session, ask, &UiAnswer::Cancelled, cx)
    }

    fn give(&mut self, session: &str, ask: &Ask, given: &UiAnswer, cx: &mut App) -> Option<Reply> {
        let dialog = ask.dialog.as_str();
        self.failed.remove(dialog);
        // A thread on another machine is answered through its project's home.
        let reply = match &ask.home {
            Some(project) => {
                super::client::answer_thread(project, session, dialog, given.clone(), cx).ok()
            }
            None => send(session, dialog, given, cx),
        };
        let Some(reply) = reply else {
            self.failed
                .insert(dialog.into(), language::text(cx, "projects.ask.not_sent"));
            return None;
        };
        self.sending.insert(dialog.into());
        Some((dialog.to_string(), reply))
    }

    /// Its server refused the answer to `dialog`, or went before it said.
    pub(super) fn refused(&mut self, dialog: &str, cx: &App) {
        self.sending.remove(dialog);
        self.failed
            .insert(dialog.into(), language::text(cx, "projects.ask.not_sent"));
    }

    pub(super) fn answered(&mut self, dialog: &str) {
        self.sending.remove(dialog);
    }
}

/// An answer on its way: its dialog, and what its server says of it.
pub(super) type Reply = (String, async_channel::Receiver<serde_json::Value>);

/// Sends `given` to `dialog` of session `session` of this computer's server:
/// what it says of it, when it went. It tells every client once it is
/// resolved.
fn send(
    session: &str,
    dialog: &str,
    given: &UiAnswer,
    cx: &mut App,
) -> Option<async_channel::Receiver<serde_json::Value>> {
    let message = relay::answer_to(session, dialog, given);
    remote::ask_session(THIS_MACHINE, session, dialog, &message, cx)
}

/// Waits for what the server says of the answer `reply` carries: refused,
/// or lost before it said, the row says so.
pub(super) fn watch(reply: Option<Reply>, cx: &mut Context<super::ProjectPanel>) {
    let Some((dialog, reply)) = reply else {
        return;
    };
    cx.spawn(async move |this, cx| {
        let said = reply.recv().await.ok();
        let _ = this.update(cx, |this, cx| {
            if said.is_some_and(|said| {
                matches!(said["type"].as_str(), Some("resolved" | "project_answered"))
            }) {
                this.asks.answered(&dialog);
            } else {
                this.asks.refused(&dialog, cx);
            }
            cx.notify();
        });
    })
    .detach();
}

/// The person's own words, kept when they chose "own words" of a list, go to
/// the question that choice opens in that thread.
pub(super) fn pass_words(cx: &mut App) {
    let Some(waiting) = cx
        .try_global::<Projects>()
        .map(|p| p.words.clone())
        .filter(|w| !w.is_empty())
    else {
        return;
    };
    for (session, (answered, words)) in waiting {
        let Some(question) = remote::listed_session(THIS_MACHINE, &session, cx)
            .and_then(|info| info.question.clone())
        else {
            continue;
        };
        if question.id == answered {
            continue;
        }
        cx.global_mut::<Projects>().words.remove(&session);
        if matches!(question.method.as_str(), "input" | "editor") {
            let _ = send(&session, &question.id, &UiAnswer::Value(words), cx);
        }
    }
}

/// Thread `session`'s questions under its row.
pub(super) fn render(
    view: &mut super::ProjectPanel,
    session: &str,
    asks: &[Ask],
    window: &mut Window,
    cx: &mut Context<super::ProjectPanel>,
) -> Option<Div> {
    if asks.is_empty() {
        return None;
    }
    let state = &mut view.asks;
    let all = state.all.contains(session);
    let shown = if all {
        asks.len()
    } else {
        asks.len().min(ASKS)
    };
    let mut column = v_flex().w_full().gap_2().pl(rems(22. / 16.));
    for ask in &asks[..shown] {
        if matches!(ask.method, Method::Words)
            || matches!(ask.method, Method::Select { own: Some(_) })
        {
            state.words.entry(ask.dialog.clone()).or_insert_with(|| {
                cx.new(|cx| {
                    InputState::new(window, cx)
                        .placeholder(language::text(cx, "projects.ask.own_words"))
                })
            });
        }
        column = column.child(one(state, session, ask, cx));
    }
    if asks.len() > shown {
        let more = asks.len() - shown;
        let label = if more == 1 {
            language::text(cx, "projects.ask.more_one")
        } else {
            language::text(cx, "projects.ask.more_many").replace("{}", &more.to_string())
        };
        let of = session.to_string();
        column = column.child(
            h_flex().child(ui::tab_stop(
                ActionButton::new(SharedString::from(format!(
                    "project-thread-{session}-asks-more"
                )))
                .ghost()
                .xsmall()
                .label(label)
                .debug_selector({
                    let id = format!("project-thread-{session}-asks-more");
                    move || id
                })
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.asks.show_all(&of);
                    cx.notify();
                })),
            )),
        );
    }
    Some(column)
}

fn one(state: &AskState, session: &str, ask: &Ask, cx: &mut Context<super::ProjectPanel>) -> Div {
    let id = |part: &str| format!("project-thread-{session}-{part}");
    let (words_cut, choices_cut) = cut(ask);
    let whole = state.whole.contains(&ask.dialog);
    let text: String = if words_cut && !whole {
        let mut cut: String = ask.text.chars().take(CUT_LETTERS).collect();
        cut.push('…');
        cut
    } else {
        ask.text.clone()
    };
    let mut column = v_flex()
        .w_full()
        .gap_1p5()
        .debug_selector({
            let id = id("ask");
            move || id
        })
        .child(
            div()
                .text_size(rems(13. / 16.))
                .text_color(ui::fg())
                .whitespace_normal()
                .child(text),
        );
    if ask.unreadable {
        return column.child(
            div()
                .text_xs()
                .text_color(ui::muted())
                .child(language::text(cx, "projects.ask.failed")),
        );
    }
    let chosen = state.chosen.get(&ask.dialog).copied();
    let count = if choices_cut && !whole {
        CUT_CHOICES
    } else {
        ask.options.len()
    };
    let mut choices = v_flex()
        .id(SharedString::from(id("choices")))
        .gap_px()
        .role(Role::RadioGroup);
    for (at, option) in ask.options.iter().take(count).enumerate() {
        let picked = chosen == Some(at);
        let dialog = ask.dialog.clone();
        let selector = id(&format!("answer-{at}"));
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
                        this.asks.choose(&dialog, at);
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
    column = column.child(choices);
    if let Some(input) = state.words.get(&ask.dialog) {
        column = column.child(
            ui::field()
                .h(rems(30. / 16.))
                .debug_selector({
                    let id = id("words");
                    move || id
                })
                .child(Input::new(input).appearance(false).small()),
        );
    }
    let early = state.early.contains(&ask.dialog) && !state.seen.contains(&ask.dialog);
    if early {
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
    if let Some(why) = state.failed.get(&ask.dialog) {
        column = column.child(div().text_xs().text_color(ui::danger()).child(why.clone()));
    }
    let sending = state.sending.contains(&ask.dialog);
    let mut actions = h_flex().w_full().gap_2();
    if words_cut || choices_cut || whole {
        let dialog = ask.dialog.clone();
        let label = language::text(
            cx,
            if whole {
                "projects.less"
            } else {
                "projects.more"
            },
        );
        actions = actions.child(ui::tab_stop(
            ActionButton::new(SharedString::from(id("more")))
                .ghost()
                .xsmall()
                .label(label)
                .debug_selector({
                    let id = id("more");
                    move || id
                })
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.asks.show_whole(&dialog, !whole);
                    cx.notify();
                })),
        ));
    }
    actions = actions.child(div().flex_1());
    let (decline, submit) = (ask.clone(), ask.clone());
    let (of_decline, of_submit) = (session.to_string(), session.to_string());
    actions = actions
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
                .on_click(cx.listener(move |this, _, _, cx| {
                    let reply = this.asks.decline(&of_decline, &decline, cx);
                    watch(reply, cx);
                    cx.notify();
                })),
        ))
        .child(ui::tab_stop(
            ActionButton::new(SharedString::from(id("submit")))
                .primary()
                .small()
                .label(language::text(cx, "projects.ask.submit"))
                .loading(sending)
                .debug_selector({
                    let id = id("submit");
                    move || id
                })
                .on_click(cx.listener(move |this, _, _, cx| {
                    let reply = this.asks.submit(&of_submit, &submit, cx);
                    watch(reply, cx);
                    cx.notify();
                })),
        ));
    column.child(actions)
}

/// A choice's round mark, filled once chosen.
fn radio(picked: bool) -> Div {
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

    fn ask(text: &str, options: usize, own: bool) -> Ask {
        Ask {
            dialog: "d".into(),
            text: text.into(),
            method: Method::Select {
                own: own.then(|| "Type your answer".to_string()),
            },
            options: (0..options).map(|n| format!("choice {n}")).collect(),
            unreadable: false,
            home: None,
        }
    }

    /// A short question is answered at once; a long one, or one with many
    /// choices, only once it was shown whole. A decline needs neither.
    #[test]
    fn a_cut_question_is_answered_only_once_shown_whole() {
        let short = ask("Ship it?", 2, false);
        assert_eq!(cut(&short), (false, false));
        assert!(matches!(
            answer(&short, false, Some(1), ""),
            Answer::Give(UiAnswer::Value(v), None) if v == "choice 1"
        ));
        assert!(matches!(answer(&short, false, None, ""), Answer::Nothing));
        let long = ask(&"word ".repeat(60), 2, false);
        assert_eq!(cut(&long), (true, false));
        assert!(matches!(
            answer(&long, false, Some(0), ""),
            Answer::ReadFirst
        ));
        assert!(matches!(answer(&long, true, Some(0), ""), Answer::Give(..)));
        let many = ask("Which?", CUT_CHOICES + 1, false);
        assert_eq!(cut(&many), (false, true));
        assert!(matches!(
            answer(&many, false, Some(0), ""),
            Answer::ReadFirst
        ));
    }

    /// Words go to the list's own-words choice, and wait for what it opens.
    #[test]
    fn own_words_choose_the_list_s_own_words_and_wait() {
        let list = ask("Which?", 2, true);
        assert!(matches!(
            answer(&list, false, None, "  blue  "),
            Answer::Give(UiAnswer::Value(v), Some(words)) if v == "Type your answer" && words == "blue"
        ));
        let confirm = Ask {
            method: Method::Confirm,
            ..ask("Go?", 2, false)
        };
        assert!(matches!(
            answer(&confirm, false, Some(1), ""),
            Answer::Give(UiAnswer::Confirmed(false), None)
        ));
    }
}
