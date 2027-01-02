//! One thread in the panel's list: how it stands, its name and line, its
//! time or the dot while it has something new, and, under it,
//! what it made: the machine it runs on when that isn't the project's own,
//! its pull requests by their state on GitHub with their checks, its files.
//! Its question stands under it, whole; its acts beside its name.

use gentle_core::projects::model::{Checks, PullStateKind};
use gentle_core::projects::steps::file_name;
use gentle_core::projects::threads::{Group, Quiet, Thread, pull_groups};
use gpui_kit::assets::IconName;
use gpui_kit::component::input::Input;
use gpui_kit::component::{Icon, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use pi_rpc::remote::relay::projects::ThreadAct;

use super::files::{self, Source};
use super::panel::{PanelEvent, ProjectPanel};
use super::threads;
use crate::shared::{language, ui};

/// How many pictures a thread made its row draws, and how many of its other
/// files it names, as the original's: all of them are in Context.
const PICTURES: usize = 3;
const OTHERS: usize = 2;

/// What the row needs besides the rules' thread.
pub(super) struct RowOf<'a> {
    pub project: &'a str,
    pub thread: &'a Thread,
    pub is_new: bool,
    /// The machine it runs on, when that isn't the project's own.
    pub machine: Option<String>,
    /// Why that machine can't be reached now: what shows is its last state.
    pub offline: Option<String>,
    pub now: i64,
    /// Its questions, drawn.
    pub asks: Option<AnyElement>,
    /// Whether it waits on the person with questions the panel shows.
    pub asking: bool,
    /// Its new name while it is being renamed.
    pub renaming: Option<Entity<gpui_kit::component::input::InputState>>,
    /// What gives its row the keyboard, for the arrows.
    pub focus: FocusHandle,
    /// Its menu is open, with what gives its first item the keyboard.
    pub menu: Option<FocusHandle>,
    /// Its run goes on (it may ask meanwhile).
    pub busy: bool,
}

/// What a row says, in one line: name, state (with its quiet time), line,
/// machine and its link, pull requests, news and time.
fn summary(row: &RowOf<'_>, line: Option<&str>, cx: &App) -> String {
    let thread = row.thread;
    let mut parts = vec![thread.name.clone(), threads::stand(thread, cx)];
    parts.extend(line.map(str::to_string));
    parts.extend(row.machine.clone());
    if let Some(why) = &row.offline {
        parts.push(format!("{}: {why}", language::text(cx, "projects.offline")));
    }
    // In the order the chips are drawn.
    for group in pull_groups(&thread.pulls) {
        match group.pulls.as_slice() {
            [pull] => {
                let (_, _, words) = threads::pull_words(pull, cx);
                parts.push(
                    language::text(cx, "projects.pull")
                        .replacen("{}", &pull.number, 1)
                        .replacen("{}", &words, 1),
                );
            }
            pulls => parts.push(threads::pull_count(group.state, pulls.len(), cx)),
        }
    }
    if row.is_new {
        parts.push(language::text(cx, "projects.new_activity"));
    }
    if thread.quiet.is_none() && thread.at > 0 {
        parts.push(threads::ago(row.now, thread.at, cx));
    }
    parts.join(", ")
}

/// A group's mark: how a thread stands.
pub(crate) fn mark(group: Group) -> AnyElement {
    let (icon, color) = match group {
        Group::Needs => (IconName::CircleDot, ui::warning()),
        Group::Ready => (IconName::CircleCheck, ui::success()),
        Group::Failed => (IconName::CircleAlert, ui::danger()),
        Group::Working => {
            return ui::spinner(gpui_kit::component::Size::XSmall, ui::accent()).into_any_element();
        }
        Group::Waiting => (IconName::CirclePause, ui::muted()),
        Group::Idle => (IconName::CircleDashed, ui::faint()),
        Group::Resolved => (IconName::Check, ui::faint()),
    };
    Icon::new(icon)
        .xsmall()
        .text_color(color)
        .into_any_element()
}

pub(super) fn render(
    mut row: RowOf<'_>,
    window: &mut Window,
    cx: &mut Context<ProjectPanel>,
) -> Stateful<Div> {
    let thread = row.thread;
    let session = thread.conversation.clone();
    let id = |part: &str| format!("project-thread-{session}-{part}");
    let line = if row.asking {
        None
    } else if thread.group == Group::Failed {
        thread
            .reason
            .as_deref()
            .map(|reason| threads::failure(reason, cx))
            .or_else(|| thread.line.clone())
    } else {
        // Its steps are on its card, as in the original.
        thread.line.clone()
    };
    let name: AnyElement = match row.renaming.clone() {
        Some(input) => ui::field()
            .h(rems(26. / 16.))
            .flex_1()
            .debug_selector({
                let id = id("name");
                move || id
            })
            .child(Input::new(&input).appearance(false).small())
            .into_any_element(),
        None => div()
            .flex_1()
            .min_w_0()
            .truncate()
            .text_size(rems(13. / 16.))
            .text_color(if thread.group == Group::Resolved {
                ui::muted()
            } else {
                ui::fg()
            })
            .child(thread.name.clone())
            .into_any_element(),
    };
    let time = if row.is_new {
        Some(
            div()
                .flex_none()
                .size(rems(7. / 16.))
                .rounded_full()
                .bg(ui::info())
                .id(SharedString::from(id("new-dot")))
                .role(Role::Image)
                .aria_label(language::text(cx, "projects.new_activity"))
                .debug_selector({
                    let id = id("new");
                    move || id
                })
                .into_any_element(),
        )
    } else if thread.quiet.is_none() && thread.at > 0 {
        Some(
            div()
                .flex_none()
                .text_size(rems(ui::SIDEBAR_METADATA_SIZE / 16.))
                .text_color(ui::faint())
                .child(threads::ago(row.now, thread.at, cx))
                .into_any_element(),
        )
    } else {
        None
    };
    let open_label = language::text(cx, "projects.open_thread_named").replace("{}", &thread.name);
    let (open_session, open_title) = (session.clone(), thread.name.clone());
    let (keys, menu_at) = (session.clone(), session.clone());
    let head = ui::tab_stop(
        h_flex()
            .id(SharedString::from(id("open")))
            .track_focus(&row.focus)
            .on_key_down(cx.listener(move |this, event: &KeyDownEvent, window, cx| {
                let pressed = &event.keystroke;
                let shift = pressed.modifiers.shift;
                match pressed.key.as_str() {
                    "down" => this.step_thread(&keys, 1, window, cx),
                    "up" => this.step_thread(&keys, -1, window, cx),
                    "f10" if shift => this.open_thread_menu(&keys, window, cx),
                    "menu" => this.open_thread_menu(&keys, window, cx),
                    _ => return,
                }
                cx.stop_propagation();
            }))
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(move |this, _, window, cx| {
                    cx.stop_propagation();
                    this.open_thread_menu(&menu_at, window, cx);
                }),
            )
            .debug_selector({
                let id = id("open");
                move || id
            })
            .role(Role::Button)
            .aria_label(open_label)
            .w_full()
            .min_w_0()
            .gap_2()
            .px_1()
            .py_1()
            .rounded_md()
            .border_1()
            .border_color(transparent_black())
            .cursor_pointer()
            .hover(|s| s.bg(ui::surface_hover()))
            .on_click(cx.listener(move |_, _, _, cx| {
                cx.emit(PanelEvent::OpenThread {
                    session: open_session.clone(),
                    title: open_title.clone(),
                })
            })),
    )
    .child(div().flex_none().w(rems(1.)).child(mark(thread.group)))
    .child(name)
    .children(time)
    .child(menu_button(&session, row.menu.is_some(), cx));
    let mut column = v_flex()
        .id(SharedString::from(format!("project-thread-{session}")))
        .debug_selector({
            let session = session.clone();
            move || format!("project-thread-{session}")
        })
        // One structured label for a screen reader and for automation.
        .role(Role::ListItem)
        .aria_label(summary(&row, line.as_deref(), cx))
        .group("project-thread")
        .w_full()
        .gap_0p5()
        .child(head);
    let indent = rems(26. / 16.);
    if let Some(focus) = &row.menu {
        column = column.child(menu(&session, focus, cx).ml(indent));
    }
    if let Some(line) = line {
        column = column.child(
            div()
                .pl(indent)
                .pr_1()
                .min_w_0()
                .truncate()
                .text_xs()
                .text_color(ui::muted())
                .child(line),
        );
    }
    column = column.children(
        row.asks
            .take()
            .map(|asks| div().w_full().pl(indent).child(asks)),
    );
    if let Some(quiet) = thread.quiet {
        // One nothing was heard of has Stop here unless its acts have it.
        let stops = match quiet {
            Quiet::Minutes(_) => thread.group == Group::Working,
            Quiet::Unheard => !row.busy,
        };
        let stop = stops.then(|| stop_button(row.project, thread, cx));
        column = column.child(
            h_flex()
                .pl(indent)
                .gap_2()
                .debug_selector({
                    let id = id("quiet");
                    move || id
                })
                .child(
                    div()
                        .text_xs()
                        .text_color(ui::warning())
                        .child(threads::stand(thread, cx)),
                )
                .children(stop),
        );
    }
    let outputs = outputs(&row, cx);
    column = column.children(outputs.map(|outputs| outputs.pl(indent)));
    column.child(acts(&row, window, cx).pl(indent))
}

/// An act of a row as a quiet word that lines up with the text above it.
fn act(
    selector: String,
    label: String,
    tip: Option<String>,
    on_click: impl Fn(&mut ProjectPanel, &mut Window, &mut Context<ProjectPanel>) + 'static,
    cx: &mut Context<ProjectPanel>,
) -> Stateful<Div> {
    let tip: Option<SharedString> = tip.map(Into::into);
    ui::tab_stop(
        div()
            .id(SharedString::from(selector.clone()))
            .debug_selector(move || selector)
            .role(Role::Button)
            .aria_label(label.clone())
            .flex_none()
            .rounded_sm()
            .border_1()
            .border_color(transparent_black())
            .cursor_pointer()
            .text_xs()
            .text_color(ui::muted())
            .hover(|s| s.text_color(ui::fg()))
            .when_some(tip, |d, tip| {
                d.tooltip(move |window, cx| ui::tooltip(tip.clone()).build(window, cx))
            })
            .on_click(cx.listener(move |this, _, window, cx| on_click(this, window, cx))),
    )
    .child(label)
}

/// Stop: the one its own composer has, one press, for a run that seems to
/// hang. What it did stays as it is.
fn stop_button(project: &str, thread: &Thread, cx: &mut Context<ProjectPanel>) -> AnyElement {
    let (project, session) = (project.to_string(), thread.conversation.clone());
    act(
        format!("project-thread-{session}-stop"),
        language::text(cx, "projects.stop"),
        Some(language::text(cx, "projects.stop_named").replace("{}", &thread.name)),
        move |_, _, cx| super::client::thread_act(&project, &session, ThreadAct::Stop, cx),
        cx,
    )
    .into_any_element()
}

/// Resolve or Reopen, and Stop while it works: a resting thread can be
/// resolved, as resolving stops it. Rename is in the row's menu.
fn acts(row: &RowOf<'_>, _window: &mut Window, cx: &mut Context<ProjectPanel>) -> Div {
    let thread = row.thread;
    let session = thread.conversation.clone();
    let (part, key, doing) = match thread.group {
        Group::Resolved => ("reopen", "projects.reopen", ThreadAct::Reopen),
        Group::Working if thread.quiet.is_some() => return h_flex(),
        Group::Working => ("stop", "projects.stop", ThreadAct::Stop),
        // One that asks while its run goes on stops from its row too:
        // resolving waits until it rests, as the original offers it.
        _ if row.busy => ("stop", "projects.stop", ThreadAct::Stop),
        _ => ("resolve", "projects.resolve", ThreadAct::Resolve),
    };
    let project = row.project.to_string();
    let of = session.clone();
    h_flex().gap_3().child(act(
        format!("project-thread-{session}-{part}"),
        language::text(cx, key),
        None,
        move |_, _, cx| super::client::thread_act(&project, &of, doing.clone(), cx),
        cx,
    ))
}

/// The ⋯ that opens a row's menu.
fn menu_button(session: &str, open: bool, cx: &mut Context<ProjectPanel>) -> Stateful<Div> {
    let selector = format!("project-thread-{session}-menu");
    let of = session.to_string();
    ui::tab_stop(
        div()
            .id(SharedString::from(selector.clone()))
            .debug_selector(move || selector)
            .role(Role::Button)
            .aria_label(language::text(cx, "projects.thread_menu"))
            .aria_expanded(open)
            // What it is, until it opened its menu: never over the menu.
            .when(!open, |d| {
                d.tooltip(super::tips::tip(language::text(cx, "projects.thread_menu")))
            })
            .flex_none()
            .size(rems(18. / 16.))
            .flex()
            .items_center()
            .justify_center()
            .rounded_md()
            .border_1()
            .border_color(transparent_black())
            .text_color(ui::faint())
            .hover(|s| s.bg(ui::surface_hover()).text_color(ui::fg()))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_click(cx.listener(move |this, _, window, cx| {
                cx.stop_propagation();
                if this.thread_menu() == Some(of.as_str()) {
                    this.close_thread_menu(cx);
                } else {
                    this.open_thread_menu(&of, window, cx);
                }
            })),
    )
    .child(Icon::new(IconName::Ellipsis).xsmall())
}

/// A row's menu: Rename. Escape closes it.
fn menu(session: &str, focus: &FocusHandle, cx: &mut Context<ProjectPanel>) -> Stateful<Div> {
    let of = session.to_string();
    let label = language::text(cx, "projects.rename");
    let selector = format!("project-thread-{session}-rename");
    let rename = div()
        .id(SharedString::from(selector.clone()))
        .debug_selector(move || selector)
        .track_focus(&focus.clone().tab_index(0).tab_stop(true))
        .role(Role::MenuItem)
        .aria_label(label.clone())
        .w_full()
        .px_2()
        .py_1()
        .rounded_md()
        .border_1()
        .border_color(transparent_black())
        .focus_visible(|s| s.border_color(ui::petal()))
        .cursor_pointer()
        .text_sm()
        .text_color(ui::fg())
        .hover(|s| s.bg(ui::surface_hover()))
        .on_key_down(cx.listener({
            let of = of.clone();
            move |this, event: &KeyDownEvent, window, cx| {
                let pressed = &event.keystroke;
                if matches!(pressed.key.as_str(), "enter" | "space") {
                    this.close_thread_menu(cx);
                    this.start_rename(&of, window, cx);
                    cx.stop_propagation();
                }
            }
        }))
        .on_click(cx.listener(move |this, _, window, cx| {
            this.close_thread_menu(cx);
            this.start_rename(&of, window, cx);
        }))
        .child(label);
    v_flex()
        .id(SharedString::from(format!(
            "project-thread-{session}-menu-list"
        )))
        .role(Role::Menu)
        .w(rems(160. / 16.))
        .p_1()
        .rounded_lg()
        .bg(ui::popover_bg())
        .border_1()
        .border_color(ui::border_strong())
        .on_key_down(cx.listener(|this, event: &KeyDownEvent, _, cx| {
            let pressed = &event.keystroke;
            if pressed.key == "escape" {
                this.close_thread_menu(cx);
                cx.stop_propagation();
            }
        }))
        .child(rename)
}

/// The machine, the pull requests and the files under a row; none when it
/// made nothing.
fn outputs(row: &RowOf<'_>, cx: &mut Context<ProjectPanel>) -> Option<Div> {
    let thread = row.thread;
    if row.machine.is_none()
        && row.offline.is_none()
        && thread.pulls.is_empty()
        && thread.files.is_empty()
    {
        return None;
    }
    let session = &thread.conversation;
    let mut chips = h_flex()
        .flex_wrap()
        .gap_1()
        .border_l_1()
        .border_color(ui::border())
        .pl_1p5();
    if let Some(machine) = &row.machine {
        chips = chips.child(
            chip(Icon::new(IconName::Laptop), machine.clone(), ui::muted()).debug_selector({
                let id = format!("project-thread-{session}-machine");
                move || id
            }),
        );
    }
    if let Some(why) = &row.offline {
        let tip: SharedString = why.clone().into();
        let selector = format!("project-thread-{session}-offline");
        chips = chips.child(
            chip(
                Icon::new(IconName::CircleSlash),
                language::text(cx, "projects.offline"),
                ui::warning(),
            )
            .id(SharedString::from(selector.clone()))
            .debug_selector(move || selector)
            .role(Role::Status)
            .aria_label(format!("{}: {why}", language::text(cx, "projects.offline")))
            .tooltip(move |window, cx| ui::tooltip(tip.clone()).build(window, cx)),
        );
    }
    for (at, group) in pull_groups(&thread.pulls).into_iter().enumerate() {
        let color = pull_color(group.state);
        let icon = Icon::new(pull_icon(group.state));
        let selector = format!("project-thread-{session}-pull-{at}");
        let checks_id = format!("{selector}-checks");
        if let [pull] = group.pulls.as_slice() {
            let (_, checks, words) = threads::pull_words(pull, cx);
            let label = language::text(cx, "projects.pull")
                .replacen("{}", &pull.number, 1)
                .replacen("{}", &words, 1);
            let title = pull
                .is
                .as_ref()
                .map(|is| is.title.clone())
                .unwrap_or_default();
            let tip: SharedString = if title.is_empty() {
                words.clone().into()
            } else {
                format!("{title}\n{words}").into()
            };
            let url = pull.url.clone();
            chips = chips.child(
                ui::tab_stop(
                    chip(icon, format!("#{}", pull.number), color)
                        .id(SharedString::from(selector.clone()))
                        .role(Role::Link)
                        .aria_label(label)
                        .debug_selector(move || selector)
                        .cursor_pointer()
                        .hover(|s| s.bg(ui::surface_hover()))
                        .tooltip(move |window, cx| ui::tooltip(tip.clone()).build(window, cx))
                        .on_click(move |_, _, cx| cx.open_url(&url)),
                )
                .children(check_mark(checks, checks_id.clone(), cx)),
            );
        } else {
            let failed =
                group.pulls.iter().any(|pull| {
                    pull.is
                        .as_ref()
                        .is_some_and(|is| is.checks == Checks::Failed)
                }) && !matches!(group.state, PullStateKind::Merged | PullStateKind::Closed);
            let listed: SharedString = group
                .pulls
                .iter()
                .map(|pull| {
                    let title = pull.is.as_ref().map(|is| is.title.as_str()).unwrap_or("");
                    format!("#{} {title}", pull.number).trim_end().to_string()
                })
                .collect::<Vec<_>>()
                .join("\n")
                .into();
            chips = chips.child(
                chip(
                    icon,
                    threads::pull_count(group.state, group.pulls.len(), cx),
                    color,
                )
                .id(SharedString::from(selector.clone()))
                .debug_selector(move || selector)
                .tooltip(move |window, cx| ui::tooltip(listed.clone()).build(window, cx))
                .children(
                    failed
                        .then(|| check_mark(Checks::Failed, checks_id.clone(), cx))
                        .flatten(),
                ),
            );
        }
    }
    // Pictures it made are drawn, small; its other files are named. Each
    // keeps its place in the thread's list in its id.
    let (mut pictures, mut others) = (0, 0);
    for (at, file) in thread.files.iter().enumerate() {
        let name = file_name(&file.path);
        let path = file.path.clone();
        let selector = format!("project-thread-{session}-file-{at}");
        let from = files::source(row.project, &file.machine, cx);
        let here = from.shows();
        let is_picture = super::previews::is_picture(&file.path);
        let look = (here && is_picture)
            .then(|| {
                // Looked at again when the thread was active since.
                let token = thread.at.to_string();
                let want = super::previews::Want::Large;
                super::previews::look(&from, &file.path, &token, want, cx)
            })
            .flatten();
        let said = files::said(&from, look.as_deref(), cx);
        let tip: SharedString = match &said {
            Some(said) => format!("{}\n{said}", file.path).into(),
            None => file.path.clone().into(),
        };
        // Another machine's picture keeps its place while it loads.
        let loading = is_picture && matches!(from, Source::There(_)) && look.is_none();
        let picture = look.and_then(|look| look.picture.clone());
        let open = cx.listener({
            let (from, project) = (from.clone(), row.project.to_string());
            move |_, _, window, cx| match &from {
                Source::Here => cx.emit(PanelEvent::OpenFile(path.clone().into())),
                Source::There(runner) => files::open_there(runner, &project, &path, window, cx),
                Source::Elsewhere => {}
            }
        });
        let mut label = language::text(cx, "projects.open_file").replace("{}", &name);
        if let Some(said) = &said {
            label = format!("{label}, {said}");
        }
        if !here {
            // A file of another machine: named, not opened on this computer.
            if others == OTHERS {
                continue;
            }
            others += 1;
            let said = format!("{name}: {}", language::text(cx, "projects.elsewhere"));
            let tip: SharedString = format!("{}\n{said}", file.path).into();
            chips = chips.child(
                chip(Icon::new(IconName::FileText), name.clone(), ui::muted())
                    .id(SharedString::from(selector.clone()))
                    .role(Role::Note)
                    .aria_label(said)
                    .debug_selector(move || selector)
                    .tooltip(move |window, cx| ui::tooltip(tip.clone()).build(window, cx)),
            );
            continue;
        }
        if picture.is_some() || loading {
            if pictures == PICTURES {
                continue;
            }
            pictures += 1;
            let drawn = format!("{selector}-picture");
            let waits = format!("{selector}-loading");
            chips = chips.child(ui::tab_stop(
                div()
                    .id(SharedString::from(selector.clone()))
                    .debug_selector(move || selector)
                    .role(Role::Button)
                    .aria_label(label)
                    .flex_none()
                    .w(rems(120. / 16.))
                    .h(rems(75. / 16.))
                    .rounded_md()
                    .overflow_hidden()
                    .border_1()
                    .border_color(ui::border())
                    .bg(ui::well())
                    .cursor_pointer()
                    .hover(|s| s.border_color(ui::border_strong()))
                    .tooltip(move |window, cx| ui::tooltip(tip.clone()).build(window, cx))
                    .on_click(open)
                    .map(|d| match picture {
                        Some(picture) => d.child(
                            img(picture)
                                .debug_selector(move || drawn)
                                .size_full()
                                .object_fit(ObjectFit::Cover),
                        ),
                        None => d.child(div().debug_selector(move || waits).size_full()),
                    }),
            ));
            continue;
        }
        if others == OTHERS {
            continue;
        }
        others += 1;
        chips = chips.child(ui::tab_stop(
            chip(Icon::new(IconName::FileText), name.clone(), ui::muted())
                .id(SharedString::from(selector.clone()))
                .role(Role::Button)
                .aria_label(label)
                .debug_selector(move || selector)
                .cursor_pointer()
                .hover(|s| s.bg(ui::surface_hover()))
                .tooltip(move |window, cx| ui::tooltip(tip.clone()).build(window, cx))
                .on_click(open),
        ));
    }
    Some(chips)
}

/// A small label with its icon.
fn chip(icon: Icon, text: String, color: Hsla) -> Div {
    h_flex()
        .flex_none()
        .max_w(rems(180. / 16.))
        .gap_1()
        .px_1()
        .h(rems(20. / 16.))
        .rounded_md()
        .border_1()
        .border_color(transparent_black())
        .text_size(rems(ui::SIDEBAR_METADATA_SIZE / 16. + 0.05))
        .text_color(ui::muted())
        .child(icon.xsmall().text_color(color))
        .child(div().min_w_0().truncate().child(text))
}

fn pull_icon(state: PullStateKind) -> IconName {
    match state {
        PullStateKind::Open | PullStateKind::Unknown => IconName::GitPullRequest,
        PullStateKind::Draft => IconName::GitPullRequestDraft,
        PullStateKind::Merged => IconName::GitMerge,
        PullStateKind::Closed => IconName::GitPullRequestClosed,
    }
}

fn pull_color(state: PullStateKind) -> Hsla {
    match state {
        PullStateKind::Open => ui::success(),
        PullStateKind::Merged => ui::purple(),
        PullStateKind::Closed => ui::danger(),
        PullStateKind::Draft | PullStateKind::Unknown => ui::muted(),
    }
}

/// A pull request's checks: a mark that can't be taken for a close button
/// (an alert, a spinning circle, a ticked circle), with its words in the
/// label and the tooltip.
fn check_mark(checks: Checks, id: String, cx: &App) -> Option<Stateful<Div>> {
    let (icon, color, key) = match checks {
        Checks::Failed => (
            IconName::TriangleAlert,
            ui::danger(),
            "projects.checks.failed",
        ),
        Checks::Running => (
            IconName::LoaderCircle,
            ui::warning(),
            "projects.checks.running",
        ),
        Checks::Passed => (
            IconName::CircleCheck,
            ui::success(),
            "projects.checks.passed",
        ),
        Checks::None => return None,
    };
    let words = language::text(cx, key);
    Some(
        div()
            .id(SharedString::from(id))
            .flex_none()
            .role(Role::Image)
            .aria_label(words.clone())
            .tooltip(super::tips::tip(words))
            .child(Icon::new(icon).xsmall().text_color(color)),
    )
}
