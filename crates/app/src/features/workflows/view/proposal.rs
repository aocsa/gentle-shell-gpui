use super::*;
use gentle_core::workflows::{activity, field, list};

fn progress(calls: &Value, cx: &App) -> Option<Div> {
    let (name, path, reads, searches) = activity(calls)?;
    let verb = match name {
        "repo_read" => text(cx, "workflows.reading"),
        "repo_list" => text(cx, "workflows.listing"),
        "repo_search" => text(cx, "workflows.searching"),
        _ => literal(name),
    };
    let counts = text(cx, "workflows.counts")
        .replace("{n}", &reads.to_string())
        .replace("{m}", &searches.to_string());
    Some(
        div()
            .debug_selector(|| "workflow-activity".into())
            .text_color(ui::muted())
            .child(format!("{verb} {} · {counts}", literal(path))),
    )
}

impl WorkflowsView {
    pub(super) fn planning_card(&self, mut card: Div, s: &Snapshot, cx: &Context<Self>) -> Div {
        if s.automatic || s.pausing {
            card = card.child(text(
                cx,
                if s.pausing {
                    "workflows.pausing"
                } else {
                    "workflows.automatic"
                },
            ));
        }
        if !self.planning.fields.is_empty() || s.actions().contains(&"confirmed") {
            card = card.child(self.planning.form(s, cx));
        }
        if let Some(note) = &s.feedback {
            card = card
                .child(text(cx, "workflows.revising"))
                .child(literal(note));
        }
        if !s.history.is_empty() || !s.notes.is_empty() {
            card = card.child(
                h_flex().child(
                    ActionButton::new("workflow-history")
                        .small()
                        .selected(self.planning.history)
                        .label(text(cx, "workflows.history"))
                        .on_click(cx.listener(|v, _, _, cx| {
                            v.planning.history = !v.planning.history;
                            cx.notify();
                        })),
                ),
            );
            if self.planning.history {
                for pair in &s.history {
                    card = card
                        .child(literal(field(pair, "question")))
                        .child(literal(field(pair, "answer")));
                }
                for note in &s.notes {
                    card = card.child(literal(field(note, "note")));
                }
            }
        }
        if let Some(calls) = s.activity.get(&s.run.node) {
            card = card.children(progress(calls, cx));
        }
        for group in s.fanouts.values() {
            for job in list(&group["items"]) {
                let state = match field(job, "status") {
                    "pending" => text(cx, "workflows.queued"),
                    "running" => text(cx, "workflows.working"),
                    "done" => text(cx, "workflows.done"),
                    "failed" => text(cx, "workflows.failed"),
                    other => literal(other),
                };
                let reason = job["reason"].as_str().or(job["retryReason"].as_str());
                let title = format!(
                    "{} · {state} · {}: {}",
                    literal(field(job, "name")),
                    text(cx, "workflows.attempts"),
                    job["attempts"]
                );
                card = card.child(
                    v_flex()
                        .min_w_0()
                        .debug_selector(|| "workflow-job".into())
                        .child(title)
                        .children(reason.map(literal))
                        .children(progress(&job["activity"], cx)),
                );
            }
        }
        if !s.run.template.planning {
            return card;
        }
        let section = self
            .planning
            .section
            .min(s.sections().len().saturating_sub(1));
        for (i, item) in s.sections().iter().enumerate() {
            let title = literal(field(item, "title"));
            card = card.child(
                ui::option_row(("workflow-section", i), section == i)
                    .aria_label(title.clone())
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .child(format!("{title} · {}", literal(field(item, "brief")))),
                    )
                    .on_click(cx.listener(move |v, _, _, cx| {
                        v.planning.section = i;
                        cx.notify();
                    }))
                    .test_support(),
            );
        }
        if let Some(body) = self.artifacts.get(&format!(":section{section}")) {
            if s.sections()[section]["executed"] == false {
                card = card.child(text(cx, "workflows.notRun"));
            }
            card = card.child(
                div()
                    .debug_selector(|| "workflow-section-body".into())
                    .min_w_0()
                    .max_h(rems(18.))
                    .child(
                        Textarea::new(body)
                            .readonly(true)
                            .appearance(false)
                            .w_full()
                            .min_w_0(),
                    ),
            );
        }
        for phase in list(&s.structured["proposal"]["phases"]) {
            let deps = list(&phase["depends_on"])
                .iter()
                .filter_map(Value::as_str)
                .collect::<Vec<_>>()
                .join(", ");
            card = card.child(literal(&format!(
                "{} · {}\n{}",
                field(phase, "id"),
                field(phase, "title"),
                field(phase, "goal")
            )));
            for item in list(&phase["deliverables"])
                .iter()
                .filter_map(Value::as_str)
            {
                card = card.child(format!("• {}", literal(item)));
            }
            if !deps.is_empty() {
                card = card.child(format!(
                    "{}: {}",
                    text(cx, "workflows.depends"),
                    literal(&deps)
                ));
            }
        }
        for (name, raw) in s.planning_files().unwrap_or_default() {
            if name.starts_with("diagrams/")
                && let Ok(graph) = serde_json::from_str::<Value>(&raw)
            {
                card = card.child(ui::section_label(literal(&name)));
                for n in list(&graph["nodes"]) {
                    card = card.child(literal(&format!(
                        "{}: {}",
                        field(n, "id"),
                        field(n, "label")
                    )));
                }
                for e in list(&graph["edges"]) {
                    card = card.child(literal(&format!(
                        "{} → {}  {}",
                        field(e, "from"),
                        field(e, "to"),
                        field(e, "label")
                    )));
                }
            }
        }
        if !s.sections().is_empty() {
            card = card.child(
                h_flex().child(
                    ActionButton::new("workflow-save")
                        .small()
                        .debug_selector(|| "workflow-save".into())
                        .label(text(cx, "workflows.save"))
                        .on_click(cx.listener(|v, _, _, cx| v.save_plan(cx))),
                ),
            );
            if let Some(ok) = self.planning.saved {
                card = card.child(text(
                    cx,
                    if ok {
                        "workflows.saved"
                    } else {
                        "workflows.saveFailed"
                    },
                ));
            }
        }
        if self.artifacts.keys().any(|k| !k.starts_with(':')) {
            card = card.child(
                h_flex().child(
                    ActionButton::new("workflow-earlier")
                        .small()
                        .selected(self.planning.earlier)
                        .label(text(cx, "workflows.earlier"))
                        .on_click(cx.listener(|v, _, _, cx| {
                            v.planning.earlier = !v.planning.earlier;
                            cx.notify();
                        })),
                ),
            );
        }
        card
    }

    fn save_plan(&mut self, cx: &mut Context<Self>) {
        let Some((s, _)) = self.page.as_ref().and_then(|p| p.detail.as_ref()) else {
            return;
        };
        let Some(files) = s.export() else {
            self.planning.saved = Some(false);
            cx.notify();
            return;
        };
        let id = s.id.clone();
        let paths = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: None,
        });
        cx.spawn(async move |this, cx| {
            if let Ok(Ok(Some(mut paths))) = paths.await
                && let Some(path) = paths.pop()
            {
                let ok = cx
                    .background_executor()
                    .spawn(async move { crate::platform::workflows::save(&path, files).is_ok() })
                    .await;
                _ = this.update(cx, |v, cx| {
                    if v.selected.as_ref() == Some(&id) {
                        v.planning.saved = Some(ok);
                        cx.notify();
                    }
                });
            }
        })
        .detach();
    }
}
