use super::*;
use crate::shared::{button::ActionButton, copy, language::text, ui};
use gentle_core::workflows::literal;
use gpui_kit::component::{
    Selectable as _, h_flex,
    input::{Input, InputState},
    v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;

impl Page {
    pub(super) fn form_key(&self) -> (String, u64) {
        (self.revision.slug.clone(), self.revision.version)
    }
}

pub(super) struct Form {
    pub(super) repository: Option<Entity<InputState>>,
    /// The base branch of a Local review.
    pub(super) base: Option<Entity<InputState>>,
    /// The branch a Local review looks at; empty for the checked-out one.
    pub(super) branch: Option<Entity<InputState>>,
    pub(super) fields: Vec<Entity<InputState>>,
    /// The repository is on another machine, spelled as it does.
    remote: bool,
}

impl Form {
    pub(super) fn new(
        t: &Template,
        workspace: &str,
        remote: bool,
        window: &mut Window,
        cx: &mut Context<WorkflowsView>,
    ) -> Self {
        let hint = text(cx, "workflows.localBranchHint");
        let mut field = |value: String, label: String| {
            let input = cx.new(|cx| {
                InputState::new(window, cx)
                    .placeholder(literal(&label))
                    .default_value(literal(&value))
            });
            cx.subscribe(&input, |_, _, _: &InputEvent, cx| cx.notify())
                .detach();
            input
        };
        Self {
            remote,
            branch: t.local_review().then(|| field(String::new(), hint)),
            base: t
                .local_review()
                .then(|| field("main".into(), String::new())),
            repository: t
                .needs_repository()
                .then(|| field(workspace.into(), String::new())),
            fields: t
                .params
                .iter()
                .flatten()
                .map(|p| {
                    field(
                        p.default
                            .as_str()
                            .map(str::to_owned)
                            .unwrap_or_else(|| p.default.to_string()),
                        p.label.clone(),
                    )
                })
                .collect(),
        }
    }

    pub(super) fn create(&self, page: &Page, goal: String, cx: &App) -> Option<Request> {
        let mut args = self.params(page, cx)?;
        if page.template.repository == "pull-request" {
            if !gentle_core::workflows::review::valid_pull(&goal) {
                return None;
            }
            args["pullRequest"] = json!(goal);
        }
        args["goal"] = goal.into();
        Some(Request::new("runs.create", args))
    }

    pub(super) fn params(&self, page: &Page, cx: &App) -> Option<Value> {
        let mut args = json!({"template":page.revision.slug,"version":page.revision.version});
        if let Some(input) = &self.repository {
            let path = input.read(cx).value().to_string();
            // Another machine's path is never checked against this one.
            let absolute = match self.remote {
                true => path.starts_with('/'),
                false => std::path::Path::new(&path).is_absolute(),
            };
            if !absolute {
                return None;
            }
            args["repository"] = path.into();
        }
        if let Some(input) = &self.base {
            let name = input.read(cx).value().trim().to_string();
            if name.is_empty() {
                return None;
            }
            args["base"] = name.into();
        }
        // An older service would ignore the branch and review the checked-out one.
        if page.service.fixes
            && let Some(input) = &self.branch
        {
            let name = input.read(cx).value().trim().to_string();
            if !name.is_empty() {
                args["branch"] = name.into();
            }
        }
        if let Some(specs) = &page.template.params {
            let mut values = json!({});
            for (p, input) in specs.iter().zip(&self.fields) {
                let raw = input.read(cx).value().to_string();
                values[&p.key] = match p.r#type.as_str() {
                    "boolean" => raw.parse::<bool>().ok()?.into(),
                    "number" => raw.trim().parse::<serde_json::Number>().ok()?.into(),
                    "string" => raw.into(),
                    _ => return None,
                };
            }
            args["params"] = values;
        }
        Some(args)
    }

    pub(super) fn render(&self, t: &Template, branches: bool, cx: &Context<WorkflowsView>) -> Div {
        let mut column = v_flex().gap_2();
        if let Some(repo) = &self.repository {
            column = column.child(repository_field(repo, self.remote, cx));
        }
        if let Some(base) = &self.base {
            let label = text(cx, "workflows.localBase");
            let said = copy::text("form-base", label.clone());
            column = column.child(said).child(
                div()
                    .id("workflow-base")
                    .aria_label(label)
                    .debug_selector(|| "workflow-base".into())
                    .child(Input::new(base)),
            );
        }
        if branches && let Some(branch) = &self.branch {
            let label = text(cx, "workflows.localBranch");
            let said = copy::text("form-branch", label.clone());
            column = column.child(said).child(
                div()
                    .id("workflow-branch")
                    .aria_label(label)
                    .debug_selector(|| "workflow-branch".into())
                    .child(Input::new(branch)),
            );
        }
        for (i, (p, input)) in t.params.iter().flatten().zip(&self.fields).enumerate() {
            let said = copy::text(format!("form-label-{i}"), literal(&p.label));
            column = column.child(said).children(p.description.clone().map(|d| {
                let said = copy::text(format!("form-about-{i}"), literal(&d));
                div().text_color(ui::muted()).child(said)
            }));
            if p.r#type == "boolean" {
                let enabled = input.read(cx).value().as_ref() == "true";
                let field = input.clone();
                let value = text(
                    cx,
                    if enabled {
                        "workflows.yes"
                    } else {
                        "workflows.no"
                    },
                );
                column = column.child(
                    h_flex().child(
                        ActionButton::new(("workflow-toggle", i))
                            .copyable()
                            .debug_selector(|| "workflow-toggle".into())
                            .small()
                            .selected(enabled)
                            .aria_label(format!("{}: {value}", literal(&p.label)))
                            .label(value)
                            .on_click(cx.listener(move |_, _, window, cx| {
                                field.update(cx, |s, cx| {
                                    s.set_value((!enabled).to_string(), window, cx)
                                })
                            })),
                    ),
                );
            } else {
                column = column.child(
                    div()
                        .id(("workflow-field", i))
                        .aria_label(literal(&p.label))
                        .child(Input::new(input)),
                );
            }
        }
        column
    }
}

/// The repository path, with this computer's folder picker when it is here.
pub(super) fn repository_field(
    repo: &Entity<InputState>,
    remote: bool,
    cx: &Context<WorkflowsView>,
) -> Div {
    let field = repo.clone();
    let label = text(cx, "workflows.repository");
    let pick = ActionButton::new("workflow-pick")
        .copyable()
        .small()
        .label(text(cx, "workspace.open_folder"))
        .on_click(cx.listener(move |_, _, window, cx| {
            let field = field.clone();
            let paths = cx.prompt_for_paths(PathPromptOptions {
                files: false,
                directories: true,
                multiple: false,
                prompt: None,
            });
            cx.spawn_in(window, async move |this, cx| {
                if let Ok(Ok(Some(mut paths))) = paths.await
                    && let Some(path) = paths.pop()
                    && let Some(path) = path.to_str()
                {
                    _ = this.update_in(cx, |_, window, cx| {
                        field.update(cx, |s, cx| s.set_value(path.to_owned(), window, cx))
                    });
                }
            })
            .detach();
        }));
    v_flex()
        .gap_2()
        .child(
            h_flex()
                .flex_wrap()
                .gap_2()
                .child(copy::text("form-repository", label.clone()))
                .when(!remote, |row| row.child(pick)),
        )
        .child(
            div()
                .id("workflow-repository")
                .aria_label(label)
                .debug_selector(|| "workflow-repository".into())
                .child(Input::new(repo)),
        )
}
