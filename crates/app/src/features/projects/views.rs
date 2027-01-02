//! Custom views: tabs of the panel that show one artifact of the project,
//! twelve at most, and the Threads tab's strip of artifacts.
//!
//! An artifact is a file the app can show (`docs/projects.md`,
//! "Artifacts"): a Markdown document shows at once, as does what a canvas
//! is; an HTML page runs only once opened with a press, and waits for one
//! again after it changed (its `version`), always in the app's sandbox for
//! agent-written HTML (no network, scripts only). An empty view picks one of
//! the project's artifacts or asks the orchestrator for a new one, which
//! starts a request in its composer for the person to finish and send. The
//! artifacts of a project of another machine are read there (`files.rs`).

use std::rc::Rc;
use std::sync::Arc;

use gentle_core::projects::model::{VIEWS_KEPT, View, ViewArtifact};
use gpui_kit::assets::IconName;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::text::TextView;
use gpui_kit::component::{Icon, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use pi_rpc::remote::relay::projects::{ArtifactView, ProjectEdit, ProjectView};

use super::files::{self, Source};
use super::panel::{PanelEvent, ProjectPanel};
use super::{now_ms, threads};
use crate::features::browser::{Sandbox, SandboxPage, WebSurface, sandbox_url};
use crate::shared::{button::ActionButton, language, ui};

/// What an item of a view's menu does.
type Act = Rc<dyn Fn(&mut ProjectPanel, &mut Window, &mut Context<ProjectPanel>)>;

/// What the panel keeps of one custom view while it shows.
#[derive(Default)]
pub(super) struct ViewState {
    /// Choosing its artifact.
    picking: bool,
    /// Its new name while it is being renamed.
    renaming: Option<(Entity<InputState>, Subscription)>,
    /// A document's text, as read for its version.
    document: Option<(String, String, String)>,
    /// A page running, for its version.
    page: Option<(String, Entity<WebSurface>)>,
    /// What the page last run was made of.
    #[cfg(test)]
    html: String,
}

impl ViewState {
    /// The page stops running, as its view doesn't show.
    pub(super) fn drop_page(&mut self) {
        self.page = None;
    }

    /// The page running in the view.
    pub(super) fn running(&self) -> Option<&Entity<WebSurface>> {
        self.page.as_ref().map(|(_, page)| page)
    }
}

impl ProjectPanel {
    /// What the page last run in view `id` was made of.
    #[cfg(all(test, unix))]
    pub(crate) fn page_html(&self, id: &str) -> Option<String> {
        self.views.get(id).map(|state| state.html.clone())
    }

    /// The page running in view `id`.
    #[cfg(all(test, unix))]
    pub(crate) fn running_page(&self, id: &str) -> Option<Entity<WebSurface>> {
        self.views
            .get(id)?
            .page
            .as_ref()
            .map(|(_, page)| page.clone())
    }
}

/// What a view's tab is called: the name a person gave it, else its
/// artifact's, else "Custom view".
pub(crate) fn view_name(view: &View, cx: &App) -> String {
    view.name
        .clone()
        .or_else(|| view.artifact.as_ref().map(|a| a.name.clone()))
        .filter(|name| !name.trim().is_empty())
        .unwrap_or_else(|| language::text(cx, "projects.view"))
}

/// What marks an artifact as seen: its version, else when it was added.
fn mark(artifact: &ArtifactView) -> String {
    artifact
        .version
        .clone()
        .unwrap_or_else(|| artifact.added.to_string())
}

fn kind_name(kind: &str, cx: &App) -> String {
    language::text(
        cx,
        match kind {
            "widget" => "projects.kind.widget",
            "board" => "projects.kind.board",
            _ => "projects.kind.document",
        },
    )
}

fn kind_icon(kind: &str) -> IconName {
    match kind {
        "widget" => IconName::CodeXml,
        "board" => IconName::Shapes,
        _ => IconName::FileText,
    }
}

/// The + after the tabs: a new, empty custom view.
pub(super) fn add_button(view: &ProjectView, cx: &mut Context<ProjectPanel>) -> AnyElement {
    let project = view.id.clone();
    let had: Vec<String> = view.views.iter().map(|v| v.id.clone()).collect();
    ui::tab_stop(
        ActionButton::new("project-view-add")
            .ghost()
            .xsmall()
            .icon(Icon::new(IconName::Plus))
            .tooltip(language::text(cx, "projects.view_add"))
            .disabled(view.views.len() >= VIEWS_KEPT)
            .debug_selector(|| "project-view-add".into())
            .on_click(cx.listener(move |this, _, _, cx| {
                // The new one shows once the project has it.
                this.adding = Some((project.clone(), had.clone()));
                super::client::edit(&project, ProjectEdit::AddView, cx)
            })),
    )
    .into_any_element()
}

/// The Threads tab's artifacts: kind, "New" until opened as it is now, the
/// time, and a small picture where one is cheap (its kind's).
pub(super) fn strip(
    view: &ProjectView,
    folded: bool,
    cx: &mut Context<ProjectPanel>,
) -> Option<Div> {
    if view.artifacts.is_empty() {
        return None;
    }
    let project = view.id.clone();
    let heading = ui::tab_stop(
        h_flex()
            .id("project-group-artifacts")
            .debug_selector(|| "project-group-artifacts".into())
            .role(Role::Button)
            .aria_expanded(!folded)
            .gap_1()
            .px_1()
            .pt_2()
            .pb_1()
            .rounded_md()
            .border_1()
            .border_color(transparent_black())
            .cursor_pointer()
            .text_xs()
            .text_color(ui::muted())
            .hover(|s| s.text_color(ui::fg()))
            .on_click(cx.listener({
                let project = project.clone();
                move |_, _, _, cx| {
                    super::change_own(cx, |own| {
                        own.toggle_fold(&project, "artifacts");
                        true
                    })
                }
            })),
    )
    .child(language::text(cx, "projects.artifacts"))
    .child(
        Icon::new(if folded {
            IconName::ChevronRight
        } else {
            IconName::ChevronDown
        })
        .xsmall(),
    );
    let mut cards = h_flex().flex_wrap().gap_2().px_1();
    if !folded {
        let now = now_ms();
        let own = super::get(cx).map(|p| p.own().clone());
        for (n, artifact) in view.artifacts.iter().rev().take(12).enumerate() {
            let selector = format!("project-artifact-{n}");
            let seen = own.as_ref().and_then(|own| {
                own.artifact_seen(&project, &artifact.id)
                    .map(str::to_string)
            });
            let new = !artifact.missing && seen.as_deref() != Some(mark(artifact).as_str());
            let (id, marked, path) = (artifact.id.clone(), mark(artifact), artifact.id.clone());
            let from = files::source(&project, &artifact.machine, cx);
            let here = from.shows() && !artifact.missing;
            let project = project.clone();
            // A picture where one is cheap: a canvas drawn, a document's
            // first lines; read off the UI thread.
            let want = match artifact.kind.as_str() {
                "board" => Some(super::previews::Want::Board {
                    width: 216,
                    height: 112,
                }),
                "document" => Some(super::previews::Want::Text),
                _ => None,
            };
            let look = want
                .filter(|_| here)
                .and_then(|want| super::previews::look(&from, &artifact.id, &marked, want, cx));
            let trouble = files::said(&from, look.as_deref(), cx);
            let tip: SharedString = match &trouble {
                Some(said) => format!("{}\n{said}", artifact.id).into(),
                None => artifact.id.clone().into(),
            };
            let picture = look.as_ref().and_then(|look| look.picture.clone());
            let text = look
                .as_ref()
                .and_then(|look| look.text.clone())
                .filter(|text| !text.is_empty());
            let previewed = picture.is_some() || text.is_some();
            let time = (artifact.added > 0).then(|| {
                let id = format!("{selector}-time");
                let ago = threads::ago(now, artifact.added, cx);
                div()
                    .debug_selector(move || id)
                    .flex_none()
                    .truncate()
                    .text_size(rems(ui::SIDEBAR_METADATA_SIZE / 16.))
                    .text_color(ui::faint())
                    .child(if previewed {
                        format!("{} · {ago}", kind_name(&artifact.kind, cx))
                    } else {
                        ago
                    })
            });
            let well_id = format!("{selector}-picture");
            let text_id = format!("{selector}-text");
            let well = v_flex()
                .h(rems(if previewed { 56. } else { 44. } / 16.))
                .bg(ui::well())
                .overflow_hidden()
                .items_center()
                .justify_center()
                .gap_0p5()
                .map(|d| match (picture, text) {
                    // A canvas whole, as it is drawn for the card.
                    (Some(picture), _) => d.child(
                        img(picture)
                            .debug_selector(move || well_id)
                            .size_full()
                            .object_fit(ObjectFit::Contain),
                    ),
                    (None, Some(text)) => d.items_start().justify_start().p_1p5().child(
                        div()
                            .debug_selector(move || text_id)
                            .text_size(rems(9. / 16.))
                            .line_height(rems(12. / 16.))
                            .text_color(ui::muted())
                            .whitespace_normal()
                            .child(text),
                    ),
                    (None, None) => d
                        .child(
                            Icon::new(kind_icon(&artifact.kind))
                                .small()
                                .text_color(ui::muted()),
                        )
                        .child(
                            div()
                                .text_size(rems(10. / 16.))
                                .text_color(ui::faint())
                                .child(if artifact.missing {
                                    language::text(cx, "projects.missing")
                                } else if let Some(said) = trouble.clone() {
                                    said
                                } else {
                                    kind_name(&artifact.kind, cx)
                                }),
                        ),
                });
            let badge = new.then(|| {
                let id = format!("{selector}-new");
                div()
                    .debug_selector(move || id)
                    .absolute()
                    .top_1()
                    .right_1()
                    .px_1()
                    .rounded_sm()
                    .bg(ui::info())
                    .text_size(rems(10. / 16.))
                    .text_color(ui::panel())
                    .child(language::text(cx, "projects.new_badge"))
            });
            cards = cards.child(ui::tab_stop(
                v_flex()
                    .id(SharedString::from(selector.clone()))
                    .debug_selector(move || selector)
                    .role(Role::Button)
                    .aria_label({
                        let mut said = vec![
                            language::text(cx, "projects.open_file").replace("{}", &artifact.name),
                            kind_name(&artifact.kind, cx),
                        ];
                        if artifact.missing {
                            said.push(language::text(cx, "projects.missing"));
                        }
                        said.extend(trouble.clone());
                        if new {
                            said.push(language::text(cx, "projects.new_badge"));
                        }
                        if artifact.added > 0 {
                            said.push(threads::ago(now, artifact.added, cx));
                        }
                        said.join(", ")
                    })
                    .relative()
                    .w(rems(108. / 16.))
                    .rounded_lg()
                    .border_1()
                    .border_color(ui::border())
                    .overflow_hidden()
                    .cursor_pointer()
                    .hover(|s| s.bg(ui::surface_hover()))
                    .tooltip(move |window, cx| ui::tooltip(tip.clone()).build(window, cx))
                    .on_click(cx.listener(move |_, _, window, cx| {
                        super::change_own(cx, |own| own.see_artifact(&project, &id, &marked));
                        match &from {
                            _ if !here => {}
                            Source::Here => cx.emit(PanelEvent::OpenFile(path.clone().into())),
                            Source::There(runner) => {
                                files::open_there(runner, &project, &path, window, cx)
                            }
                            Source::Elsewhere => {}
                        }
                    }))
                    .child(well)
                    .child(
                        v_flex()
                            .px_2()
                            .py_1()
                            .min_w_0()
                            .child(
                                div()
                                    .min_w_0()
                                    .truncate()
                                    .text_xs()
                                    .text_color(ui::fg())
                                    .child(artifact.name.clone()),
                            )
                            .children(time),
                    )
                    .children(badge),
            ));
        }
    }
    Some(v_flex().w_full().child(heading).child(cards))
}

impl ProjectPanel {
    pub(super) fn view_state(&mut self, id: &str) -> &mut ViewState {
        self.views.entry(id.to_string()).or_default()
    }

    fn start_view_rename(
        &mut self,
        project: &str,
        view: &View,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let name = view_name(view, cx);
        let input = cx.new(|cx| {
            let mut input = InputState::new(window, cx);
            input.set_value(name, window, cx);
            input
        });
        input.update(cx, |input, cx| input.focus(window, cx));
        let (project, id) = (project.to_string(), view.id.clone());
        let subscription = cx.subscribe_in(
            &input,
            window,
            move |this, input, event: &InputEvent, window, cx| match event {
                InputEvent::Change => {
                    super::hold_to(input, gentle_core::projects::model::NAME_MAX, window, cx)
                }
                InputEvent::PressEnter { .. } => {
                    let name = input.read(cx).value().trim().to_string();
                    super::client::edit(
                        &project,
                        ProjectEdit::View {
                            view: id.clone(),
                            name: Some(name),
                            artifact: None,
                        },
                        cx,
                    );
                    this.view_state(&id).renaming = None;
                    cx.notify();
                }
                InputEvent::Blur => {
                    this.view_state(&id).renaming = None;
                    cx.notify();
                }
                _ => {}
            },
        );
        self.view_state(&view.id).renaming = Some((input, subscription));
        cx.notify();
    }

    /// Custom view `id` of `view`.
    pub(super) fn custom_view(
        &mut self,
        view: &ProjectView,
        id: &str,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(shown) = view.views.iter().find(|v| v.id == id).cloned() else {
            return div().into_any_element();
        };
        let project = view.id.clone();
        let base = format!("project-view-{id}");
        let part = |part: &str| format!("{base}-{part}");
        // What can be done with the view is in its ⋯, as the original's.
        let first_focus = self.menu_focus.clone();
        let item =
            |part_id: String, label: String, on: Act, first: bool, cx: &mut Context<Self>| {
                let mut item = div()
                    .id(SharedString::from(part_id.clone()))
                    .debug_selector(move || part_id)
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
                    .hover(|s| s.bg(ui::surface_hover()));
                if first {
                    item = item.track_focus(&first_focus.clone().tab_index(0).tab_stop(true));
                } else {
                    item = item.tab_index(0).tab_stop(true);
                }
                let keyed = on.clone();
                item.on_key_down(cx.listener(move |this, event: &KeyDownEvent, window, cx| {
                    let pressed = &event.keystroke;
                    if matches!(pressed.key.as_str(), "enter" | "space") {
                        this.view_menu = None;
                        keyed(this, window, cx);
                        cx.stop_propagation();
                    }
                }))
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.view_menu = None;
                    on(this, window, cx);
                }))
                .child(label)
            };
        let renaming = self
            .view_state(id)
            .renaming
            .as_ref()
            .map(|(input, _)| input.clone());
        let title: AnyElement = match renaming {
            Some(input) => ui::field()
                .h(rems(26. / 16.))
                .flex_1()
                .child(Input::new(&input).appearance(false).small())
                .into_any_element(),
            // Its name is its tab's.
            None => div().flex_1().into_any_element(),
        };
        let (rename_view, remove_project, remove_id) =
            (shown.clone(), project.clone(), id.to_string());
        let rename_project = project.clone();
        let pick_id = id.to_string();
        let open = self.view_menu.as_deref() == Some(id);
        let menu_id = part("menu");
        let toggle_id = id.to_string();
        let button = ui::tab_stop(
            div()
                .id(SharedString::from(menu_id.clone()))
                .debug_selector(move || menu_id)
                .role(Role::Button)
                .aria_label(language::text(cx, "projects.view_menu"))
                .aria_expanded(open)
                .flex_none()
                .size(rems(22. / 16.))
                .flex()
                .items_center()
                .justify_center()
                .rounded_md()
                .border_1()
                .border_color(transparent_black())
                .cursor_pointer()
                .text_color(ui::muted())
                .hover(|s| s.bg(ui::surface_hover()).text_color(ui::fg()))
                // Not over its own open menu.
                .when(!open, |d| {
                    d.tooltip(super::tips::tip(language::text(cx, "projects.view_menu")))
                })
                .on_click(cx.listener(move |this, _, window, cx| {
                    if this.view_menu.as_deref() == Some(toggle_id.as_str()) {
                        this.view_menu = None;
                    } else {
                        this.view_menu = Some(toggle_id.clone());
                        // Once drawn, its first item takes the keyboard.
                        let focus = this.menu_focus.clone();
                        window.defer(cx, move |window, cx| focus.focus(window, cx));
                    }
                    cx.notify();
                })),
        )
        .child(Icon::new(IconName::Ellipsis).small());
        let menu = open.then(|| {
            let list = v_flex()
                .id(SharedString::from(part("menu-list")))
                .role(Role::Menu)
                .w(rems(180. / 16.))
                .p_1()
                .rounded_lg()
                .bg(ui::popover_bg())
                .border_1()
                .border_color(ui::border_strong())
                .occlude()
                .child(item(
                    part("pick"),
                    language::text(cx, "projects.view_pick"),
                    Rc::new(move |this, _, cx| {
                        let state = this.view_state(&pick_id);
                        state.picking = !state.picking;
                        cx.notify();
                    }),
                    true,
                    cx,
                ))
                .child(item(
                    part("rename"),
                    language::text(cx, "projects.rename"),
                    Rc::new(move |this, window, cx| {
                        this.start_view_rename(&rename_project, &rename_view, window, cx)
                    }),
                    false,
                    cx,
                ))
                .child(item(
                    part("remove"),
                    language::text(cx, "projects.view_remove"),
                    Rc::new(move |this, _, cx| {
                        super::client::edit(
                            &remove_project,
                            ProjectEdit::RemoveView {
                                view: remove_id.clone(),
                            },
                            cx,
                        );
                        this.set_tab(super::own::Tab::Threads, cx);
                    }),
                    false,
                    cx,
                ));
            deferred(
                anchored()
                    .anchor(Anchor::TopRight)
                    .snap_to_window_with_margin(px(8.))
                    .child(div().mt_1().child(list)),
            )
            .with_priority(1)
        });
        let bar = h_flex().px_3().pt_2().gap_1().child(title).child(
            div()
                .relative()
                .child(button)
                .children(menu.map(|menu| div().absolute().top_full().right_0().child(menu))),
        );
        let picking = self.view_state(id).picking;
        let body = if picking {
            self.pick_list(view, id, cx).into_any_element()
        } else {
            self.view_body(view, &shown, cx)
        };
        v_flex()
            .id(SharedString::from(base.clone()))
            .debug_selector(move || base)
            .size_full()
            .min_h_0()
            .child(bar)
            .child(div().flex_1().min_h_0().flex().flex_col().child(body))
            .into_any_element()
    }

    /// The project's artifacts to choose from.
    fn pick_list(&mut self, view: &ProjectView, id: &str, cx: &mut Context<Self>) -> Div {
        let mut list = v_flex().p_3().gap_1();
        let usable: Vec<&ArtifactView> = view.artifacts.iter().filter(|a| !a.missing).collect();
        if usable.is_empty() {
            list = list.child(
                div()
                    .text_xs()
                    .text_color(ui::faint())
                    .whitespace_normal()
                    .child(language::text(cx, "projects.no_artifacts")),
            );
        }
        let now = now_ms();
        for (n, artifact) in usable.into_iter().rev().enumerate() {
            let selector = format!("project-artifact-pick-{n}");
            let (project, view_id) = (view.id.clone(), id.to_string());
            let chosen = ViewArtifact {
                thing: artifact.id.clone(),
                name: artifact.name.chars().take(200).collect(),
            };
            list = list.child(
                ui::tab_stop(
                    h_flex()
                        .id(SharedString::from(selector.clone()))
                        .debug_selector(move || selector)
                        .role(Role::Button)
                        .aria_label(artifact.name.clone())
                        .gap_2()
                        .px_1()
                        .py_1()
                        .rounded_md()
                        .border_1()
                        .border_color(transparent_black())
                        .cursor_pointer()
                        .hover(|s| s.bg(ui::surface_hover()))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            super::client::edit(
                                &project,
                                ProjectEdit::View {
                                    view: view_id.clone(),
                                    name: None,
                                    artifact: Some(chosen.clone()),
                                },
                                cx,
                            );
                            this.view_state(&view_id).picking = false;
                            cx.notify();
                        })),
                )
                .child(
                    Icon::new(kind_icon(&artifact.kind))
                        .small()
                        .text_color(ui::muted()),
                )
                .child(
                    v_flex()
                        .flex_1()
                        .min_w_0()
                        .child(div().truncate().text_sm().child(artifact.name.clone()))
                        .child(
                            div()
                                .text_xs()
                                .text_color(ui::faint())
                                .child(kind_name(&artifact.kind, cx)),
                        ),
                )
                .children((artifact.added > 0).then(|| {
                    div().text_xs().text_color(ui::faint()).child(threads::ago(
                        now,
                        artifact.added,
                        cx,
                    ))
                })),
            );
        }
        list
    }

    /// What a view shows: nothing yet, its artifact gone, or its artifact.
    fn view_body(
        &mut self,
        view: &ProjectView,
        shown: &View,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let id = shown.id.clone();
        let Some(artifact) = shown.artifact.as_ref() else {
            return self.nothing(view, &id, false, cx).into_any_element();
        };
        let Some(found) = view
            .artifacts
            .iter()
            .find(|a| a.id == artifact.thing && !a.missing)
            .cloned()
        else {
            return self.nothing(view, &id, true, cx).into_any_element();
        };
        // A file of this computer or of the project's machine, as in the
        // strip.
        let from = files::source(&view.id, &found.machine, cx);
        if !from.shows() {
            let why = language::text(cx, "projects.elsewhere");
            return cannot(&id, why).into_any_element();
        }
        let version = mark(&found);
        let opened = super::get(cx)
            .and_then(|p| p.own().page_opened(&view.id, &found.id).map(str::to_string));
        let running = self
            .view_state(&id)
            .page
            .as_ref()
            .is_some_and(|(v, _)| *v == version);
        let page_open = running || opened.as_deref() == Some(version.as_str());
        // Shown in a view, it is seen as it is: its "New" goes. A page only
        // once it runs.
        if found.kind != "widget" || page_open {
            let (project, thing) = (view.id.clone(), found.id.clone());
            let seen = version.clone();
            cx.defer(move |cx| {
                super::change_own(cx, |own| own.see_artifact(&project, &thing, &seen))
            });
        }
        match found.kind.as_str() {
            "widget" => {
                if page_open {
                    self.page(&id, &found, &version, &from, cx)
                        .into_any_element()
                } else {
                    self.closed(view, &id, &found, opened.is_some(), cx)
                        .into_any_element()
                }
            }
            "board" => {
                // Read only and at once, as the original's board: the canvas
                // drawn for its version, with "Open in a tab" to change it.
                let (path, project) = (found.id.clone(), view.id.clone());
                let open = format!("project-view-{id}-open");
                let drawn = format!("project-view-{id}-canvas");
                let said_id = format!("project-view-{id}-said");
                let look = super::previews::look(
                    &from,
                    &found.id,
                    &version,
                    super::previews::Want::Board {
                        width: 960,
                        height: 720,
                    },
                    cx,
                );
                let picture = look.as_ref().and_then(|look| look.picture.clone());
                let said = files::said(&from, look.as_deref(), cx);
                let unreadable = look.is_some() && picture.is_none() && said.is_none();
                v_flex()
                    .size_full()
                    .min_h_0()
                    .p_3()
                    .gap_2()
                    .child(
                        h_flex()
                            .gap_2()
                            .child(
                                Icon::new(kind_icon("board"))
                                    .small()
                                    .text_color(ui::muted()),
                            )
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .truncate()
                                    .text_sm()
                                    .child(found.name.clone()),
                            )
                            .child(ui::tab_stop(
                                ActionButton::new(SharedString::from(open.clone()))
                                    .secondary()
                                    .xsmall()
                                    .label(language::text(cx, "projects.view_open_tab"))
                                    .debug_selector(move || open)
                                    .on_click(cx.listener(move |_, _, window, cx| match &from {
                                        Source::There(runner) => {
                                            files::open_there(runner, &project, &path, window, cx)
                                        }
                                        _ => cx.emit(PanelEvent::OpenFile(path.clone().into())),
                                    })),
                            )),
                    )
                    .children(said.map(|said| said_line(said_id, said)))
                    .child(
                        div()
                            .w_full()
                            .max_w_full()
                            .when(picture.is_none(), |d| d.min_h(rems(120. / 16.)))
                            .rounded_lg()
                            .overflow_hidden()
                            .border_1()
                            .border_color(ui::border())
                            .bg(ui::well())
                            .flex()
                            .items_center()
                            .justify_center()
                            .map(|d| match picture {
                                // As tall as the canvas is for the panel's width.
                                Some(picture) => d
                                    .aspect_ratio({
                                        let size = picture.size(0);
                                        (size.width.0.max(1) as f32 / size.height.0.max(1) as f32)
                                            .max(0.5)
                                    })
                                    .child(
                                        img(picture)
                                            .id(SharedString::from(drawn.clone()))
                                            .debug_selector(move || drawn)
                                            .role(Role::Image)
                                            .aria_label(found.name.clone())
                                            .size_full()
                                            .object_fit(ObjectFit::Contain),
                                    ),
                                None if unreadable => d.child(
                                    div()
                                        .p_3()
                                        .text_xs()
                                        .text_color(ui::muted())
                                        .text_center()
                                        .whitespace_normal()
                                        .child(language::text(cx, "projects.canvas_unreadable")),
                                ),
                                None => d,
                            }),
                    )
                    .into_any_element()
            }
            _ => {
                let (text, said) = match &from {
                    Source::There(_) => {
                        let want = super::previews::Want::Whole;
                        let Some(look) =
                            super::previews::look(&from, &found.id, &version, want, cx)
                        else {
                            return loading(&id, cx).into_any_element();
                        };
                        let said = files::said(&from, Some(&look), cx);
                        match look.text.clone() {
                            Some(text) => (text, said),
                            None => {
                                let why = said.unwrap_or_else(|| failed(&from, cx));
                                return cannot(&id, why).into_any_element();
                            }
                        }
                    }
                    _ => match self.document(&id, &found, &version) {
                        Some(text) => (text, None),
                        None => {
                            let why = language::text(cx, "projects.view_unreadable");
                            return cannot(&id, why).into_any_element();
                        }
                    },
                };
                let document = format!("project-view-{id}-document");
                v_flex()
                    .id(SharedString::from(document.clone()))
                    .debug_selector(move || document)
                    .size_full()
                    .overflow_y_scroll()
                    .p_3()
                    .text_sm()
                    .text_color(ui::fg())
                    .children(said.map(|said| said_line(format!("project-view-{id}-said"), said)))
                    .child(
                        TextView::markdown(SharedString::from(format!("project-doc-{id}")), text)
                            .selectable(true)
                            .style(ui::prose_style())
                            .list_style(ui::prose_list_style()),
                    )
                    .into_any_element()
            }
        }
    }

    /// A document's text, read again when its version changes; none while
    /// it can't be read, tried again each time it shows.
    fn document(&mut self, id: &str, artifact: &ArtifactView, version: &str) -> Option<String> {
        let state = self.view_state(id);
        match &state.document {
            Some((path, at, text)) if *path == artifact.id && at == version => Some(text.clone()),
            _ => {
                let text = std::fs::read_to_string(&artifact.id).ok()?;
                state.document = Some((artifact.id.clone(), version.to_string(), text.clone()));
                Some(text)
            }
        }
    }

    /// A page waiting for a press: what it is, and why it waits.
    fn closed(
        &mut self,
        view: &ProjectView,
        id: &str,
        artifact: &ArtifactView,
        was_opened: bool,
        cx: &mut Context<Self>,
    ) -> Div {
        let open = format!("project-view-{id}-open");
        let (project, thing, version) = (view.id.clone(), artifact.id.clone(), mark(artifact));
        v_flex()
            .debug_selector(|| "project-view-closed".into())
            .pt_10()
            .px_4()
            .gap_2()
            .items_center()
            .child(Icon::new(kind_icon("widget")).text_color(ui::muted()))
            .child(
                div()
                    .text_sm()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(kind_name("widget", cx)),
            )
            .child(
                div()
                    .text_xs()
                    .text_color(ui::muted())
                    .text_center()
                    .whitespace_normal()
                    .child(language::text(
                        cx,
                        if was_opened {
                            "projects.view_changed"
                        } else {
                            "projects.view_unopened"
                        },
                    )),
            )
            .child(ui::tab_stop(
                ActionButton::new(SharedString::from(open.clone()))
                    .secondary()
                    .small()
                    .label(language::text(cx, "projects.view_open"))
                    .debug_selector(move || open)
                    .on_click(cx.listener(move |_, _, _, cx| {
                        super::change_own(cx, |own| own.open_page(&project, &thing, &version));
                    })),
            ))
    }

    /// A page, running in the sandbox for agent-written HTML: read here, or
    /// on the project's machine (nothing runs while it loads).
    fn page(
        &mut self,
        id: &str,
        artifact: &ArtifactView,
        version: &str,
        from: &Source,
        cx: &mut Context<Self>,
    ) -> Div {
        let running = self
            .view_state(id)
            .page
            .as_ref()
            .filter(|(at, _)| at == version)
            .map(|(_, page)| page.clone());
        let page = match running {
            Some(page) => page,
            None => {
                let html = match from {
                    Source::There(_) => {
                        let want = super::previews::Want::Whole;
                        let Some(look) =
                            super::previews::look(from, &artifact.id, version, want, cx)
                        else {
                            return loading(id, cx);
                        };
                        // Only the version the person opened runs.
                        match look.text_of(version) {
                            Some(html) => html,
                            None if look.said.is_none() => return loading(id, cx),
                            None => {
                                let said = files::said(from, Some(&look), cx);
                                return cannot(id, said.unwrap_or_else(|| failed(from, cx)));
                            }
                        }
                    }
                    _ => match std::fs::read_to_string(&artifact.id) {
                        Ok(html) => html,
                        Err(_) => {
                            return cannot(id, language::text(cx, "projects.view_unreadable"));
                        }
                    },
                };
                #[cfg(test)]
                let text = html.clone();
                let (ipc, _) = async_channel::unbounded();
                let sandbox = Sandbox {
                    serve: Arc::new(move |path| {
                        (path == "page").then(|| SandboxPage {
                            html: html.clone(),
                            csp: "default-src 'none'; script-src 'unsafe-inline'; \
                                  style-src 'unsafe-inline'; img-src data:"
                                .into(),
                        })
                    }),
                    ipc,
                    frames: Rc::new(|_| false),
                };
                let page = cx.new(|_| WebSurface::sandboxed(sandbox_url("page"), sandbox));
                #[cfg(test)]
                {
                    self.view_state(id).html = text;
                }
                self.view_state(id).page = Some((version.to_string(), page.clone()));
                page
            }
        };
        self.page_shown = Some(id.to_string());
        v_flex()
            .debug_selector(|| "project-view-page".into())
            .size_full()
            .min_h_0()
            .child(div().flex_1().min_h_0().child(page))
    }

    /// An empty view, or one whose artifact is gone: why, and how to fill it.
    /// What agents show goes to an empty view, so only that one asks.
    fn nothing(&mut self, view: &ProjectView, id: &str, gone: bool, cx: &mut Context<Self>) -> Div {
        let (title, text) = if gone {
            ("projects.view_gone", "projects.view_gone_text")
        } else {
            ("projects.view_empty", "projects.view_empty_text")
        };
        let pick = format!("project-view-{id}-pick-here");
        let ask = format!("project-view-{id}-ask");
        let view_id = id.to_string();
        let session = view.session.clone();
        let request = language::text(cx, "projects.ask_text");
        v_flex()
            .debug_selector(|| "project-view-nothing".into())
            .pt_10()
            .px_4()
            .gap_2()
            .items_center()
            .child(Icon::new(IconName::Shapes).text_color(ui::muted()))
            .child(
                div()
                    .text_sm()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(language::text(cx, title)),
            )
            .child(
                div()
                    .text_xs()
                    .text_color(ui::muted())
                    .text_center()
                    .whitespace_normal()
                    .child(language::text(cx, text)),
            )
            .child(
                h_flex()
                    .gap_2()
                    .child(ui::tab_stop(
                        ActionButton::new(SharedString::from(pick.clone()))
                            .secondary()
                            .small()
                            .label(language::text(cx, "projects.view_pick"))
                            .debug_selector(move || pick)
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.view_state(&view_id).picking = true;
                                cx.notify();
                            })),
                    ))
                    .when(!gone, |d| {
                        d.child(ui::tab_stop(
                            ActionButton::new(SharedString::from(ask.clone()))
                                .secondary()
                                .small()
                                .label(language::text(cx, "projects.ask_agent"))
                                .debug_selector(move || ask)
                                .on_click(cx.listener(move |_, _, _, cx| {
                                    cx.emit(PanelEvent::Ask {
                                        session: session.clone(),
                                        text: request.clone(),
                                    })
                                })),
                        ))
                    }),
            )
    }
}

/// Why view `id` can't show its artifact: `why`.
fn cannot(id: &str, why: String) -> Div {
    let selector = format!("project-view-{id}-cannot");
    v_flex()
        .debug_selector(move || selector)
        .pt_10()
        .px_4()
        .gap_2()
        .items_center()
        .child(Icon::new(IconName::FileText).text_color(ui::muted()))
        .child(
            div()
                .text_xs()
                .text_color(ui::muted())
                .text_center()
                .whitespace_normal()
                .child(why),
        )
}

/// View `id` while its artifact is read on its machine: quiet, where its
/// text comes.
fn loading(id: &str, cx: &App) -> Div {
    let selector = format!("project-view-{id}-loading");
    v_flex()
        .debug_selector(move || selector)
        .p_3()
        .text_sm()
        .text_color(ui::faint())
        .child(language::text(cx, "projects.file_loading"))
}

/// That a read on its machine didn't work, in words with its name.
fn failed(from: &Source, cx: &App) -> String {
    files::words(from, super::previews::Said::Failed, cx).unwrap_or_default()
}

/// What is said of an artifact read on its machine, above what shows of it.
fn said_line(selector: String, said: String) -> Div {
    div()
        .debug_selector(move || selector)
        .pb_2()
        .text_xs()
        .text_color(ui::muted())
        .whitespace_normal()
        .child(said)
}

/// The tabs of the custom views, after Machines: each with its id and name.
pub(super) fn tabs(
    view: &ProjectView,
    shown: Option<&str>,
    widest: Pixels,
    cx: &mut Context<ProjectPanel>,
) -> Vec<(String, String, AnyElement)> {
    let mut tabs = Vec::new();
    for custom in &view.views {
        let on = shown == Some(custom.id.as_str());
        let selector = format!("project-tab-{}", custom.id);
        let (project, id) = (view.id.clone(), custom.id.clone());
        let name = view_name(custom, cx);
        let element = ui::tab_stop(
            h_flex()
                .id(SharedString::from(selector.clone()))
                .debug_selector(move || selector)
                .role(Role::Tab)
                .aria_label(name.clone())
                .aria_selected(on)
                .flex_none()
                .max_w(widest)
                .px_1p5()
                .h(rems(26. / 16.))
                .rounded_md()
                .border_1()
                .border_color(transparent_black())
                .cursor_pointer()
                .text_size(rems(12.5 / 16.))
                .map(|d| {
                    if on {
                        d.bg(ui::raised()).text_color(ui::fg())
                    } else {
                        d.text_color(ui::muted())
                            .hover(|d| d.bg(ui::surface_hover()))
                    }
                })
                .on_click(cx.listener(move |_, _, _, cx| {
                    super::change_own(cx, |own| own.show_view(&project, &id));
                })),
        )
        .child(div().min_w_0().truncate().child(name.clone()))
        .into_any_element();
        tabs.push((custom.id.clone(), name, element));
    }
    tabs
}
