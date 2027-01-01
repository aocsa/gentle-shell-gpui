//! The Context tab: the instructions every agent of the project gets and
//! the shared memory, each editable with its limit counted; what is pinned;
//! and one list of the project's files and artifacts, with + (a file of this
//! computer), a drop, pin, sort, open in the app's viewer and remove from
//! the project. Nothing here copies or deletes a file.
//!
//! A text saves a moment after the last key, when the field is left, or with
//! Save, as the original does. An edit of the memory sends the text it
//! started from (`was`), so a line an agent added meanwhile is kept; one that
//! can't be joined says so in the original's words.

use std::time::Duration;

use gentle_core::projects::model::{EditError, GOAL_MAX, MEMORY_MAX, Pin, ProjectFile};
use gentle_core::projects::steps::{
    FileKind, Item, ItemKind, Sort, SortBy, file_name, list_items, pin_key,
};
use gpui_kit::assets::IconName;
use gpui_kit::component::input::{InputEvent, Textarea, TextareaState};
use gpui_kit::component::{Icon, Selectable as _, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use pi_rpc::remote::relay::projects::{ProjectEdit, ProjectView};

use super::panel::PanelEvent;
use super::{now_ms, threads};
use crate::shared::{button::ActionButton, language, ui};

/// How long after the last key a text saves.
const SAVE_AFTER: Duration = Duration::from_millis(800);

/// The two texts of a project a person edits.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Field {
    Instructions,
    Memory,
}

impl Field {
    fn name(self) -> &'static str {
        match self {
            Field::Instructions => "instructions",
            Field::Memory => "memory",
        }
    }

    fn max(self) -> usize {
        match self {
            Field::Instructions => GOAL_MAX,
            Field::Memory => MEMORY_MAX,
        }
    }

    /// The text as the project has it now.
    fn of(self, view: &ProjectView) -> &str {
        match self {
            Field::Instructions => &view.record.instructions,
            Field::Memory => &view.record.memory,
        }
    }
}

/// One text being edited.
struct Edited {
    input: Entity<TextareaState>,
    /// The project's text the edit started from; none while nothing was
    /// typed since the last save.
    was: Option<String>,
    /// Bumped by each key, so only the last one's timer saves.
    keys: u64,
    saving: bool,
    /// Why the last save didn't count.
    said: Option<String>,
    /// A text saved that the project's view doesn't say yet: the field keeps
    /// it until the view catches up.
    saved: Option<String>,
}

pub(crate) struct ContextTab {
    project: String,
    instructions: Edited,
    memory: Edited,
    sort: Sort,
    _subscriptions: Vec<Subscription>,
}

impl EventEmitter<PanelEvent> for ContextTab {}

impl ContextTab {
    pub(crate) fn new(project: &str, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let make = |hint: &'static str, window: &mut Window, cx: &mut Context<Self>| {
            cx.new(|cx| {
                TextareaState::new(window, cx)
                    .auto_grow(2, 10)
                    .placeholder(language::text(cx, hint))
            })
        };
        let instructions = make("projects.instructions_hint", window, cx);
        let memory = make("projects.memory_hint", window, cx);
        let mut subscriptions = Vec::new();
        for (field, input) in [
            (Field::Instructions, &instructions),
            (Field::Memory, &memory),
        ] {
            subscriptions.push(cx.subscribe_in(
                input,
                window,
                move |this, _, event: &InputEvent, window, cx| match event {
                    InputEvent::Change => this.typed(field, window, cx),
                    InputEvent::Blur => this.save(field, cx),
                    _ => {}
                },
            ));
        }
        let edited = |input| Edited {
            input,
            was: None,
            keys: 0,
            saving: false,
            said: None,
            saved: None,
        };
        Self {
            project: project.into(),
            instructions: edited(instructions),
            memory: edited(memory),
            sort: Sort {
                by: SortBy::Changed,
                down: true,
            },
            _subscriptions: subscriptions,
        }
    }

    fn edited(&mut self, field: Field) -> &mut Edited {
        match field {
            Field::Instructions => &mut self.instructions,
            Field::Memory => &mut self.memory,
        }
    }

    fn view<'a>(&self, cx: &'a App) -> Option<&'a ProjectView> {
        super::get(cx)?.view(&self.project)
    }

    /// A key in `field`: the edit starts from the project's text as it is,
    /// and saves a moment after the last key.
    fn typed(&mut self, field: Field, window: &mut Window, cx: &mut Context<Self>) {
        // As the original's field: no more than its limit, typed or pasted,
        // in characters.
        let input = self.edited(field).input.clone();
        let over = input.read(cx).value().chars().count() > field.max();
        if over {
            let cut: String = input.read(cx).value().chars().take(field.max()).collect();
            input.update(cx, |input, cx| input.set_value(cut, window, cx));
        }
        let now = self.view(cx).map(|view| field.of(view).to_string());
        let typed = self.edited(field).input.read(cx).value().to_string();
        let edited = self.edited(field);
        if edited.was.is_none() {
            // Setting the project's own text isn't a key of the person's.
            if now.as_deref() == Some(typed.as_str()) {
                return;
            }
            edited.was = now;
        }
        edited.keys += 1;
        let keys = edited.keys;
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(SAVE_AFTER).await;
            let _ = this.update(cx, |this, cx| {
                if this.edited(field).keys == keys {
                    this.save(field, cx);
                }
            });
        })
        .detach();
        cx.notify();
    }

    /// Saves what was typed in `field`, one save at a time: the next starts
    /// from the text this one saves.
    fn save(&mut self, field: Field, cx: &mut Context<Self>) {
        let text = self.edited(field).input.read(cx).value().to_string();
        let project = self.project.clone();
        let edited = self.edited(field);
        let Some(was) = edited.was.clone() else {
            return;
        };
        if edited.saving || text.chars().count() > field.max() {
            return;
        }
        if text == was {
            edited.was = None;
            return;
        }
        let edit = match field {
            Field::Instructions => ProjectEdit::Instructions { text: text.clone() },
            Field::Memory => ProjectEdit::Memory {
                memory: text.clone(),
                was: was.clone(),
            },
        };
        let told = match super::client::edit_told(&project, edit, cx) {
            Ok(told) => told,
            Err(why) => {
                self.edited(field).said = Some(why);
                cx.notify();
                return;
            }
        };
        let edited = self.edited(field);
        edited.saving = true;
        edited.said = None;
        cx.spawn(async move |this, cx| {
            let said = told.recv().await.ok();
            let _ = this.update(cx, |this, cx| {
                let changed = language::text(cx, "projects.memory_changed");
                let lost = language::text(cx, "projects.not_connected");
                let typed = this.edited(field).input.read(cx).value().to_string();
                let edited = this.edited(field);
                edited.saving = false;
                match said {
                    Some(said) if said["type"] == "project_edited" => {
                        // What was typed meanwhile is still to save, from this.
                        edited.saved = Some(text.clone());
                        edited.was = (typed != text).then_some(text);
                        if edited.was.is_some() {
                            this.save(field, cx);
                        }
                    }
                    Some(said) => {
                        let why = said["message"].as_str().unwrap_or_default();
                        edited.said = Some(if why == EditError::MemoryChanged.agent_text() {
                            changed
                        } else {
                            why.to_string()
                        });
                    }
                    None => edited.said = Some(lost),
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    /// The project's texts in the fields, where the person isn't editing.
    fn sync(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(view) = self.view(cx).cloned() else {
            return;
        };
        for field in [Field::Instructions, Field::Memory] {
            let edited = self.edited(field);
            if edited.saved.as_deref() == Some(field.of(&view)) {
                edited.saved = None;
            }
            let input = edited.input.clone();
            if edited.was.is_none()
                && edited.saved.is_none()
                && input.read(cx).value() != field.of(&view)
            {
                let text = field.of(&view).to_string();
                input.update(cx, |input, cx| input.set_value(text, window, cx));
            }
        }
    }

    fn text_field(&self, field: Field, cx: &mut Context<Self>) -> Div {
        let edited = match field {
            Field::Instructions => &self.instructions,
            Field::Memory => &self.memory,
        };
        let name = field.name();
        let count = edited.input.read(cx).value().chars().count();
        let over = count > field.max();
        let title = language::text(
            cx,
            match field {
                Field::Instructions => "projects.instructions",
                Field::Memory => "projects.memory",
            },
        );
        let said = edited.said.clone().map(|why| {
            let changed = why == language::text(cx, "projects.memory_changed");
            div()
                .id(SharedString::from(format!(
                    "project-{name}-{}",
                    if changed { "changed" } else { "said" }
                )))
                .debug_selector(move || {
                    format!(
                        "project-{name}-{}",
                        if changed { "changed" } else { "said" }
                    )
                })
                .role(Role::Status)
                .text_xs()
                .text_color(ui::danger())
                .whitespace_normal()
                .child(why)
        });
        let unsaved = edited.was.is_some();
        v_flex()
            .gap_1()
            .child(
                h_flex()
                    .gap_2()
                    .child(div().flex_1().child(ui::section_label(title.clone())))
                    .child(
                        div()
                            .debug_selector(move || format!("project-{name}-count"))
                            .text_size(rems(ui::SIDEBAR_METADATA_SIZE / 16.))
                            .text_color(if over { ui::danger() } else { ui::faint() })
                            .child(format!("{count} / {}", field.max())),
                    )
                    .child(ui::tab_stop(
                        ActionButton::new(SharedString::from(format!("project-{name}-save")))
                            .ghost()
                            .xsmall()
                            .label(language::text(cx, "projects.save"))
                            .disabled(!unsaved || over)
                            .loading(edited.saving)
                            .debug_selector(move || format!("project-{name}-save"))
                            .on_click(cx.listener(move |this, _, _, cx| this.save(field, cx))),
                    )),
            )
            .child(
                div()
                    .id(SharedString::from(format!("project-{name}")))
                    .role(Role::Group)
                    .aria_label(format!("{title}, {count} / {}", field.max()))
                    .debug_selector(move || format!("project-{name}"))
                    .rounded_lg()
                    .bg(ui::well())
                    .border_1()
                    .border_color(if over { ui::danger() } else { ui::input() })
                    .child(Textarea::new(&edited.input).appearance(false)),
            )
            .children(said)
    }

    /// The project's files and artifacts, as the rules list them.
    fn items(view: &ProjectView) -> Vec<Item> {
        let mut items: Vec<Item> = view
            .record
            .files
            .iter()
            .map(|file| {
                let artifact = view
                    .artifacts
                    .iter()
                    .find(|a| a.id == file.path && a.machine == file.machine);
                let missing = artifact.is_some_and(|a| a.missing);
                Item {
                    key: gentle_core::projects::steps::file_key(file),
                    name: file_name(&file.path),
                    pin: Pin::File { file: file.clone() },
                    at: artifact.map(|a| a.added).filter(|at| *at > 0),
                    kind: ItemKind::File {
                        kind: if missing {
                            FileKind::Missing
                        } else {
                            FileKind::File
                        },
                        file: file.clone(),
                        size: 0,
                        added: true,
                        own: false,
                    },
                }
            })
            .collect();
        // Artifacts the files don't name (shown by an agent from elsewhere).
        for artifact in &view.artifacts {
            let file = ProjectFile {
                machine: artifact.machine.clone(),
                path: artifact.id.clone(),
            };
            let key = gentle_core::projects::steps::file_key(&file);
            if items.iter().any(|item| item.key == key) {
                continue;
            }
            items.push(Item {
                key,
                name: artifact.name.clone(),
                pin: Pin::File { file: file.clone() },
                at: (artifact.added > 0).then_some(artifact.added),
                kind: ItemKind::File {
                    kind: if artifact.missing {
                        FileKind::Missing
                    } else {
                        FileKind::File
                    },
                    file,
                    size: 0,
                    added: false,
                    own: false,
                },
            });
        }
        items
    }

    fn row(
        &self,
        n: usize,
        item: &Item,
        pinned: bool,
        list: &'static str,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let ItemKind::File {
            kind, file, added, ..
        } = &item.kind
        else {
            return div().id(("project-item", n));
        };
        let missing = *kind == FileKind::Missing;
        let here = file.machine == "local";
        let base = if list == "pinned" {
            format!("project-pinned-{n}")
        } else {
            format!("project-file-{n}")
        };
        let now = now_ms();
        let about = if missing {
            language::text(cx, "projects.missing")
        } else {
            item.name
                .rsplit_once('.')
                .map(|(_, ext)| ext.to_uppercase())
                .unwrap_or_else(|| language::text(cx, "projects.file"))
        };
        let (pin, remove, open) = (item.pin.clone(), file.clone(), file.path.clone());
        let project = self.project.clone();
        let project_remove = self.project.clone();
        let tip: SharedString = file.path.clone().into();
        let open_id = format!("{base}-open");
        let mut said = vec![item.name.clone(), about.clone()];
        said.extend(item.at.map(|at| threads::ago(now, at, cx)));
        if pinned {
            said.push(language::text(cx, "projects.pinned"));
        }
        let mut row = h_flex()
            .id(SharedString::from(base.clone()))
            .debug_selector({
                let base = base.clone();
                move || base
            })
            .role(Role::ListItem)
            .aria_label(said.join(", "))
            .group("project-file")
            .w_full()
            .min_w_0()
            .gap_2()
            .child(
                ui::tab_stop(
                    h_flex()
                        .id(SharedString::from(open_id.clone()))
                        .debug_selector(move || open_id)
                        .role(Role::Button)
                        .aria_label(
                            language::text(cx, "projects.open_file").replace("{}", &item.name),
                        )
                        .flex_1()
                        .min_w_0()
                        .gap_2()
                        .px_1()
                        .py_1()
                        .rounded_md()
                        .border_1()
                        .border_color(transparent_black())
                        .when(!missing && here, |d| {
                            d.cursor_pointer().hover(|s| s.bg(ui::surface_hover()))
                        })
                        .tooltip(move |window, cx| ui::tooltip(tip.clone()).build(window, cx))
                        .on_click(cx.listener(move |_, _, _, cx| {
                            if !missing && here {
                                cx.emit(PanelEvent::OpenFile(std::path::PathBuf::from(&open)));
                            }
                        })),
                )
                .child(
                    div()
                        .flex_none()
                        .size(rems(28. / 16.))
                        .rounded_md()
                        .bg(ui::well())
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(
                            Icon::new(IconName::FileText)
                                .small()
                                .text_color(ui::muted()),
                        ),
                )
                .child(
                    v_flex()
                        .flex_1()
                        .min_w_0()
                        .child(
                            div()
                                .truncate()
                                .text_sm()
                                .text_color(if missing { ui::muted() } else { ui::fg() })
                                .child(item.name.clone()),
                        )
                        .child(
                            div()
                                .text_xs()
                                .text_color(if missing { ui::warning() } else { ui::faint() })
                                .when(missing, |d| {
                                    let id = format!("{base}-missing");
                                    d.debug_selector(move || id)
                                })
                                .child(about),
                        ),
                )
                .children(item.at.map(|at| {
                    div()
                        .flex_none()
                        .text_size(rems(ui::SIDEBAR_METADATA_SIZE / 16.))
                        .text_color(ui::faint())
                        .child(threads::ago(now, at, cx))
                })),
            );
        if *added && list == "all" {
            let id = format!("{base}-remove");
            row = row.child(ui::tab_stop(
                ActionButton::new(SharedString::from(id.clone()))
                    .ghost()
                    .xsmall()
                    .icon(Icon::new(IconName::X))
                    .tooltip(language::text(cx, "projects.remove_file").replace("{}", &item.name))
                    .debug_selector(move || id)
                    .on_click(cx.listener(move |_, _, _, cx| {
                        super::client::edit(
                            &project_remove,
                            ProjectEdit::RemoveFile {
                                file: remove.clone(),
                            },
                            cx,
                        )
                    })),
            ));
        }
        let id = format!("{base}-pin");
        let label = language::text(
            cx,
            if pinned {
                "projects.unpin"
            } else {
                "projects.pin"
            },
        )
        .replace("{}", &item.name);
        row.child(ui::tab_stop(
            ActionButton::new(SharedString::from(id.clone()))
                .ghost()
                .xsmall()
                .icon(Icon::new(if pinned {
                    IconName::PinOff
                } else {
                    IconName::Pin
                }))
                .tooltip(label)
                .selected(pinned)
                .debug_selector(move || id)
                .on_click(cx.listener(move |_, _, _, cx| {
                    super::client::edit(
                        &project,
                        ProjectEdit::Pin {
                            pin: pin.clone(),
                            pinned: !pinned,
                        },
                        cx,
                    )
                })),
        ))
    }

    fn sort_button(&self, by: SortBy, cx: &mut Context<Self>) -> Stateful<Div> {
        let on = self.sort.by == by;
        let (name, key) = match by {
            SortBy::Name => ("name", "projects.sort.name"),
            SortBy::Changed => ("changed", "projects.sort.changed"),
        };
        let arrow = if on {
            if self.sort.down { " ↓" } else { " ↑" }
        } else {
            ""
        };
        let selector = format!("project-files-sort-{name}");
        ui::tab_stop(
            div()
                .id(SharedString::from(selector.clone()))
                .debug_selector(move || selector)
                .role(Role::Button)
                .aria_label(language::text(cx, key))
                .aria_toggled(on.into())
                .rounded_sm()
                .border_1()
                .border_color(transparent_black())
                .cursor_pointer()
                .text_xs()
                .text_color(if on { ui::fg() } else { ui::muted() })
                .on_click(cx.listener(move |this, _, _, cx| {
                    // Names start at A, times at the newest.
                    this.sort = Sort {
                        by,
                        down: if on {
                            !this.sort.down
                        } else {
                            by == SortBy::Changed
                        },
                    };
                    cx.notify();
                })),
        )
        .child(format!("{}{arrow}", language::text(cx, key)))
    }

    /// Files dropped on the tab are added; on the pinned list, pinned too.
    fn dropped(&self, paths: &ExternalPaths, pin: bool, cx: &mut Context<Self>) {
        let files: Vec<ProjectFile> = paths
            .paths()
            .iter()
            .take(gentle_core::projects::model::FILES_AT_ONCE)
            .map(|path| ProjectFile {
                machine: "local".into(),
                path: path.to_string_lossy().into_owned(),
            })
            .collect();
        if files.is_empty() {
            return;
        }
        super::client::edit(
            &self.project,
            ProjectEdit::AddFiles {
                files: files.clone(),
            },
            cx,
        );
        if pin {
            for file in files {
                super::client::edit(
                    &self.project,
                    ProjectEdit::Pin {
                        pin: Pin::File { file },
                        pinned: true,
                    },
                    cx,
                );
            }
        }
    }
}

impl Render for ContextTab {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.sync(window, cx);
        let Some(view) = self.view(cx).cloned() else {
            return div().into_any_element();
        };
        let items = Self::items(&view);
        let pinned_keys: Vec<String> = view.record.pins.iter().map(pin_key).collect();
        let pinned: Vec<&Item> = view
            .record
            .pins
            .iter()
            .rev()
            .filter_map(|pin| items.iter().find(|item| item.key == pin_key(pin)))
            .collect();
        let rest: Vec<Item> = items
            .iter()
            .filter(|item| !pinned_keys.contains(&item.key))
            .cloned()
            .collect();
        let rows = list_items(&rest, "", self.sort);
        let mut pinned_list = v_flex().gap_px();
        for (n, item) in pinned.iter().enumerate() {
            pinned_list = pinned_list.child(self.row(n, item, true, "pinned", cx));
        }
        if pinned.is_empty() {
            pinned_list = pinned_list.child(
                div()
                    .id("project-pinned-drop")
                    .debug_selector(|| "project-pinned-drop".into())
                    .px_2()
                    .py_2()
                    .rounded_md()
                    .border_1()
                    .border_dashed()
                    .border_color(ui::border())
                    .text_xs()
                    .text_color(ui::faint())
                    .whitespace_normal()
                    .drag_over::<ExternalPaths>(|s, _, _, _| s.bg(ui::petal().opacity(0.18)))
                    .on_drop(cx.listener(|this, paths: &ExternalPaths, _, cx| {
                        cx.stop_propagation();
                        this.dropped(paths, true, cx)
                    }))
                    .child(language::text(cx, "projects.drag_to_pin")),
            );
        }
        let mut files = v_flex().gap_px();
        for (n, item) in rows.iter().enumerate() {
            files = files.child(self.row(n, item, false, "all", cx));
        }
        if rows.is_empty() {
            files = files.child(
                div()
                    .text_xs()
                    .text_color(ui::faint())
                    .child(language::text(cx, "projects.no_files")),
            );
        }
        let (folder, project) = (view.folder.clone(), self.project.clone());
        v_flex()
            .id("project-context")
            .debug_selector(|| "project-context".into())
            .size_full()
            .overflow_y_scroll()
            .p_3()
            .gap_4()
            .drag_over::<ExternalPaths>(|s, _, _, _| s.bg(ui::petal().opacity(0.08)))
            .on_drop(
                cx.listener(|this, paths: &ExternalPaths, _, cx| this.dropped(paths, false, cx)),
            )
            .child(self.text_field(Field::Instructions, cx))
            .child(self.text_field(Field::Memory, cx))
            .child(
                v_flex()
                    .gap_1()
                    .child(ui::section_label(language::text(cx, "projects.pinned")))
                    .child(pinned_list),
            )
            .child(
                v_flex()
                    .gap_1()
                    .child(
                        h_flex()
                            .gap_2()
                            .child(
                                div()
                                    .flex_1()
                                    .child(ui::section_label(language::text(cx, "projects.files"))),
                            )
                            .child(ui::tab_stop(
                                ActionButton::new("project-files-add")
                                    .ghost()
                                    .xsmall()
                                    .icon(Icon::new(IconName::Plus))
                                    .tooltip(language::text(cx, "projects.add_file"))
                                    .debug_selector(|| "project-files-add".into())
                                    .on_click(cx.listener(move |_, _, _, cx| {
                                        cx.emit(PanelEvent::PickFiles {
                                            project: project.clone(),
                                            start: folder.clone(),
                                        })
                                    })),
                            )),
                    )
                    .when(rows.len() > 1, |d| {
                        d.child(
                            h_flex()
                                .px_1()
                                .pb_1()
                                .border_b_1()
                                .border_color(ui::border())
                                .child(div().flex_1().child(self.sort_button(SortBy::Name, cx)))
                                .child(self.sort_button(SortBy::Changed, cx)),
                        )
                    })
                    .child(files),
            )
            .into_any_element()
    }
}
