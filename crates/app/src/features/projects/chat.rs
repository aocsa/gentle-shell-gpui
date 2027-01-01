//! What a project's conversation shows of its threads: a line where work
//! goes to them, and where a report leads to a reply, each with a card of
//! how its threads stand now (on pointing at it, or with the keyboard) that
//! opens a thread on a press; the line of threads at work above the
//! composer; and ways to begin in an empty project chat.
//!
//! What the engine says to agents never shows: the news (`NEWS`), the
//! command that delivers (`DELIVER`). A delivery (`DELIVERY`) is a line, or a
//! quoted card, never a message of the person's.

use std::rc::Rc;

use gentle_core::projects::steps::{StepStand, says_line, standing};
use gentle_core::projects::threads::{Group, Thread, thread_in};
use gentle_core::transcript::Item;
use gpui_kit::assets::IconName;
use gpui_kit::component::{Icon, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use super::{Role as ProjectRole, now_ms, threads};
use crate::shared::{language, ui};

/// The custom message a delivery is.
pub(crate) const DELIVERY: &str = "gentle-projects";
/// The engine's news to an agent: never shown.
pub(crate) const NEWS: &str = "gentle-projects.news";
/// The engine's marker of a written section: never shown.
pub(crate) const BEGUN: &str = "gentle-projects.begun";
/// The command that carries a delivery: never shown as the person's.
pub(crate) const DELIVER: &str = "/gentle-projects:deliver";

/// The tools that hand work to a thread, and the field naming it.
const START: &str = "project_start_thread";
const MESSAGE: &str = "project_message_thread";
/// The orchestrator's own name in the tools: a message to it is no work for
/// a thread.
const MAIN: &str = "main";

/// Open a project's thread as a tab, attached to its session.
#[derive(Clone, Debug, PartialEq, Action)]
#[action(namespace = projects, no_json)]
pub struct OpenThread {
    pub session: String,
    pub title: String,
}

/// Show the Project panel.
#[derive(Clone, Debug, PartialEq, Action)]
#[action(namespace = projects, no_json)]
pub struct ShowPanel;

/// Whether `item` is the engine's and never shows.
pub(crate) fn hides(item: &Item) -> bool {
    match item {
        Item::User { text, .. } => text.trim_start().starts_with(DELIVER),
        Item::Custom { kind, details, .. } if kind == DELIVERY => engine_note(details),
        Item::Custom { kind, .. } => kind == NEWS || kind == BEGUN,
        _ => false,
    }
}

/// Who signs what the engine itself tells an agent.
const ENGINE: &str = "Projects";

/// Whether a delivery is a note of the engine's for the agent alone, which
/// the original never draws: what came in while a thread ran without the
/// orchestrator asking (`heard`), and the word to go on after a restart (a
/// `task`). News of a pull request is shown, as the original shows it.
fn engine_note(details: &serde_json::Value) -> bool {
    details["from"] == ENGINE && matches!(details["kind"].as_str(), Some("heard" | "task"))
}

/// The thread a call hands work to; none for other calls and for the
/// orchestrator itself.
pub(crate) fn handed(item: &Item) -> Option<String> {
    let Item::Tool {
        name, args, status, ..
    } = item
    else {
        return None;
    };
    // A call the engine refused (a start with `wait`) handed nothing.
    if *status == gentle_core::transcript::ToolStatus::Failed {
        return None;
    }
    let field = match name.as_str() {
        START => "name",
        MESSAGE => "to",
        _ => return None,
    };
    let named = args[field].as_str()?.trim();
    (!named.is_empty() && named != MAIN).then(|| named.to_string())
}

/// The threads calls among `items` handed work to, each once, in the order
/// they first did.
pub(crate) fn handed_in<'a>(items: impl IntoIterator<Item = &'a Item>) -> Vec<String> {
    let mut names: Vec<String> = Vec::new();
    for name in items.into_iter().filter_map(handed) {
        if !names.contains(&name) {
            names.push(name);
        }
    }
    names
}

/// A thread as a line names it: its session once known.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Named {
    pub name: String,
    pub session: Option<String>,
    pub project: Option<String>,
}

/// Each of `names` as the thread of `session`'s project that has it, an open
/// one first.
pub(crate) fn resolve(session: Option<&str>, names: &[String], cx: &App) -> Vec<Named> {
    let projects = super::get(cx);
    let view = projects.and_then(|projects| {
        let (project, _) = projects.of_session(session?)?;
        projects.view(project)
    });
    names
        .iter()
        .map(|name| {
            let found = view.and_then(|view| {
                let mut named = view.threads.iter().filter(|t| t.name == *name);
                let all: Vec<_> = named.by_ref().collect();
                all.iter()
                    .find(|t| !t.archived)
                    .or(all.first())
                    .map(|t| t.session.clone())
            });
            Named {
                name: name.clone(),
                session: found,
                project: view.map(|view| view.id.clone()),
            }
        })
        .collect()
}

/// Whether `session` is a project's orchestrator.
pub(crate) fn is_orchestrator(session: Option<&str>, cx: &App) -> bool {
    session
        .and_then(|session| super::of_session(session, cx))
        .is_some_and(|(_, role)| role == ProjectRole::Orchestrator)
}

/// The thread `session` of `project` as the rules see it now.
fn thread_now(project: &str, session: &str, cx: &App) -> Option<Thread> {
    let projects = super::get(cx)?;
    let view = projects.view(project)?;
    let source = threads::source(view, projects, now_ms());
    thread_in(&source, session)
}

/// One thread's card: its name, its steps, its line where they don't tell
/// what goes on, and its state.
fn thread_card(thread: &Thread, cx: &App) -> Div {
    let mut card = v_flex().gap_1p5().child(
        div()
            .text_sm()
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(ui::fg())
            .child(thread.name.clone()),
    );
    if let Some(plan) = &thread.plan {
        let mut steps = v_flex()
            .id("project-card-steps")
            .role(Role::List)
            .aria_label(language::text(cx, "projects.steps"))
            .gap_0p5();
        for (at, step) in standing(plan).into_iter().enumerate() {
            let stand = match step.stand {
                StepStand::Now if thread.group != Group::Working => StepStand::Next,
                stand => stand,
            };
            let (icon, color, word) = match stand {
                StepStand::Done => (IconName::Check, ui::success(), "projects.step.done"),
                StepStand::Now => (IconName::Loader, ui::info(), "projects.step.now"),
                StepStand::Next => (IconName::CircleDashed, ui::faint(), "projects.step.next"),
            };
            steps = steps.child(
                h_flex()
                    .id(("project-card-step", at))
                    .role(Role::ListItem)
                    .gap_1p5()
                    .aria_label(format!("{}: {}", language::text(cx, word), step.step))
                    .child(Icon::new(icon).xsmall().text_color(color))
                    .child(
                        div()
                            .text_xs()
                            .text_color(ui::fg())
                            .child(step.step.to_string()),
                    ),
            );
        }
        card = card.child(steps);
    }
    let words = match thread.group {
        Group::Failed => (thread.reason.as_deref())
            .map(|reason| threads::failure(reason, cx))
            .or_else(|| thread.line.clone()),
        _ => thread.line.clone(),
    };
    if let Some(words) = words.filter(|_| says_line(thread.plan.as_ref(), thread.group)) {
        card = card.child(
            div()
                .text_xs()
                .text_color(ui::muted())
                .whitespace_normal()
                .child(words),
        );
    }
    let mut foot = threads::stand(thread, cx);
    if let Some(plan) = &thread.plan {
        let done = language::text(cx, "projects.steps_done")
            .replacen("{}", &plan.done.to_string(), 1)
            .replacen("{}", &plan.steps.len().to_string(), 1);
        foot = format!("{foot} · {done}");
    }
    let when = if thread.quiet.is_some() {
        None
    } else if thread.at == 0 {
        Some(language::text(cx, "projects.starting"))
    } else {
        Some(threads::ago(now_ms(), thread.at, cx))
    };
    card.child(
        h_flex()
            .gap_1p5()
            .pt_1()
            .border_t_1()
            .border_color(ui::border())
            .child(super::row::mark(thread.group))
            .child(div().flex_1().text_xs().text_color(ui::muted()).child(foot))
            .children(when.map(|when| div().text_xs().text_color(ui::faint()).child(when))),
    )
}

/// The card of several threads: each with how it stands now, a press away.
fn threads_card(named: &[Named], cx: &App) -> Div {
    let mut list = v_flex().gap_1();
    for (at, one) in named.iter().enumerate() {
        let thread = one
            .project
            .as_deref()
            .zip(one.session.as_deref())
            .and_then(|(project, session)| thread_now(project, session, cx));
        let Some(thread) = thread else {
            list = list.child(
                h_flex()
                    .gap_2()
                    .child(div().flex_1().text_sm().child(one.name.clone()))
                    .child(
                        div()
                            .text_xs()
                            .text_color(ui::faint())
                            .child(language::text(cx, "projects.thread_gone")),
                    ),
            );
            continue;
        };
        let says = match thread.group {
            Group::Failed => (thread.reason.as_deref())
                .map(|reason| threads::failure(reason, cx))
                .or(thread.line.clone()),
            _ => thread.line.clone(),
        }
        .or_else(|| {
            let plan = thread.plan.as_ref()?;
            plan.steps.get(plan.done).cloned()
        });
        let (session, title) = (thread.conversation.clone(), thread.name.clone());
        let color = if thread.group == Group::Needs {
            ui::warning()
        } else {
            ui::muted()
        };
        list = list.child(
            v_flex()
                .id(("project-card-thread", at))
                .debug_selector({
                    let id = format!("project-card-{}", thread.conversation);
                    move || id
                })
                .role(Role::Button)
                .aria_label(
                    language::text(cx, "projects.open_thread_named").replace("{}", &thread.name),
                )
                .px_1()
                .py_1()
                .rounded_md()
                .cursor_pointer()
                .hover(|s| s.bg(ui::surface_hover()))
                .on_click(move |_, window, cx| {
                    window.dispatch_action(
                        Box::new(OpenThread {
                            session: session.clone(),
                            title: title.clone(),
                        }),
                        cx,
                    )
                })
                .child(
                    h_flex()
                        .gap_2()
                        .child(super::row::mark(thread.group))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .text_sm()
                                .child(thread.name.clone()),
                        )
                        .child(
                            div()
                                .text_xs()
                                .text_color(color)
                                .child(threads::stand(&thread, cx)),
                        ),
                )
                .children(says.map(|says| {
                    div()
                        .pl(rems(22. / 16.))
                        .min_w_0()
                        .truncate()
                        .text_xs()
                        .text_color(ui::muted())
                        .child(says)
                })),
        );
    }
    list
}

/// The card a line shows: of one thread, or of several.
fn card(named: &[Named], cx: &App) -> Stateful<Div> {
    let body = match named {
        [one] => match one
            .project
            .as_deref()
            .zip(one.session.as_deref())
            .and_then(|(project, session)| thread_now(project, session, cx))
        {
            Some(thread) => thread_card(&thread, cx),
            None => div()
                .text_xs()
                .text_color(ui::muted())
                .child(language::text(cx, "projects.thread_gone")),
        },
        _ => threads_card(named, cx),
    };
    let said = named
        .iter()
        .map(|one| {
            let thread = one
                .project
                .as_deref()
                .zip(one.session.as_deref())
                .and_then(|(project, session)| thread_now(project, session, cx));
            match thread {
                Some(thread) => format!("{}, {}", thread.name, threads::stand(&thread, cx)),
                None => format!(
                    "{}, {}",
                    one.name,
                    language::text(cx, "projects.thread_gone")
                ),
            }
        })
        .collect::<Vec<_>>()
        .join("; ");
    ui::island(cx)
        .id("project-thread-card")
        .role(Role::Group)
        .aria_label(said)
        .debug_selector(|| "project-thread-card".into())
        .w(rems(300. / 16.))
        .p_3()
        .child(body)
}

/// Where a line's card stands: the line's bounds last frame, and whether
/// the pointer is over the line or the card, and long enough to show it.
#[derive(Default)]
struct Hover {
    at: Bounds<Pixels>,
    over_line: bool,
    over_card: bool,
    shown: bool,
    /// Bumped each time the pointer comes, so only the last wait shows it.
    came: u64,
}

/// How long the pointer rests on a line before its card shows.
const CARD_AFTER: std::time::Duration = std::time::Duration::from_millis(350);

/// How a report came to be, where that isn't its answer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Came {
    Answered,
    Failed,
    Stopped,
}

/// The line of the threads `named`, keyed `key` in its conversation: one by
/// its name, more as their number and the first names. `reply` draws the
/// curve that says the reply under it came from that thread's report.
pub(crate) fn line(
    key: (&'static str, usize),
    named: Vec<Named>,
    reply: Option<Came>,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let Some(first) = named.first().cloned() else {
        return div().into_any_element();
    };
    let focus = window.use_keyed_state(
        SharedString::from(format!("project-line-{}-{}", key.0, key.1)),
        cx,
        |_, cx| cx.focus_handle(),
    );
    let focus = focus.read(cx).clone();
    let focused = focus.is_focused(window);
    let hover = window.use_keyed_state(
        SharedString::from(format!("project-line-hover-{}-{}", key.0, key.1)),
        cx,
        |_, _| Hover::default(),
    );
    let came = match reply {
        Some(Came::Failed) => language::text(cx, "projects.outcome.failed"),
        Some(Came::Stopped) => language::text(cx, "projects.outcome.stopped"),
        _ => String::new(),
    };
    let names: Vec<String> = named.iter().map(|n| n.name.clone()).collect();
    let (label, shown): (String, AnyElement) = if let [one] = named.as_slice() {
        let key = if reply.is_some() {
            "projects.reported"
        } else {
            "projects.handed"
        };
        (
            language::text(cx, key).replace("{}", &format!("{}{came}", one.name)),
            h_flex()
                .min_w_0()
                .gap_1()
                .child(div().min_w_0().truncate().child(one.name.clone()))
                .when(!came.is_empty(), |d| {
                    d.child(
                        div()
                            .flex_none()
                            .text_color(ui::faint())
                            .child(came.clone()),
                    )
                })
                .into_any_element(),
        )
    } else {
        let count =
            language::text(cx, "projects.thread_count").replace("{}", &named.len().to_string());
        // Both names of two, which leaves nothing out; of more the first.
        let said = if names.len() == 2 {
            names.join(", ")
        } else {
            format!("{}, …", names[0])
        };
        (
            language::text(cx, "projects.handed_many")
                .replacen("{}", &named.len().to_string(), 1)
                .replacen("{}", &names.join(", "), 1),
            h_flex()
                .gap_1()
                .min_w_0()
                .child(div().flex_none().child(count))
                .child(
                    div()
                        .min_w_0()
                        .truncate()
                        .text_color(ui::muted())
                        .child(format!("· {said}")),
                )
                .into_any_element(),
        )
    };
    let selector = match named.as_slice() {
        [one] => format!(
            "project-line-{}",
            one.session.clone().unwrap_or_else(|| one.name.clone())
        ),
        _ => format!("project-lines-{}", named.len()),
    };
    let hover_state = hover.clone();
    let open = (named.len() == 1)
        .then(|| first.clone())
        .and_then(|one| Some((one.session?, one.name)));
    let curve = reply.map(|_| {
        div()
            .flex_none()
            .w(rems(8. / 16.))
            .h(rems(10. / 16.))
            .mt(rems(6. / 16.))
            .border_l_1()
            .border_t_1()
            .rounded_tl(rems(6. / 16.))
            .border_color(ui::faint())
    });
    let line = ui::tab_stop(
        h_flex()
            .id(SharedString::from(selector.clone()))
            .debug_selector(move || selector)
            .track_focus(&focus.clone().tab_index(0).tab_stop(true))
            .role(Role::Button)
            .aria_label(label)
            .aria_expanded(focused)
            .max_w_full()
            .min_w_0()
            .gap_1p5()
            .px_1()
            .py_0p5()
            .rounded_md()
            .border_1()
            .border_color(transparent_black())
            .cursor_pointer()
            .text_size(rems(13. / 16.))
            .text_color(ui::muted())
            .hover(|s| s.text_color(ui::fg()))
            .on_hover({
                let hover = hover_state.clone();
                move |over, window, cx| {
                    let over = *over;
                    let came = hover.update(cx, |hover, _| {
                        hover.over_line = over;
                        if over {
                            hover.came += 1;
                        } else if !hover.over_card {
                            hover.shown = false;
                        }
                        hover.came
                    });
                    if over {
                        let hover = hover.clone();
                        window
                            .spawn(cx, async move |cx| {
                                cx.background_executor().timer(CARD_AFTER).await;
                                let _ = cx.update(|window, cx| {
                                    let show = hover.update(cx, |hover, _| {
                                        let show = hover.over_line && hover.came == came;
                                        hover.shown |= show;
                                        show
                                    });
                                    if show {
                                        window.refresh();
                                    }
                                });
                            })
                            .detach();
                    } else {
                        window.refresh();
                    }
                }
            })
            .on_click(move |_, window, cx| match &open {
                Some((session, title)) => window.dispatch_action(
                    Box::new(OpenThread {
                        session: session.clone(),
                        title: title.clone(),
                    }),
                    cx,
                ),
                None => window.dispatch_action(Box::new(ShowPanel), cx),
            }),
    )
    .child(
        Icon::new(IconName::MessageSquare)
            .xsmall()
            .text_color(ui::faint()),
    )
    .child(shown);
    // The card stands under the line, or over it where there is no room
    // below, as the original's does: never at the pointer.
    let (at, shown) = {
        let hover = hover.read(cx);
        (hover.at, hover.shown)
    };
    let card = (focused || shown).then(|| {
        let over_card = hover.clone();
        deferred(
            anchored()
                .attach(at, Anchor::BottomLeft)
                .anchor(Anchor::TopLeft)
                .offset(point(px(0.), px(4.)))
                .snap_to_window_with_margin(px(8.))
                .child(card(&named, cx).on_hover(move |over, window, cx| {
                    let over = *over;
                    over_card.update(cx, |hover, _| {
                        hover.over_card = over;
                        if !over && !hover.over_line {
                            hover.shown = false;
                        }
                    });
                    window.refresh();
                })),
        )
        .with_priority(1)
    });
    let measured = hover.clone();
    let bounds = canvas(
        move |bounds, _, cx| measured.update(cx, |hover, _| hover.at = bounds),
        |_, _, _, _| {},
    )
    .absolute()
    .size_full();
    v_flex()
        .w_full()
        .min_w_0()
        .gap_1()
        .child(
            h_flex().w_full().min_w_0().gap_1().children(curve).child(
                // Shrinks with the chat: a long name is cut, never past it.
                h_flex()
                    .relative()
                    .flex_1()
                    .min_w_0()
                    .overflow_hidden()
                    .child(bounds)
                    .child(line),
            ),
        )
        .children(card)
        .into_any_element()
}

/// The thread a delivery is of: its name, and its session where the delivery
/// names it (older ones name only the thread).
pub(crate) fn delivered_by(details: &serde_json::Value) -> (String, Option<String>) {
    let name = details["from"].as_str().unwrap_or_default().to_string();
    let session = details["session"]
        .as_str()
        .filter(|session| !session.is_empty())
        .map(str::to_string);
    (name, session)
}

/// Whether the delivery at `ix` is what a thread heard, followed by the
/// report of the same run: the pair draws one line, at the report.
pub(crate) fn heard_before_report(items: &[Item], ix: usize) -> bool {
    let Some(Item::Custom { kind, details, .. }) = items.get(ix) else {
        return false;
    };
    if kind != DELIVERY || details["kind"] != "heard" {
        return false;
    }
    let of = delivered_by(details);
    // Only an older one, which names no session, pairs with its report: a
    // thread's own keeps its line, and the engine's draws nothing anyway.
    if of.1.is_some() {
        return false;
    }
    for item in &items[ix + 1..] {
        match item {
            Item::Custom { kind, details, .. } if kind == DELIVERY => {
                return details["kind"] == "report" && delivered_by(details) == of;
            }
            // What the engine says to agents shows nothing in between.
            item if hides(item) => {}
            Item::Custom { .. } | Item::Notice { .. } => {}
            _ => return false,
        }
    }
    false
}

/// The threads each script among `items` handed work to, with where the
/// script's first such call is: one assistant message is one script, and
/// each has a line of its own, as the original's "two scripts make two
/// lines". A message's calls follow its own assistant item in the
/// transcript, live and loaded alike, so an assistant item starts the next.
pub(crate) fn scripts(items: &[Item]) -> Vec<(usize, Vec<String>)> {
    let mut scripts: Vec<(usize, Vec<String>)> = Vec::new();
    let mut open = false;
    for (at, item) in items.iter().enumerate() {
        if matches!(item, Item::Assistant { .. }) {
            open = false;
            continue;
        }
        let Some(name) = handed(item) else {
            continue;
        };
        match scripts.last_mut() {
            Some((_, names)) if open => {
                if !names.contains(&name) {
                    names.push(name);
                }
            }
            _ => scripts.push((at, vec![name])),
        }
        open = true;
    }
    scripts
}

/// Whether `item` is a call a project draws itself: a question, and in an
/// `orchestrator`'s conversation one that hands work to a thread.
pub(crate) fn drawn_call(item: &Item, orchestrator: bool) -> bool {
    (orchestrator && handed(item).is_some()) || asked(item).is_some()
}

/// Whether every one of `items` that is a tool call is drawn by the project
/// ([`drawn_call`]): a run of such calls shows only their lines and cards.
pub(crate) fn only_drawn<'a>(
    items: impl IntoIterator<Item = &'a Item>,
    orchestrator: bool,
) -> bool {
    items
        .into_iter()
        .filter(|item| matches!(item, Item::Tool { .. }))
        .all(|item| drawn_call(item, orchestrator))
}

/// `items` without the calls the project draws itself, which their lines
/// and cards stand for: what a run's summary counts.
pub(crate) fn without_drawn<'a>(
    items: impl IntoIterator<Item = &'a Item>,
    orchestrator: bool,
) -> Vec<Item> {
    items
        .into_iter()
        .filter(|item| !drawn_call(item, orchestrator))
        .cloned()
        .collect()
}

/// How a delivery shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Shape {
    /// The line of its thread: a report, or what it heard.
    Line,
    /// The person's answer to a question the agent asked.
    Answer,
    /// Words of someone else, quoted under who they are from.
    Quote,
}

/// How the delivery with `details` shows.
pub(crate) fn shape(details: &serde_json::Value) -> Shape {
    let from = details["from"].as_str().unwrap_or_default();
    match details["kind"].as_str().unwrap_or_default() {
        "answer" => Shape::Answer,
        "report" | "heard" if !from.is_empty() && from != "Projects" => Shape::Line,
        _ => Shape::Quote,
    }
}

/// What the person answered, out of the `text` their agent reads: their own
/// words, nothing when they declined, and `text` itself when it has no answer
/// this version knows.
fn answered(text: &str) -> Option<String> {
    let data = text
        .find('{')
        .and_then(|at| serde_json::from_str::<serde_json::Value>(&text[at..]).ok());
    match data {
        Some(data) if data["status"] == "declined" => None,
        Some(data) => Some(data["answer"]["text"].as_str().unwrap_or(text).to_string()),
        None => Some(text.to_string()),
    }
}

/// The tool an agent asks the person with.
pub(crate) const ASK: &str = "project_ask";

/// A question an agent asked with [`ASK`], as its call says it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Asked {
    pub question: String,
    pub why: Option<String>,
    /// The question's id, once the engine gave one.
    pub request: Option<String>,
}

/// The question `item` asks: a call of [`ASK`] the engine didn't refuse.
pub(crate) fn asked(item: &Item) -> Option<Asked> {
    let Item::Tool {
        name,
        args,
        status,
        output,
        ..
    } = item
    else {
        return None;
    };
    if name != ASK || *status == gentle_core::transcript::ToolStatus::Failed {
        return None;
    }
    let question = args["question"].as_str()?.trim();
    if question.is_empty() {
        return None;
    }
    let why = (args["why"].as_str())
        .map(str::trim)
        .filter(|why| !why.is_empty())
        .map(str::to_string);
    Some(Asked {
        question: question.to_string(),
        why,
        request: request_in(output),
    })
}

/// The question's id in `text`: the call's answer (`{"request":…}`), or an
/// answer's (`Your question is settled: {"request":…}`). News the engine puts
/// ahead of a call's answer is passed over.
fn request_in(text: &str) -> Option<String> {
    let at = text.rfind("{\"request\"")?;
    let data = serde_json::Deserializer::from_str(&text[at..])
        .into_iter::<serde_json::Value>()
        .next()?
        .ok()?;
    data["request"]
        .as_str()
        .filter(|id| !id.is_empty())
        .map(str::to_string)
}

/// Where a question asked in a conversation stands.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Stand {
    /// The call runs: the engine hasn't kept it yet.
    Asking,
    /// Open: answered in the card above the composer, or in the panel.
    Waiting,
    /// Answered with these words.
    Answered(String),
    Declined,
    /// No longer open, and its answer isn't in this conversation.
    Settled,
    /// Nothing is known of it now: its project isn't in view.
    Unknown,
}

/// The answer `item` is to question `request`: its words, or none when the
/// person declined.
fn answer_to(item: &Item, request: &str) -> Option<Option<String>> {
    let Item::Custom {
        kind,
        text,
        details,
    } = item
    else {
        return None;
    };
    (kind == DELIVERY
        && shape(details) == Shape::Answer
        && request_in(text).as_deref() == Some(request))
    .then(|| answered(text))
}

/// Where the question asked at `ix` of `items` stands: its answer later in
/// the conversation; without one, whether it is among the `open` questions
/// of its agent (none while its project isn't in view).
pub(crate) fn stand(items: &[Item], ix: usize, open: Option<&[String]>) -> Stand {
    let Some(item) = items.get(ix) else {
        return Stand::Unknown;
    };
    if matches!(
        item,
        Item::Tool {
            status: gentle_core::transcript::ToolStatus::Running,
            ..
        }
    ) {
        return Stand::Asking;
    }
    let Some(request) = asked(item).and_then(|asked| asked.request) else {
        return Stand::Unknown;
    };
    let answer = items[ix + 1..]
        .iter()
        .find_map(|later| answer_to(later, &request));
    match (answer, open) {
        (Some(Some(words)), _) => Stand::Answered(words),
        (Some(None), _) => Stand::Declined,
        (None, Some(open)) if open.contains(&request) => Stand::Waiting,
        (None, Some(_)) => Stand::Settled,
        (None, None) => Stand::Unknown,
    }
}

/// Whether the answer delivered at `ix` of `items` shows in its question's
/// card, asked earlier in the same conversation: then it draws nothing of
/// its own, so the answer isn't said twice. An answer whose question isn't
/// there (an older conversation, one cut short) keeps its own card.
pub(crate) fn answered_in_card(items: &[Item], ix: usize) -> bool {
    let Some(Item::Custom {
        kind,
        text,
        details,
    }) = items.get(ix)
    else {
        return false;
    };
    if kind != DELIVERY || shape(details) != Shape::Answer {
        return false;
    }
    let Some(request) = request_in(text) else {
        return false;
    };
    items[..ix]
        .iter()
        .filter_map(asked)
        .any(|asked| asked.request.as_deref() == Some(request.as_str()))
}

/// The open questions of `session` now, by id; none while its project
/// isn't in view.
fn open_of(session: Option<&str>, cx: &App) -> Option<Vec<String>> {
    let session = session?;
    let projects = super::get(cx)?;
    let (project, _) = projects.of_session(session)?;
    let view = projects.view(project)?;
    Some(
        super::asks::questions_of(view, session)
            .into_iter()
            .map(|question| question.dialog.clone())
            .collect(),
    )
}

/// The card of the question asked at `ix` of `items`, where it was asked:
/// the question, where it stands and, once settled, what the person said.
/// While it is open the card above the composer is where it is answered:
/// this one only says that it waits. None when `ix` asks nothing.
pub(crate) fn asked_card(
    ix: usize,
    items: &[Item],
    session: Option<&str>,
    window: &mut Window,
    cx: &mut App,
) -> Option<AnyElement> {
    let asked = asked(items.get(ix)?)?;
    let open = open_of(session, cx);
    let stand = stand(items, ix, open.as_deref());
    let (badge, color) = match &stand {
        Stand::Waiting => (Some("projects.stand.needs"), ui::warning()),
        Stand::Answered(_) => (Some("projects.asked.answered_badge"), ui::success()),
        Stand::Declined => (Some("projects.asked.declined_badge"), ui::muted()),
        Stand::Settled => (Some("projects.asked.settled"), ui::muted()),
        Stand::Asking | Stand::Unknown => (None, ui::muted()),
    };
    let badge = badge.map(|key| language::text(cx, key));
    let said = match &stand {
        Stand::Answered(words) => {
            Some(language::text(cx, "projects.asked.answered").replace("{}", words))
        }
        Stand::Declined => Some(language::text(cx, "projects.you_declined")),
        _ => None,
    };
    let title = language::text(cx, "projects.asked.title");
    let label = [
        Some(title.clone()),
        badge.clone(),
        Some(asked.question.clone()),
        said.clone(),
    ]
    .into_iter()
    .flatten()
    .collect::<Vec<_>>()
    .join(". ");
    // A long question folds as in the card where it is answered.
    let whole = window.use_keyed_state(
        SharedString::from(format!("project-asked-whole-{ix}")),
        cx,
        |_, _| false,
    );
    let shown_whole = *whole.read(cx);
    let cut = asked.question.chars().count() > super::asks::CUT_LETTERS;
    let question: String = if cut && !shown_whole {
        let mut cut: String = (asked.question.chars())
            .take(super::asks::CUT_LETTERS)
            .collect();
        cut.push('…');
        cut
    } else {
        asked.question.clone()
    };
    let more = cut.then(|| {
        let label = language::text(
            cx,
            if shown_whole {
                "projects.less"
            } else {
                "projects.more"
            },
        );
        let selector = format!("project-asked-{ix}-more");
        h_flex().child(ui::tab_stop(
            crate::shared::button::ActionButton::new(SharedString::from(selector.clone()))
                .ghost()
                .xsmall()
                .label(label)
                .debug_selector(move || selector)
                .on_click(move |_, window, cx| {
                    whole.update(cx, |whole, _| *whole = !*whole);
                    window.refresh();
                }),
        ))
    });
    let head = h_flex()
        .w_full()
        .gap_1p5()
        .child(
            Icon::new(IconName::MessageSquare)
                .xsmall()
                .text_color(ui::faint()),
        )
        .child(
            div()
                .flex_1()
                .text_xs()
                .font_weight(FontWeight::MEDIUM)
                .text_color(ui::muted())
                .child(title),
        )
        .children(badge.map(|badge| {
            let selector = format!("project-asked-{ix}-stand");
            ui::chip(badge, color)
                .flex_none()
                .debug_selector(move || selector)
        }));
    Some(
        v_flex()
            .id(SharedString::from(format!("project-asked-{ix}")))
            .debug_selector(move || format!("project-asked-{ix}"))
            .role(Role::Group)
            .aria_label(label)
            .w_full()
            .mt_2()
            .gap_1p5()
            .px_3()
            .py_2p5()
            .rounded_xl()
            .bg(ui::surface())
            .border_1()
            .border_color(ui::border())
            .child(head)
            .child(
                div()
                    .text_size(rems(14. / 16.))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(ui::fg())
                    .whitespace_normal()
                    .child(question),
            )
            .children(more)
            .children(asked.why.map(|why| {
                div()
                    .text_xs()
                    .text_color(ui::muted())
                    .whitespace_normal()
                    .child(why)
            }))
            .children(said.map(|said| {
                let selector = format!("project-asked-{ix}-said");
                div()
                    .debug_selector(move || selector)
                    .text_size(rems(13. / 16.))
                    .text_color(ui::muted())
                    .whitespace_normal()
                    .child(said)
            }))
            .into_any_element(),
    )
}

/// A delivery in the conversation: a report or what a thread heard, as the
/// line of its thread; anything else, as a quoted card under who it is from.
pub(crate) fn delivery(
    ix: usize,
    text: &str,
    details: &serde_json::Value,
    session: Option<&str>,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let kind = details["kind"].as_str().unwrap_or_default();
    let from = details["from"].as_str().unwrap_or_default().to_string();
    let came = match details["outcome"].as_str() {
        Some("failed") => Came::Failed,
        Some("stopped") => Came::Stopped,
        _ => Came::Answered,
    };
    if shape(details) == Shape::Answer {
        // The person's answer, as theirs, under what it answers: never a
        // thread's line, and labelled so it isn't taken for a new message.
        let words = answered(text)
            .unwrap_or_else(|| language::text(cx, "projects.you_declined").to_string());
        let label = format!("{}: {words}", language::text(cx, "projects.your_answer"));
        return h_flex()
            .w_full()
            .justify_end()
            .child(
                v_flex()
                    .id(SharedString::from(format!("project-answer-{ix}")))
                    .debug_selector(move || format!("project-answer-{ix}"))
                    .role(Role::Group)
                    .aria_label(label)
                    .max_w(relative(0.8))
                    .gap_1()
                    .px_3()
                    .py_2()
                    .rounded_xl()
                    .bg(ui::surface())
                    .border_1()
                    .border_color(ui::border())
                    .child(
                        h_flex()
                            .gap_1p5()
                            .text_xs()
                            .text_color(ui::faint())
                            .child(Icon::new(IconName::CornerDownRight).xsmall())
                            .child(language::text(cx, "projects.your_answer")),
                    )
                    .child(
                        div()
                            .text_size(rems(13. / 16.))
                            .text_color(ui::fg())
                            .whitespace_normal()
                            .child(words),
                    ),
            )
            .into_any_element();
    }
    if shape(details) == Shape::Line {
        // The delivery names its thread's session; an older one only its
        // name, and the thread with that name now is the one meant.
        let mut named = resolve(session, std::slice::from_ref(&from), cx);
        if let (Some(thread), Some(one)) = (delivered_by(details).1, named.first_mut()) {
            one.session = Some(thread);
        }
        return line(("delivery", ix), named, Some(came), window, cx);
    }
    let who = match (kind, from.as_str()) {
        (_, "main") => language::text(cx, "projects.from_orchestrator"),
        ("pull", _) => language::text(cx, "projects.from_pulls"),
        _ => language::text(cx, "projects.from_projects"),
    };
    let label = format!("{who}: {text}");
    v_flex()
        .id(SharedString::from(format!("project-delivery-{ix}")))
        .debug_selector(move || format!("project-delivery-{ix}"))
        .role(Role::Group)
        .aria_label(label)
        .w_full()
        .gap_1()
        .pl_2()
        .border_l_2()
        .border_color(ui::border_strong())
        .child(
            h_flex()
                .gap_1p5()
                .text_xs()
                .text_color(ui::faint())
                .child(Icon::new(IconName::CornerDownRight).xsmall())
                .child(who),
        )
        .child(
            div()
                .text_size(rems(13. / 16.))
                .text_color(ui::muted())
                .whitespace_normal()
                .child(text.to_string()),
        )
        .into_any_element()
}

/// The open questions of agent `session` as a card above its chat's
/// composer, answered there as under its row in the panel.
pub(crate) fn question_card(session: Option<&str>, cx: &mut App) -> Option<AnyElement> {
    let session = session?;
    let project = {
        let projects = super::get(cx)?;
        let (project, _) = projects.of_session(session)?;
        let view = projects.view(project)?;
        if super::asks::questions_of(view, session).is_empty() {
            return None;
        }
        project.to_string()
    };
    let kept = super::get(cx)?.cards.borrow().get(session).cloned();
    let card = match kept {
        Some(card) => card,
        None => {
            let card =
                cx.new(|_| super::asks::AskView::new(&project, session, super::asks::Place::Card));
            super::get(cx)?
                .cards
                .borrow_mut()
                .insert(session.to_string(), card.clone());
            card
        }
    };
    Some(card.into_any_element())
}

/// How many threads show by name above the composer, and from which width
/// of the line on more than one does.
const NAMED: usize = 2;
const WIDE_PX: f32 = 420.;

/// How long the line stays after the last thread rested.
const LINGER: std::time::Duration = std::time::Duration::from_millis(1500);

/// The line above the composer of orchestrator `session`: the threads at
/// work now, by name while there is room, the others as a number that opens
/// the panel. None while no thread works.
pub(crate) fn working(
    session: Option<&str>,
    width: f32,
    window: &mut Window,
    cx: &mut App,
) -> Option<Div> {
    let projects = super::get(cx)?;
    let (project, role) = projects.of_session(session?)?;
    if role != ProjectRole::Orchestrator {
        return None;
    }
    let view = projects.view(project)?;
    let now = now_ms();
    let groups = threads::groups(view, projects, now, "");
    let mut working = groups.get(Group::Working).to_vec();
    // A message often sets a thread to work again at once: the line stays a
    // moment after the last one rested, with those it had.
    let mut wake = None;
    // The executor's clock: the test clock in tests.
    let clock = cx.background_executor().now();
    {
        let mut lingering = projects.linger.borrow_mut();
        if !working.is_empty() {
            let kept = (working.clone(), clock, false);
            lingering.insert(project.to_string(), kept);
        } else if let Some((last, since, woken)) = lingering.get_mut(project) {
            match LINGER.checked_sub(clock.saturating_duration_since(*since)) {
                Some(left) if !left.is_zero() => {
                    working = last.clone();
                    if !std::mem::replace(woken, true) {
                        wake = Some(left + std::time::Duration::from_millis(20));
                    }
                }
                _ => {
                    lingering.remove(project);
                }
            }
        }
    }
    // Drawn again once the moment is over, also with reduced motion.
    if let Some(left) = wake {
        cx.spawn(async move |cx| {
            cx.background_executor().timer(left).await;
            cx.update(|cx| cx.refresh_windows());
        })
        .detach();
    }
    let _ = &window;
    if working.is_empty() {
        return None;
    }
    let named = working.len().min(if width >= WIDE_PX { NAMED } else { 1 });
    let names: Vec<&str> = working.iter().map(|t| t.name.as_str()).collect();
    let said = format!(
        "{}: {}",
        language::text(cx, "projects.working"),
        names.join(", ")
    );
    let mut chip = h_flex()
        .id("project-working")
        .role(Role::Group)
        .aria_label(said)
        .debug_selector(|| "project-working".into())
        .min_w_0()
        .max_w_full()
        .gap_1p5()
        .px_2()
        .h(rems(26. / 16.))
        .rounded_lg()
        .bg(ui::surface())
        .border_1()
        .border_color(ui::border())
        .text_size(rems(12. / 16.))
        .child(ui::spinner(gpui_kit::component::Size::XSmall, ui::accent()))
        .child(
            div()
                .flex_none()
                .text_color(ui::fg())
                .child(language::text(cx, "projects.working")),
        );
    for thread in &working[..named] {
        let (session, title) = (thread.conversation.clone(), thread.name.clone());
        let quiet = match thread.quiet {
            Some(gentle_core::projects::threads::Quiet::Minutes(minutes)) => {
                Some(format!("· {}", threads::quiet_words(minutes, cx)))
            }
            _ => None,
        };
        chip = chip.child(ui::tab_stop(
            h_flex()
                .id(SharedString::from(format!(
                    "project-working-{}",
                    thread.conversation
                )))
                .debug_selector({
                    let id = format!("project-working-{}", thread.conversation);
                    move || id
                })
                .role(Role::Button)
                .aria_label(
                    language::text(cx, "projects.open_thread_named").replace("{}", &thread.name),
                )
                .min_w_0()
                .gap_1()
                .rounded_md()
                .border_1()
                .border_color(transparent_black())
                .cursor_pointer()
                .text_color(ui::muted())
                .hover(|s| s.text_color(ui::fg()))
                .on_click(move |_, window, cx| {
                    window.dispatch_action(
                        Box::new(OpenThread {
                            session: session.clone(),
                            title: title.clone(),
                        }),
                        cx,
                    )
                })
                .child(div().min_w_0().truncate().child(thread.name.clone()))
                .children(
                    quiet.map(|quiet| div().flex_none().text_color(ui::warning()).child(quiet)),
                ),
        ));
    }
    let more = working.len() - named;
    if more > 0 {
        chip = chip.child(ui::tab_stop(
            div()
                .id("project-working-more")
                .debug_selector(|| "project-working-more".into())
                .role(Role::Button)
                .aria_label(
                    language::text(cx, "projects.also_working_label")
                        .replace("{}", &more.to_string()),
                )
                .flex_none()
                .rounded_md()
                .border_1()
                .border_color(transparent_black())
                .cursor_pointer()
                .text_color(ui::muted())
                .hover(|s| s.text_color(ui::fg()))
                .on_click(|_, window, cx| window.dispatch_action(Box::new(ShowPanel), cx))
                .child(
                    language::text(cx, "projects.also_working").replace("{}", &more.to_string()),
                ),
        ));
    }
    Some(h_flex().w_full().min_w_0().px_1().pb_1().child(chip))
}

/// What a starter does with its first message: puts it in the composer.
pub(crate) type Pick = Rc<dyn Fn(String, &mut Window, &mut App)>;

/// The ways to begin in the empty chat of orchestrator `session`: a greeting
/// and a few first messages, each put in the composer for the person to
/// change and send. None once anything happened in it.
pub(crate) fn starters(session: Option<&str>, pick: Pick, cx: &App) -> Option<Div> {
    let projects = super::get(cx)?;
    let (project, role) = projects.of_session(session?)?;
    if role != ProjectRole::Orchestrator {
        return None;
    }
    let name = projects
        .summary(project)
        .map(|summary| summary.name.clone())
        .unwrap_or_default();
    let folder = projects.view(project).map(|view| view.folder.clone());
    let person = std::env::var("USER").ok().filter(|name| !name.is_empty());
    let greeting = match person {
        Some(person) => language::text(cx, "projects.greeting")
            .replacen("{}", &capitalized(&person), 1)
            .replacen("{}", &name, 1),
        None => language::text(cx, "projects.greeting_plain").replace("{}", &name),
    };
    let mut row = h_flex().flex_wrap().gap_2();
    let mut starters: Vec<(&str, IconName, &'static str, String)> = vec![(
        "recent",
        IconName::Clock,
        "projects.start.recent",
        language::text(cx, "projects.start.recent_text"),
    )];
    if let Some(folder) = folder {
        starters.push((
            "repo",
            IconName::GitFork,
            "projects.start.repo",
            language::text(cx, "projects.start.repo_text").replace("{}", &folder),
        ));
    }
    starters.push((
        "plan",
        IconName::ListChecks,
        "projects.start.plan",
        language::text(cx, "projects.start.plan_text"),
    ));
    starters.push((
        "tools",
        IconName::LayoutGrid,
        "projects.start.tools",
        language::text(cx, "projects.start.tools_text"),
    ));
    for (name, icon, label, text) in starters {
        let pick = pick.clone();
        let selector = format!("project-start-{name}");
        row = row.child(ui::tab_stop(
            h_flex()
                .id(SharedString::from(selector.clone()))
                .debug_selector(move || selector)
                .role(Role::Button)
                .aria_label(language::text(cx, label))
                .gap_1p5()
                .px_3()
                .h(rems(30. / 16.))
                .rounded_lg()
                .bg(ui::surface())
                .border_1()
                .border_color(ui::border())
                .cursor_pointer()
                .text_size(rems(13. / 16.))
                .text_color(ui::fg())
                .hover(|s| s.bg(ui::surface_hover()))
                .on_click(move |_, window, cx| pick(text.clone(), window, cx))
                .child(Icon::new(icon).xsmall().text_color(ui::muted()))
                .child(language::text(cx, label)),
        ));
    }
    Some(
        v_flex()
            .debug_selector(|| "project-starters".into())
            .w_full()
            .gap_3()
            .pt_6()
            .child(
                div()
                    .text_size(rems(14. / 16.))
                    .text_color(ui::fg())
                    .whitespace_normal()
                    .child(greeting),
            )
            .child(row),
    )
}

/// The first word of `name`, starting with a capital.
fn capitalized(name: &str) -> String {
    let first = name.split_whitespace().next().unwrap_or(name);
    let mut letters = first.chars();
    match letters.next() {
        Some(head) => head.to_uppercase().chain(letters).collect(),
        None => String::new(),
    }
}

#[cfg(test)]
mod tests {
    // Not a glob: GPUI exports a `test` attribute that would shadow `#[test]`.
    use super::{
        ASK, DELIVER, DELIVERY, Item, MESSAGE, NEWS, START, Shape, Stand, answered,
        answered_in_card, asked, capitalized, delivered_by, handed, handed_in, heard_before_report,
        hides, only_drawn, scripts, shape, stand, without_drawn,
    };
    use serde_json::json;

    fn tool(name: &str, args: serde_json::Value) -> Item {
        Item::Tool {
            call_id: "c".into(),
            name: name.into(),
            args,
            status: gentle_core::transcript::ToolStatus::Done,
            output: String::new(),
            images: vec![],
            details: serde_json::Value::Null,
            duration_ms: None,
        }
    }

    /// A4: only a call that worked hands work to a thread: one the engine
    /// refused (a start with `wait`) draws no line, as in the original.
    #[test]
    fn a_refused_call_hands_nothing() {
        let start = |status| {
            let mut item = tool(START, serde_json::json!({"name": "Alpha"}));
            if let Item::Tool { status: s, .. } = &mut item {
                *s = status;
            }
            item
        };
        use gentle_core::transcript::ToolStatus;
        assert_eq!(handed(&start(ToolStatus::Done)), Some("Alpha".into()));
        assert_eq!(handed(&start(ToolStatus::Failed)), None);
        let refused_message = {
            let mut item = tool(MESSAGE, serde_json::json!({"to": "Alpha", "wait": true}));
            if let Item::Tool { status, .. } = &mut item {
                *status = ToolStatus::Failed;
            }
            item
        };
        assert!(handed_in([&start(ToolStatus::Failed), &refused_message]).is_empty());
    }

    /// The engine's own messages never show, and a delivery never passes for
    /// the person's words.
    #[test]
    fn the_engine_s_messages_never_show() {
        let deliver = Item::User {
            text: format!("{DELIVER} {{\"id\":\"d1\"}}"),
            images: vec![],
        };
        assert!(hides(&deliver));
        let news = Item::Custom {
            kind: NEWS.into(),
            text: "x".into(),
            details: json!(null),
        };
        assert!(hides(&news));
        let said = Item::User {
            text: "Fix the crash".into(),
            images: vec![],
        };
        assert!(!hides(&said));
        let report = Item::Custom {
            kind: DELIVERY.into(),
            text: "done".into(),
            details: json!({"id": "d", "kind": "report", "from": "Docs"}),
        };
        assert!(!hides(&report));
    }

    /// Several starts in one message share a line, each thread once; a
    /// message to the orchestrator is none.
    #[test]
    fn calls_name_each_thread_once_in_order() {
        let items = [
            tool(START, json!({"name": "Docs", "task": "a"})),
            tool(MESSAGE, json!({"to": "Tests", "message": "b"})),
            tool(MESSAGE, json!({"to": "Docs", "message": "c"})),
            tool(MESSAGE, json!({"to": "main", "message": "d"})),
            tool("bash", json!({"command": "ls"})),
        ];
        assert_eq!(handed_in(&items), ["Docs", "Tests"]);
        assert_eq!(handed(&items[3]), None);
        assert_eq!(capitalized("maya lopez"), "Maya");
    }

    fn delivery(kind: &str, from: &str, session: Option<&str>) -> Item {
        let mut details = json!({"id": "d", "kind": kind, "from": from});
        if let Some(session) = session {
            details["session"] = json!(session);
        }
        Item::Custom {
            kind: DELIVERY.into(),
            text: "said".into(),
            details,
        }
    }

    /// Polish 6: the session a delivery names wins over its name, which an
    /// older one carries alone.
    #[test]
    fn a_delivery_names_its_thread_by_session_when_it_can() {
        let (name, session) = delivered_by(&json!({"from": "Docs", "session": "t7"}));
        assert_eq!((name.as_str(), session.as_deref()), ("Docs", Some("t7")));
        let (name, session) = delivered_by(&json!({"from": "Docs"}));
        assert_eq!((name.as_str(), session), ("Docs", None));
    }

    /// A8: what the engine notes for an agent draws nothing, as in the
    /// original: what came in while a thread ran (`heard` from Projects),
    /// with or without a report after it, and a "go on" (`task` from
    /// Projects). News of a pull request stays, as the original shows it.
    #[test]
    fn the_engine_s_notes_draw_nothing() {
        assert!(hides(&delivery("heard", "Projects", Some("t1"))));
        assert!(hides(&delivery("task", "Projects", Some("t1"))));
        assert!(!hides(&delivery("pull", "Projects", Some("t1"))));
        assert!(!hides(&delivery("task", "main", Some("o1"))));
        assert!(!hides(&delivery("heard", "Docs", Some("t1"))));
        assert!(!hides(&delivery("report", "Docs", Some("t1"))));
    }

    /// A heard of a thread (one that wrote to main) keeps its line; an older
    /// one, with no session, and the report after it draw one line.
    #[test]
    fn heard_and_its_report_are_one_line() {
        let said = Item::User {
            text: "more".into(),
            images: vec![],
        };
        let pair = [
            delivery("heard", "Docs", Some("t1")),
            delivery("report", "Docs", Some("t1")),
        ];
        assert!(
            !heard_before_report(&pair, 0),
            "a thread's heard keeps its line"
        );
        let older = [
            delivery("heard", "Docs", None),
            delivery("report", "Docs", None),
        ];
        assert!(heard_before_report(&older, 0));
        assert!(!heard_before_report(&older, 1), "the report keeps its line");
        let alone = [delivery("heard", "Docs", None)];
        assert!(!heard_before_report(&alone, 0));
        let other = [
            delivery("heard", "Docs", None),
            delivery("report", "Tests", None),
        ];
        assert!(!heard_before_report(&other, 0));
        let apart = [
            delivery("heard", "Docs", None),
            said,
            delivery("report", "Docs", None),
        ];
        assert!(!heard_before_report(&apart, 0));
    }

    /// B7: calls of one assistant message are one script and one line;
    /// calls of separate messages are separate.
    #[test]
    fn each_script_has_its_own_line() {
        let said = || Item::Assistant {
            blocks: vec![],
            streaming: false,
            error: None,
        };
        let items = [
            said(),
            tool(START, json!({"name": "Alpha", "task": "a"})),
            said(),
            tool(START, json!({"name": "Beta", "task": "b"})),
            tool(MESSAGE, json!({"to": "Gamma", "message": "c"})),
            tool("bash", json!({"command": "ls"})),
        ];
        assert_eq!(
            scripts(&items),
            [
                (1, vec!["Alpha".to_string()]),
                (3, vec!["Beta".to_string(), "Gamma".to_string()])
            ]
        );
    }

    /// Polish 3: thread calls are counted by their line, not as tools.
    #[test]
    fn a_run_of_thread_calls_is_only_their_line() {
        let calls = [
            tool(START, json!({"name": "Docs", "task": "a"})),
            tool(MESSAGE, json!({"to": "Tests", "message": "b"})),
        ];
        assert!(only_drawn(&calls, true));
        let mixed = [
            tool(START, json!({"name": "Docs", "task": "a"})),
            tool("bash", json!({"command": "ls"})),
        ];
        assert!(!only_drawn(&mixed, true));
        let rest = without_drawn(&mixed, true);
        assert_eq!(rest.len(), 1);
        assert!(matches!(&rest[0], Item::Tool { name, .. } if name == "bash"));
    }

    /// The card of an answer has the person's words, never what is there for
    /// the agent alone.
    #[test]
    fn an_answer_shows_the_persons_words_only() {
        let settled =
            |rest: &str| format!("Your question is settled: {{\"request\":\"q-1\",{rest}}}");
        let words = "Use \"main\",\nnot {dev}.";
        let given = settled(&format!(
            "\"status\":\"resolved\",\"answer\":{{\"text\":{}}}",
            json!(words)
        ));
        assert_eq!(answered(&given).as_deref(), Some(words));
        assert_eq!(answered(&settled("\"status\":\"declined\"")), None);
        // Another version's words stay as they are.
        assert_eq!(answered("It is {done}").as_deref(), Some("It is {done}"));
    }

    /// Questions: an `answer` delivery is the person's answer, a report or
    /// what was heard its thread's line, anything else a quote.
    #[test]
    fn each_delivery_has_its_shape() {
        assert_eq!(
            shape(&json!({"kind": "answer", "from": "person"})),
            Shape::Answer
        );
        assert_eq!(
            shape(&json!({"kind": "report", "from": "Docs"})),
            Shape::Line
        );
        assert_eq!(
            shape(&json!({"kind": "heard", "from": "Docs"})),
            Shape::Line
        );
        assert_eq!(
            shape(&json!({"kind": "report", "from": "Projects"})),
            Shape::Quote
        );
        assert_eq!(
            shape(&json!({"kind": "task", "from": "main"})),
            Shape::Quote
        );
    }

    /// A call of `project_ask` as the engine answered it.
    fn ask_call(question: &str, output: &str, status: gentle_core::transcript::ToolStatus) -> Item {
        Item::Tool {
            call_id: "a".into(),
            name: ASK.into(),
            args: json!({"question": question, "choices": ["Yes", "No"]}),
            status,
            output: output.into(),
            images: vec![],
            details: serde_json::Value::Null,
            duration_ms: None,
        }
    }

    fn answer_of(request: &str, words: Option<&str>) -> Item {
        let text = match words {
            Some(words) => format!(
                "Your question is settled: {{\"request\":\"{request}\",\"status\":\"resolved\",\"answer\":{{\"text\":{}}}}}",
                json!(words)
            ),
            None => format!(
                "Your question is settled: {{\"request\":\"{request}\",\"status\":\"declined\"}}"
            ),
        };
        Item::Custom {
            kind: DELIVERY.into(),
            text,
            details: json!({"id": "d", "kind": "answer", "from": "person", "session": "t1"}),
        }
    }

    /// B1, G15: a question stays where it was asked, and says where it
    /// stands: open while its agent still has it open; answered with the
    /// person's words or declined, by the answer later in the conversation;
    /// settled with no answer known; nothing said while its project isn't in
    /// view or the call still runs.
    #[test]
    fn a_question_says_where_it_stands() {
        use gentle_core::transcript::ToolStatus;
        let open = |id: &str| "{\"request\":\"ID\",\"status\":\"open\"}".replace("ID", id);
        let said = Item::Assistant {
            blocks: vec![],
            streaming: false,
            error: None,
        };
        let asking = [ask_call("Ship it?", "", ToolStatus::Running)];
        assert_eq!(stand(&asking, 0, Some(&[])), Stand::Asking);
        let waits = [ask_call("Ship it?", &open("q-1"), ToolStatus::Done)];
        assert_eq!(stand(&waits, 0, Some(&["q-1".into()])), Stand::Waiting);
        assert_eq!(stand(&waits, 0, Some(&[])), Stand::Settled);
        assert_eq!(stand(&waits, 0, None), Stand::Unknown);
        let yes = [
            waits[0].clone(),
            said.clone(),
            answer_of("q-1", Some("Yes")),
        ];
        assert_eq!(stand(&yes, 0, Some(&[])), Stand::Answered("Yes".into()));
        assert_eq!(stand(&yes, 0, None), Stand::Answered("Yes".into()));
        let no = [waits[0].clone(), answer_of("q-1", None)];
        assert_eq!(stand(&no, 0, None), Stand::Declined);
        // Another question's answer isn't this one's.
        let other = [waits[0].clone(), answer_of("q-2", Some("No"))];
        assert_eq!(stand(&other, 0, Some(&[])), Stand::Settled);
        // News the engine puts ahead of the call's answer is passed over.
        let news = format!("[projects] Alpha reported.\n{}", open("q-3"));
        let behind = [ask_call("Ship it?", &news, ToolStatus::Done)];
        assert_eq!(asked(&behind[0]).unwrap().request.as_deref(), Some("q-3"));
        // A call the engine refused asks nothing, and an older one whose
        // answer names no question stands unknown.
        assert_eq!(
            asked(&ask_call("Ship it?", "projects: no", ToolStatus::Failed)),
            None
        );
        let unnamed = [ask_call("Ship it?", "asked", ToolStatus::Done)];
        assert_eq!(stand(&unnamed, 0, Some(&[])), Stand::Unknown);
    }

    /// The answer shows in its question's card, not twice: its own card
    /// only where its question isn't in the conversation.
    #[test]
    fn an_answer_is_said_once() {
        use gentle_core::transcript::ToolStatus;
        let call = ask_call(
            "Ship it?",
            "{\"request\":\"q-1\",\"status\":\"open\"}",
            ToolStatus::Done,
        );
        let both = [call.clone(), answer_of("q-1", Some("Yes"))];
        assert!(answered_in_card(&both, 1));
        assert!(!answered_in_card(&both, 0));
        let alone = [answer_of("q-1", Some("Yes"))];
        assert!(!answered_in_card(&alone, 0), "an older conversation's");
        let other = [call, answer_of("q-9", None)];
        assert!(!answered_in_card(&other, 1));
    }

    /// A question is drawn by the project, as a card: a run's summary
    /// doesn't count it, in a thread's conversation as in an orchestrator's.
    #[test]
    fn a_question_is_no_step_of_a_run() {
        use gentle_core::transcript::ToolStatus;
        let call = ask_call("Ship it?", "", ToolStatus::Done);
        assert!(only_drawn([&call], false));
        let mixed = [call, tool("bash", json!({"command": "ls"}))];
        assert_eq!(without_drawn(&mixed, false).len(), 1);
        let started = tool(START, json!({"name": "Docs", "task": "a"}));
        assert!(!only_drawn([&started], false), "a thread's calls are steps");
    }
}
