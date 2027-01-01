//! One thread in the panel's list: how it stands, its name and line, its
//! time or the dot while it has something new, its steps, and, under it,
//! what it made: the machine it runs on when that isn't the project's own,
//! its pull requests by their state on GitHub with their checks, its files.
//! Its question stands under it, whole; its acts beside its name.

use gentle_core::projects::model::{Checks, PullStateKind};
use gentle_core::projects::steps::{file_name, says_line};
use gentle_core::projects::threads::{Group, Quiet, Thread, pull_groups};
use gpui_kit::assets::IconName;
use gpui_kit::component::input::Input;
use gpui_kit::component::{Icon, Sizable as _, h_flex, v_flex};
use gpui_kit::*;
use pi_rpc::remote::relay::projects::ThreadAct;

use super::panel::{PanelEvent, ProjectPanel};
use super::threads;
use crate::shared::{button::ActionButton, language, ui};

/// How many of a thread's files its row names: all of them are in Context.
const FILES: usize = 3;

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
    pub asks: Option<Div>,
    /// Whether it waits on the person with questions the panel shows.
    pub asking: bool,
    /// Its new name while it is being renamed.
    pub renaming: Option<Entity<gpui_kit::component::input::InputState>>,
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
    } else if says_line(thread.plan.as_ref(), thread.group) {
        thread.line.clone()
    } else {
        // Its steps tell what goes on: the one it is at.
        (thread.plan.as_ref()).and_then(|plan| plan.steps.get(plan.done).cloned())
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
    let head = ui::tab_stop(
        h_flex()
            .id(SharedString::from(id("open")))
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
    .children(time);
    let mut column = v_flex()
        .id(SharedString::from(format!("project-thread-{session}")))
        .debug_selector({
            let session = session.clone();
            move || format!("project-thread-{session}")
        })
        .group("project-thread")
        .w_full()
        .gap_0p5()
        .child(head);
    let indent = rems(26. / 16.);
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
    if let Some(plan) = &thread.plan {
        let count = plan.steps.len().max(1);
        let fraction = plan.done.min(count) as f32 / count as f32;
        column = column.child(
            h_flex()
                .pl(indent)
                .pr_1()
                .gap_2()
                .debug_selector({
                    let id = id("steps");
                    move || id
                })
                .child(
                    div()
                        .flex_1()
                        .max_w(rems(120. / 16.))
                        .h(rems(4. / 16.))
                        .rounded_full()
                        .bg(ui::well())
                        .child(div().h_full().w(relative(fraction)).rounded_full().bg(
                            if thread.group == Group::Working {
                                ui::info()
                            } else {
                                ui::success()
                            },
                        )),
                )
                .child(
                    div()
                        .text_size(rems(ui::SIDEBAR_METADATA_SIZE / 16.))
                        .text_color(ui::faint())
                        .child(
                            language::text(cx, "projects.steps_done")
                                .replacen("{}", &plan.done.to_string(), 1)
                                .replacen("{}", &plan.steps.len().to_string(), 1),
                        ),
                ),
        );
    }
    column = column.children(row.asks.take().map(|asks| asks.pl(indent)));
    if let Some(quiet) = thread.quiet {
        let stop = (thread.group == Group::Working && matches!(quiet, Quiet::Minutes(_)))
            .then(|| stop_button(row.project, thread, cx));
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

/// Stop: the one its own composer has, one press, for a run that seems to
/// hang. What it did stays as it is.
fn stop_button(project: &str, thread: &Thread, cx: &mut Context<ProjectPanel>) -> AnyElement {
    let session = thread.conversation.clone();
    let project = project.to_string();
    let selector = format!("project-thread-{session}-stop");
    ui::tab_stop(
        ActionButton::new(SharedString::from(selector.clone()))
            .ghost()
            .xsmall()
            .label(language::text(cx, "projects.stop"))
            .tooltip(language::text(cx, "projects.stop_named").replace("{}", &thread.name))
            .debug_selector(move || selector)
            .on_click(cx.listener(move |_, _, _, cx| {
                super::client::thread_act(&project, &session, ThreadAct::Stop, cx);
            })),
    )
    .into_any_element()
}

/// Resolve or Reopen, Rename, and Stop while it works: a resting thread
/// can be resolved, as resolving stops it.
fn acts(row: &RowOf<'_>, _window: &mut Window, cx: &mut Context<ProjectPanel>) -> Div {
    let thread = row.thread;
    let session = thread.conversation.clone();
    let id = |part: &str| format!("project-thread-{session}-{part}");
    // Always there, so the keyboard reaches them as the pointer does.
    let mut acts = h_flex().gap_1();
    let project = row.project.to_string();
    let button =
        |part: &str, label: String, act: Option<ThreadAct>, cx: &mut Context<ProjectPanel>| {
            let (project, session) = (project.clone(), session.clone());
            let selector = id(part);
            ui::tab_stop(
                ActionButton::new(SharedString::from(selector.clone()))
                    .ghost()
                    .xsmall()
                    .label(label)
                    .debug_selector(move || selector)
                    .on_click(cx.listener(move |this, _, window, cx| match &act {
                        Some(act) => super::client::thread_act(&project, &session, act.clone(), cx),
                        None => this.start_rename(&session, window, cx),
                    })),
            )
        };
    match thread.group {
        Group::Resolved => {
            acts = acts.child(button(
                "reopen",
                language::text(cx, "projects.reopen"),
                Some(ThreadAct::Reopen),
                cx,
            ));
        }
        Group::Working => {
            if thread.quiet.is_none() {
                acts = acts.child(button(
                    "stop",
                    language::text(cx, "projects.stop"),
                    Some(ThreadAct::Stop),
                    cx,
                ));
            }
        }
        _ => {
            acts = acts.child(button(
                "resolve",
                language::text(cx, "projects.resolve"),
                Some(ThreadAct::Resolve),
                cx,
            ));
        }
    }
    acts.child(button(
        "rename",
        language::text(cx, "projects.rename"),
        None,
        cx,
    ))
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
                .children(check_mark(checks)),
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
                .children(failed.then(|| check_mark(Checks::Failed)).flatten()),
            );
        }
    }
    for (at, file) in thread.files.iter().take(FILES).enumerate() {
        let name = file_name(&file.path);
        let path = std::path::PathBuf::from(&file.path);
        let tip: SharedString = file.path.clone().into();
        let selector = format!("project-thread-{session}-file-{at}");
        chips = chips.child(ui::tab_stop(
            chip(Icon::new(IconName::FileText), name.clone(), ui::muted())
                .id(SharedString::from(selector.clone()))
                .role(Role::Button)
                .aria_label(language::text(cx, "projects.open_file").replace("{}", &name))
                .debug_selector(move || selector)
                .cursor_pointer()
                .hover(|s| s.bg(ui::surface_hover()))
                .tooltip(move |window, cx| ui::tooltip(tip.clone()).build(window, cx))
                .on_click(
                    cx.listener(move |_, _, _, cx| cx.emit(PanelEvent::OpenFile(path.clone()))),
                ),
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

/// Failed checks cross a pull request; running ones dot it.
fn check_mark(checks: Checks) -> Option<Div> {
    match checks {
        Checks::Failed => {
            Some(div().child(Icon::new(IconName::X).xsmall().text_color(ui::danger())))
        }
        Checks::Running => Some(div().size(rems(6. / 16.)).rounded_full().bg(ui::warning())),
        Checks::Passed | Checks::None => None,
    }
}
