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
    let files = text(
        cx,
        if reads == 1 {
            "workflows.file"
        } else {
            "workflows.files"
        },
    );
    let queries = text(
        cx,
        if searches == 1 {
            "workflows.search"
        } else {
            "workflows.searches"
        },
    );
    let counts = format!("{reads} {files} · {searches} {queries}");
    Some(
        div()
            .debug_selector(|| "workflow-activity".into())
            .text_color(ui::muted())
            .child(format!("{verb} {} · {counts}", literal(path))),
    )
}

impl WorkflowsView {
    pub(super) fn activity_card(&self, mut card: Div, s: &Snapshot, cx: &Context<Self>) -> Div {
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
        if s.attempt.is_some()
            && let Some(calls) = s.activity.get(&s.run.node)
        {
            card = card.children(progress(calls, cx));
        }
        self.jobs(card, s, false, cx)
    }

    pub(super) fn jobs(
        &self,
        mut card: Div,
        s: &Snapshot,
        details: bool,
        cx: &Context<Self>,
    ) -> Div {
        let review = !s.review.is_null();
        let mut groups: Vec<_> = s.fanouts.iter().collect();
        if review {
            groups.sort_by_key(|(id, _)| s.run.template.nodes.iter().position(|n| &n.id == *id));
        }
        for (node, group) in groups {
            for job in list(&group["items"]) {
                let live = (node == &s.run.node
                    && matches!(field(job, "status"), "running" | "pending"))
                    || (s.run.status == "paused" && job["status"] == "failed");
                if !(details || live || review && s.run.status == "running") {
                    continue;
                }
                let state = match field(job, "status") {
                    "pending" => text(cx, "workflows.queued"),
                    "running" => text(cx, "workflows.working"),
                    "done" => text(cx, "workflows.done"),
                    "failed" => text(cx, "workflows.failed"),
                    other => literal(other),
                };
                let reason = job["reason"].as_str().or(job["retryReason"].as_str());
                let mut title = format!("{} · {state}", literal(field(job, "name")));
                if details {
                    title.push_str(&format!(
                        " · {}: {}",
                        text(cx, "workflows.attempts"),
                        job["attempts"]
                    ));
                }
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
        card
    }

    pub(super) fn proposal(&self, mut card: Div, s: &Snapshot, cx: &Context<Self>) -> Div {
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
