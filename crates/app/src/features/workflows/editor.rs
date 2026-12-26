use super::*;
use crate::shared::{button::ActionButton, copy, language::text, ui};
use gentle_core::workflows::{available_slug, dirty, draft_text, parse_draft};
use gpui_kit::component::input::{Editor, EditorState, Input, InputState};
use gpui_kit::component::{h_flex, v_flex};

pub(super) struct TemplateEditor {
    revision: Revision,
    initial: String,
    pub(super) code: Entity<EditorState>,
    pub(super) slug: Option<Entity<InputState>>,
    pub(super) notice: Option<String>,
    pub(super) leaving: Option<bool>, // Close the overlay (true) or return to runs (false).
}

impl TemplateEditor {
    fn dirty(&self, cx: &App) -> bool {
        match &self.slug {
            Some(name) => !name.read(cx).value().is_empty(),
            None => dirty(&self.initial, &self.code.read(cx).text().to_string()),
        }
    }

    fn fork_name(&self, page: &Page, cx: &App) -> Option<String> {
        let name = self.slug.as_ref()?.read(cx).value().to_string();
        available_slug(&name, &page.catalog).then_some(name)
    }
}

impl WorkflowsView {
    pub(super) fn open_editor(
        &mut self,
        revision: Revision,
        definition: Value,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(initial) = draft_text(definition, revision.builtin) else {
            self.poll_error = Some(Error::Invalid);
            return;
        };
        let code = cx.new(|cx| {
            EditorState::new(window, cx)
                .line_number(true)
                .language("json")
                .default_value(initial.clone())
        });
        let slug = revision.builtin.then(|| {
            let placeholder = text(cx, "workflows.slug");
            cx.new(|cx| InputState::new(window, cx).placeholder(placeholder))
        });
        cx.subscribe(&code, |v, _, event: &InputEvent, cx| v.changed(event, cx))
            .detach();
        if let Some(input) = &slug {
            cx.subscribe(input, |v, _, event: &InputEvent, cx| v.changed(event, cx))
                .detach();
        }
        self.editor = Some(TemplateEditor {
            revision,
            initial,
            code,
            slug,
            notice: None,
            leaving: None,
        });
        cx.notify();
    }

    fn changed(&mut self, event: &InputEvent, cx: &mut Context<Self>) {
        if matches!(event, InputEvent::Change)
            && let Some(editor) = &mut self.editor
        {
            editor.notice = None;
            cx.notify();
        }
    }

    pub(crate) fn leave(&mut self, close: bool, cx: &mut Context<Self>) {
        if let Some(editor) = &mut self.editor
            && editor.dirty(cx)
        {
            editor.leaving = Some(close);
            cx.notify();
            return;
        }
        if self.editor.is_none() || !self.sending {
            self.discard(close, cx);
        }
    }

    pub(super) fn discard(&mut self, close: bool, cx: &mut Context<Self>) {
        self.editor = None;
        if close {
            cx.emit(Close);
        }
        cx.notify();
    }

    pub(super) fn template_request(
        &mut self,
        method: &str,
        cx: &mut Context<Self>,
    ) -> Option<Request> {
        let editor = self.editor.as_mut()?;
        if self.sending || editor.leaving.is_some() {
            return None;
        }
        let r = &editor.revision;
        let params = if method == "templates.fork" {
            let slug = editor.fork_name(self.page.as_ref()?, cx)?;
            json!({"source":r.slug,"version":r.version,"slug":slug})
        } else {
            if r.builtin || (method == "templates.publish" && !editor.dirty(cx)) {
                return None;
            }
            let definition = parse_draft(&editor.code.read(cx).text().to_string())
                .map_err(|(line, column)| {
                    editor.notice = Some(
                        text(cx, "workflows.syntax")
                            .replace("{line}", &line.to_string())
                            .replace("{column}", &column.to_string()),
                    );
                    cx.notify();
                })
                .ok()?;
            json!({"slug":r.slug,"definition":definition})
        };
        editor.notice = None;
        Some(Request {
            method: method.into(),
            params,
        })
    }

    pub(super) fn finish_template(
        &mut self,
        request: Request,
        result: Result<Value, Error>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.sending = false;
        let method = request.method.as_str();
        let result = result.and_then(|value| {
            let version = value["version"].as_u64().ok_or(Error::Invalid)?;
            Ok((value, version))
        });
        let (definition, version) = match result {
            Ok(value) => value,
            Err(error) => {
                if let Some(editor) = &mut self.editor {
                    editor.notice = Some(match &error {
                        #[cfg(unix)]
                        Error::Service(s)
                            if s == "unknown method" && method == "templates.validate" =>
                        {
                            text(cx, "workflows.older")
                        }
                        #[cfg(unix)]
                        Error::Service(s) if s == "conflicting revision" => {
                            format!("{s}: {}", text(cx, "workflows.conflict"))
                        }
                        _ => view::message(&error, cx),
                    });
                } else {
                    self.failure = Some((request, error));
                }
                return;
            }
        };
        if method == "templates.validate" {
            if let Some(editor) = &mut self.editor {
                editor.notice = Some(text(cx, "workflows.valid"));
            }
            return;
        }
        let slug = request.params["slug"]
            .as_str()
            .unwrap_or_default()
            .to_owned();
        let builtin = self
            .page
            .as_ref()
            .is_some_and(|page| page.catalog.iter().any(|r| r.slug == slug && r.builtin));
        let revision = Revision {
            slug,
            version,
            builtin,
        };
        if method != "templates.get" {
            self.choice = Some(revision.clone());
        }
        self.open_editor(revision, definition, window, cx);
        if method == "templates.publish"
            && let Some(editor) = &mut self.editor
        {
            editor.notice = Some(format!("{} {version}", text(cx, "workflows.published")));
        }
    }

    pub(super) fn editor_body(&self, editor: &TemplateEditor, cx: &Context<Self>) -> Div {
        let mut body = v_flex()
            .flex_1()
            .min_h_0()
            .min_w_0()
            .p_3()
            .gap_2()
            .text_sm()
            .text_color(ui::fg());
        let mut row = h_flex().flex_none().flex_wrap().gap_2();
        let locked = self.sending || editor.leaving.is_some();
        let action = |id, label, method: &'static str, disabled| {
            ActionButton::new(id)
                .copyable()
                .small()
                .label(text(cx, label))
                .disabled(locked || disabled)
                .on_click(cx.listener(move |v, _, window, cx| {
                    if let Some(request) = v.template_request(method, cx) {
                        v.send(Some(request), window, cx);
                    }
                }))
        };
        if let Some(close) = editor.leaving {
            body = body.child(copy::text(
                "editor-discard",
                text(cx, "workflows.discardPrompt"),
            ));
            row = row
                .child(
                    ActionButton::new("workflow-keep-editing")
                        .copyable()
                        .small()
                        .label(text(cx, "workflows.keepEditing"))
                        .on_click(cx.listener(|v, _, _, cx| {
                            if let Some(editor) = &mut v.editor {
                                editor.leaving = None;
                                cx.notify();
                            }
                        })),
                )
                .child(
                    ActionButton::new("workflow-discard")
                        .copyable()
                        .small()
                        .disabled(self.sending)
                        .label(text(cx, "workflows.discard"))
                        .on_click(cx.listener(move |v, _, _, cx| v.discard(close, cx))),
                );
        } else {
            let r = &editor.revision;
            row = row.child(
                ActionButton::new("workflow-back")
                    .copyable()
                    .small()
                    .disabled(locked)
                    .label(text(cx, "workflows.back"))
                    .on_click(cx.listener(|v, _, _, cx| v.leave(false, cx))),
            );
            if let Some(slug) = &editor.slug {
                let valid = self
                    .page
                    .as_ref()
                    .and_then(|p| editor.fork_name(p, cx))
                    .is_some();
                body = body
                    .child(copy::text(
                        "editor-readonly",
                        text(cx, "workflows.readonly"),
                    ))
                    .child(Input::new(slug).readonly(locked));
                if !valid {
                    body = body.child(copy::text("editor-rule", text(cx, "workflows.rule")));
                }
                row = row.child(
                    action("workflow-fork", "workflows.fork", "templates.fork", !valid)
                        .primary()
                        .debug_selector(move || {
                            if valid { "fork-ready" } else { "fork-disabled" }.into()
                        }),
                );
            } else {
                row = row
                    .child(action(
                        "workflow-validate",
                        "workflows.validate",
                        "templates.validate",
                        false,
                    ))
                    .child(
                        action(
                            "workflow-publish",
                            "workflows.publish",
                            "templates.publish",
                            !editor.dirty(cx),
                        )
                        .primary(),
                    );
            }
            let said = copy::text("editor-revision", format!("{} · #{}", r.slug, r.version));
            body = body.child(div().min_w_0().truncate().child(said));
        }
        let builtin = editor.revision.builtin;
        let notice = editor.notice.clone().map(|notice| {
            let words = copy::text("editor-notice-text", notice.clone());
            copy::hover("editor-notice", div().child(words), copy::of(notice), cx)
        });
        let code = editor.code.clone();
        let source = copy::later(move |cx| code.read(cx).value());
        let json = div()
            .size_full()
            .min_w_0()
            .debug_selector(move || {
                if builtin {
                    "builtin-json"
                } else {
                    "draft-json"
                }
                .into()
            })
            .child(
                Editor::new(&editor.code)
                    .readonly(builtin || locked)
                    .appearance(false)
                    .font_family(ui::mono())
                    .text_size(ui::code_rems(12.5))
                    .size_full(),
            );
        let json = copy::hover("editor-json", json, source, cx)
            .flex_1()
            .min_h_0();
        body.child(row).children(notice).child(json)
    }
}
