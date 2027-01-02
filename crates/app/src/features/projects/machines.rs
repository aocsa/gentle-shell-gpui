//! The Machines tab, and the settings behind the gear.
//!
//! A project works on its own machine only. The tab is there only for a
//! project that already uses another machine too: a place there, or a
//! thread that runs there. It lists the project's own machine (`local`,
//! its home) and the machines it has places on, a line each. Ticked, a
//! machine says under its name the folder threads start in and whether
//! their builds go to a Boxery box; each says how many open threads it has,
//! and why it can't be used or reached. Another machine can only be
//! unticked, the home ticked again; the last one threads can start on
//! can't be unticked. A machine paired with this computer can't run
//! threads: its key is the app's.

use gentle_core::projects::model::{NAME_MAX, Place};
use gentle_core::remote_machines::THIS_MACHINE;
use gpui_kit::assets::IconName;
use gpui_kit::component::{Icon, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use pi_rpc::remote::relay::projects::{ProjectEdit, ProjectView};

use super::panel::{PanelEvent, ProjectPanel};
use crate::features::remote::{self, MachineState};
use crate::shared::{language, ui};

/// The home's id in a project's places.
pub(crate) const HOME: &str = "local";

/// One machine as the tab lists it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Line {
    /// Its id in the places: `local`, or the app's list's.
    pub id: String,
    pub name: String,
    /// Where it is ticked.
    pub place: Option<Place>,
    /// Ticked only because nothing is: the home.
    pub implied: bool,
    /// Why threads can't start there now.
    pub why: Option<String>,
    /// Whether that can't change from here (a paired machine).
    pub never: bool,
    pub open: usize,
}

/// Whether project `view` uses a machine besides its own: a place or a
/// thread there. Only such a project has the Machines tab.
pub(crate) fn others(view: &ProjectView) -> bool {
    view.places.iter().any(|place| place.machine != HOME)
        || view.threads.iter().any(|thread| thread.machine != HOME)
}

/// The tab's lines: the project's own machine first, then the machines it
/// has places on.
pub(crate) fn lines(view: &ProjectView, cx: &App) -> Vec<Line> {
    let open = |id: &str| {
        (view.threads.iter())
            .filter(|t| !t.archived && t.machine == id)
            .count()
    };
    let link = |id: &str| {
        let seen = view.machines.iter().find(|m| m.machine == id)?;
        (seen.link == "down").then(|| {
            seen.error
                .clone()
                .unwrap_or_else(|| language::text(cx, "projects.machine.offline"))
        })
    };
    // The machine the project lives on: this computer, or another one.
    let on = super::get(cx)
        .and_then(|p| p.machine_of(&view.id))
        .unwrap_or(THIS_MACHINE);
    let here = on == THIS_MACHINE || remote::is_this_computer(on, cx);
    let home_name = if here {
        remote::this_computer(cx)
            .map(|m| m.saved.name.clone())
            .unwrap_or_else(|| language::text(cx, "settings.remote.this_machine"))
    } else {
        remote::machine_name(on, cx)
    };
    let place = |id: &str| view.places.iter().find(|p| p.machine == id).cloned();
    let mut lines = vec![Line {
        id: HOME.into(),
        name: home_name,
        place: place(HOME),
        implied: view.places.is_empty(),
        why: None,
        never: false,
        open: open(HOME),
    }];
    // The app's list names this computer's places; another computer's are
    // named as it saved them.
    let listed = match remote::get(cx) {
        Some(remote) if here => remote.machines(),
        _ => &[],
    };
    for place in view.places.iter().filter(|p| p.machine != HOME) {
        let id = place.machine.clone();
        let machine =
            (listed.iter()).find(|m| m.saved.fingerprint == id && !m.saved.is_this_machine());
        let (name, never, why) = match machine {
            Some(machine) => {
                let never = !machine.saved.is_server();
                let why = if never {
                    Some(language::text(cx, "projects.machine.paired"))
                } else if let Some(down) = link(&id) {
                    Some(down)
                } else if machine.state != MachineState::Connected {
                    Some(language::text(cx, "projects.machine.offline"))
                } else {
                    None
                };
                (machine.saved.name.clone(), never, why)
            }
            None if here => (
                place.name.clone(),
                false,
                Some(language::text(cx, "projects.machine.gone")),
            ),
            None => (place.name.clone(), false, link(&id)),
        };
        lines.push(Line {
            place: Some(place.clone()),
            open: open(&id),
            implied: false,
            name,
            why,
            never,
            id,
        });
    }
    lines
}

/// The home as a place: threads start in the project's folder.
fn home_place(view: &ProjectView, lines: &[Line]) -> Place {
    Place {
        machine: HOME.into(),
        name: lines
            .first()
            .map_or_else(String::new, |l| l.name.chars().take(NAME_MAX).collect()),
        folder: view.folder.clone(),
        vms: false,
    }
}

/// Whether `line` is ticked, and whether it is the last of `lines` threads
/// can start on, which can't be unticked.
fn ticked(lines: &[Line], line: &Line) -> (bool, bool) {
    let on = |l: &Line| l.place.is_some() || l.implied;
    let usable = lines.iter().filter(|l| on(l) && l.why.is_none()).count();
    (on(line), on(line) && usable <= 1 && line.why.is_none())
}

/// What a tick of `line` changes: the edits to send, none when it can't.
/// No machine is added: only the home can be ticked again.
pub(crate) fn tick(view: &ProjectView, lines: &[Line], line: &Line) -> Vec<ProjectEdit> {
    let (ticked, last) = ticked(lines, line);
    if line.never || (!ticked && line.why.is_some()) {
        return Vec::new();
    }
    if ticked {
        if last {
            // Threads need at least one machine.
            return Vec::new();
        }
        return vec![ProjectEdit::Place {
            machine: line.id.clone(),
            place: None,
        }];
    }
    if line.id != HOME {
        return Vec::new();
    }
    vec![ProjectEdit::Place {
        machine: HOME.into(),
        place: Some(home_place(view, lines)),
    }]
}

/// A square that is ticked or not.
fn check(on: bool) -> Div {
    ui::checkbox_box(on)
}

/// The Machines tab.
pub(super) fn render(view: &ProjectView, cx: &mut Context<ProjectPanel>) -> Div {
    let lines = lines(view, cx);
    let mut list = v_flex().gap_2();
    for line in &lines {
        let base = format!("project-machine-{}", line.id);
        let (ticked, last) = ticked(&lines, line);
        let edits = tick(view, &lines, line);
        let project = view.id.clone();
        let tick_id = format!("{base}-tick");
        let mut said = vec![
            line.name.clone(),
            language::text(
                cx,
                if ticked {
                    "projects.machine.ticked"
                } else {
                    "projects.machine.unticked"
                },
            ),
        ];
        if line.open > 0 {
            said.push(
                language::text(cx, "projects.machine.open").replace("{}", &line.open.to_string()),
            );
        }
        if last {
            said.push(language::text(cx, "projects.machine.last"));
        }
        said.extend(line.why.clone());
        let mut row = v_flex()
            .id(SharedString::from(base.clone()))
            .debug_selector({
                let base = base.clone();
                move || base
            })
            .role(Role::Group)
            .aria_label(said.join(", "))
            .gap_1()
            .child(
                h_flex()
                    .gap_2()
                    .child(
                        ui::tab_stop(
                            h_flex()
                                .id(SharedString::from(tick_id.clone()))
                                .debug_selector(move || tick_id)
                                .role(Role::CheckBox)
                                .aria_label(line.name.clone())
                                .aria_toggled(ticked.into())
                                .gap_2()
                                .rounded_sm()
                                .border_1()
                                .border_color(transparent_black())
                                .when(!edits.is_empty(), |d| d.cursor_pointer())
                                .on_click(cx.listener(move |_, _, _, cx| {
                                    for edit in &edits {
                                        super::client::edit(&project, edit.clone(), cx);
                                    }
                                })),
                        )
                        .child(check(ticked))
                        .child(
                            div()
                                .text_sm()
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(if line.never { ui::muted() } else { ui::fg() })
                                .child(line.name.clone()),
                        ),
                    )
                    .child(div().flex_1()),
            )
            // Under its name, so a narrow panel cuts nothing.
            .when(line.open > 0, |d| {
                d.child(
                    div()
                        .pl(rems(24. / 16.))
                        .text_xs()
                        .text_color(ui::faint())
                        .child(
                            language::text(cx, "projects.machine.open")
                                .replace("{}", &line.open.to_string()),
                        ),
                )
            });
        if last {
            let id = format!("{base}-last");
            row = row.child(
                div()
                    .debug_selector(move || id)
                    .pl(rems(24. / 16.))
                    .text_xs()
                    .text_color(ui::muted())
                    .child(language::text(cx, "projects.machine.last")),
            );
        }
        if let Some(why) = &line.why {
            let id = format!("{base}-why");
            row = row.child(
                div()
                    .debug_selector(move || id)
                    .pl(rems(24. / 16.))
                    .text_xs()
                    .text_color(ui::warning())
                    .whitespace_normal()
                    .child(why.clone()),
            );
        }
        if ticked {
            let place = line
                .place
                .clone()
                .unwrap_or_else(|| home_place(view, &lines));
            let folder_id = format!("{base}-folder");
            let vms_id = format!("{base}-vms");
            let (picked, project_pick) = (place.clone(), view.id.clone());
            let project = view.id.clone();
            let toggled = Place {
                vms: !place.vms,
                ..place.clone()
            };
            let shown_folder = if line.id == HOME {
                home_relative(&place.folder)
            } else {
                place.folder.clone()
            };
            row = row.child(
                v_flex()
                    .pl(rems(24. / 16.))
                    .gap_1()
                    .child(
                        ui::tab_stop(
                            h_flex()
                                .id(SharedString::from(folder_id.clone()))
                                .debug_selector(move || folder_id)
                                .role(Role::Button)
                                .aria_label(place.folder.clone())
                                .gap_1p5()
                                .rounded_sm()
                                .border_1()
                                .border_color(transparent_black())
                                .cursor_pointer()
                                .text_xs()
                                .text_color(ui::muted())
                                .hover(|s| s.text_color(ui::fg()))
                                .on_click(cx.listener(move |_, _, _, cx| {
                                    cx.emit(PanelEvent::PickFolder {
                                        project: project_pick.clone(),
                                        place: picked.clone(),
                                    })
                                })),
                        )
                        .child(Icon::new(IconName::Folder).xsmall())
                        .child(
                            div().min_w_0().truncate().child(
                                language::text(cx, "projects.machine.folder")
                                    .replace("{}", &shown_folder),
                            ),
                        ),
                    )
                    .child(
                        ui::tab_stop(
                            h_flex()
                                .id(SharedString::from(vms_id.clone()))
                                .debug_selector(move || vms_id)
                                .role(Role::CheckBox)
                                .aria_label(language::text(cx, "projects.machine.vms"))
                                .aria_toggled(place.vms.into())
                                .gap_2()
                                .rounded_sm()
                                .border_1()
                                .border_color(transparent_black())
                                .cursor_pointer()
                                .on_click(cx.listener(move |_, _, _, cx| {
                                    super::client::edit(
                                        &project,
                                        ProjectEdit::Place {
                                            machine: toggled.machine.clone(),
                                            place: Some(toggled.clone()),
                                        },
                                        cx,
                                    )
                                })),
                        )
                        .child(check(place.vms))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .whitespace_normal()
                                .text_xs()
                                .text_color(ui::fg())
                                .child(language::text(cx, "projects.machine.vms")),
                        ),
                    ),
            );
        }
        list = list.child(row);
    }
    v_flex()
        .debug_selector(|| "project-machines".into())
        .p_3()
        .gap_3()
        .child(ui::section_label(language::text(cx, "projects.places")))
        .child(
            div()
                .text_xs()
                .text_color(ui::muted())
                .whitespace_normal()
                .child(language::text(cx, "projects.places_hint")),
        )
        .child(list)
}

/// `folder` under this computer's home as `~/…`.
fn home_relative(folder: &str) -> String {
    let Some(home) = dirs::home_dir() else {
        return folder.to_string();
    };
    let home = home.to_string_lossy();
    match folder.strip_prefix(home.as_ref()) {
        Some("") => "~".into(),
        Some(rest) if rest.starts_with('/') => format!("~{rest}"),
        _ => folder.to_string(),
    }
}

/// The settings behind the gear: whether threads follow up on their pull
/// requests, and whether Gentle AI's review questions ask each time; a
/// change the server refused says why.
pub(super) fn settings(
    view: &ProjectView,
    refused: Option<String>,
    cx: &mut Context<ProjectPanel>,
) -> Div {
    let on = view.settings.reacts;
    let project = view.id.clone();
    v_flex()
        .debug_selector(|| "project-settings".into())
        .p_3()
        .gap_1()
        .child(
            ui::tab_stop(
                h_flex()
                    .id("project-setting-reacts")
                    .debug_selector(|| "project-setting-reacts".into())
                    .role(Role::CheckBox)
                    .aria_label(language::text(cx, "projects.reacts"))
                    .aria_toggled(on.into())
                    .gap_2()
                    .rounded_sm()
                    .border_1()
                    .border_color(transparent_black())
                    .cursor_pointer()
                    .on_click(cx.listener(move |_, _, _, cx| {
                        super::client::edit(&project, ProjectEdit::Reacts { on: !on }, cx)
                    })),
            )
            .child(check(on))
            .child(
                div()
                    .text_sm()
                    .text_color(ui::fg())
                    .child(language::text(cx, "projects.reacts")),
            ),
        )
        .child(
            div()
                .pl(rems(24. / 16.))
                .text_xs()
                .text_color(ui::muted())
                .whitespace_normal()
                .child(language::text(cx, "projects.reacts_hint")),
        )
        .child(div().pt_3().child(super::reviews::settings(view, cx)))
        .children(refused.map(|why| {
            div()
                .debug_selector(|| "project-settings-refused".into())
                .pt_2()
                .text_xs()
                .text_color(ui::danger())
                .whitespace_normal()
                .child(why)
        }))
}
