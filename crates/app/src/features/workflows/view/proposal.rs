use super::super::session::Look;
use super::*;
use crate::shared::copy;
use gentle_core::workflows::{activity, field, list, recent_calls};

/// The last call and how much was read, in one line.
pub(in crate::features::workflows) fn activity_line(calls: &Value, cx: &App) -> Option<String> {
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
    Some(format!("{verb} {} · {counts}", literal(path)))
}

/// `key` tells one agent's activity apart from another's.
fn progress(key: &str, calls: &Value, cx: &App) -> Option<Div> {
    activity_line(calls, cx).map(|line| {
        div()
            .debug_selector(|| "workflow-activity".into())
            .text_color(ui::muted())
            .child(copy::text(format!("{key}-activity"), line))
    })
}

/// A parallel task's name and state; `details` adds its attempts.
pub(in crate::features::workflows) fn job_title(job: &Value, details: bool, cx: &App) -> String {
    let state = match field(job, "status") {
        "pending" => text(cx, "workflows.queued"),
        "running" => text(cx, "workflows.working"),
        "done" => text(cx, "workflows.done"),
        "failed" => text(cx, "workflows.failed"),
        other => literal(other),
    };
    let mut title = format!("{} · {state}", literal(field(job, "name")));
    if details {
        title.push_str(&format!(
            " · {}: {}",
            text(cx, "workflows.attempts"),
            job["attempts"]
        ));
    }
    title
}

/// The latest calls as a session lists them: what is read or searched now,
/// then what was, with no times and nothing inferred. A `stale` state says
/// only what was.
fn feed(key: &str, calls: &Value, stale: bool, cx: &App) -> Option<Div> {
    let (_, _, reads, searches) = activity(calls)?;
    let recent = recent_calls(calls, 6);
    if recent.is_empty() {
        return None;
    }
    let said = recent.into_iter().enumerate().map(|(i, (name, what))| {
        let now = i == 0 && !stale;
        let verb_key = match (name, if now { 0 } else { 1 }) {
            ("repo_read", 0) => "workflows.reading",
            ("repo_list", 0) => "workflows.listing",
            ("repo_search", 0) => "workflows.searching",
            ("repo_read", _) => "workflows.session.read",
            ("repo_list", _) => "workflows.session.listed",
            ("repo_search", _) => "workflows.session.searched",
            _ => "",
        };
        let verb = if verb_key.is_empty() {
            literal(name)
        } else {
            text(cx, verb_key)
        };
        (now, format!("{verb} {}", literal(what)))
    });
    let said: Vec<_> = said.collect();
    let count = |n: usize, one, many| format!("{n} {}", text(cx, if n == 1 { one } else { many }));
    let counts = [
        count(reads, "workflows.file", "workflows.files"),
        count(searches, "workflows.search", "workflows.searches"),
    ]
    .join(" · ");
    let whole: Vec<_> = said.iter().map(|(_, line)| line.as_str()).collect();
    let whole = copy::of(format!("{}\n{counts}", whole.join("\n")));
    let all = whole.clone();
    let lines = said.into_iter().enumerate().map(move |(i, (now, line))| {
        let mark = if now { "●" } else { "✓" };
        let line = copy::text(format!("{key}-activity-{i}"), line).all(Some(all.clone()));
        h_flex()
            .debug_selector(move || format!("activity-{i}"))
            .items_start()
            .gap_2()
            .min_w_0()
            .child(div().flex_none().w(rems(1.)).child(mark))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .when(now, |d| d.text_color(ui::fg()))
                    .child(line),
            )
    });
    let counts = copy::text(format!("{key}-activity-counts"), counts).all(Some(whole));
    Some(
        v_flex()
            .debug_selector(|| "workflow-activity".into())
            .min_w_0()
            .gap_1()
            .text_color(ui::muted())
            .children(lines)
            .child(div().text_xs().child(counts)),
    )
}

impl WorkflowsView {
    fn live(&self, key: &str, calls: &Value, cx: &App) -> Option<Div> {
        if self.session.is_some() {
            feed(key, calls, self.poll_error.is_some(), cx)
        } else {
            progress(key, calls, cx)
        }
    }

    pub(super) fn activity_card(&self, mut card: Div, s: &Snapshot, cx: &Context<Self>) -> Div {
        if s.automatic || s.pausing {
            let key = if s.pausing {
                "workflows.pausing"
            } else {
                "workflows.automatic"
            };
            card = card.child(copy::text("automatic", text(cx, key)));
        }
        // In a session the note for a send-back is written in the dock.
        let large = self.session.is_none() || !s.questions.is_empty();
        let topics = s.actions().contains(&"confirmed");
        if topics && self.session.is_some() {
            card = card.child(self.topic_cards(s, cx));
        } else if topics || large && !self.planning.fields.is_empty() {
            card = card.child(self.planning.form(s, self, cx));
        }
        if let Some(note) = &s.feedback {
            let note = literal(note);
            let said = div().child(copy::text("revising-note", note.clone()));
            card = card
                .child(copy::text("revising", text(cx, "workflows.revising")))
                .child(copy::hover("revising-block", said, copy::of(note), cx));
        }
        if s.attempt.is_some()
            && let Some(calls) = s.activity.get(&s.run.node)
        {
            card = card.children(self.live("run", calls, cx));
        }
        self.jobs(card, s, false, None, cx)
    }

    /// Parallel tasks: all of them in `details`, of the `only` step when named.
    pub(in crate::features::workflows) fn jobs(
        &self,
        mut card: Div,
        s: &Snapshot,
        details: bool,
        only: Option<&str>,
        cx: &Context<Self>,
    ) -> Div {
        let review = !s.review.is_null();
        let mut groups: Vec<_> = s.fanouts.iter().collect();
        if review {
            groups.sort_by_key(|(id, _)| s.run.template.nodes.iter().position(|n| &n.id == *id));
        }
        for (node, group) in groups {
            if only.is_some_and(|only| only != node) {
                continue;
            }
            for (n, job) in list(&group["items"]).iter().enumerate() {
                let live = (node == &s.run.node
                    && matches!(field(job, "status"), "running" | "pending"))
                    || (s.run.status == "paused" && job["status"] == "failed");
                if !(details || live || review && s.run.status == "running") {
                    continue;
                }
                let reason = job["reason"].as_str().or(job["retryReason"].as_str());
                let title = job_title(job, details, cx);
                // Listed twice, in the run and in its details.
                let key = format!("job-{details}-{node}-{n}");
                let reason = reason.map(literal);
                let whole = match &reason {
                    Some(reason) => format!("{title}\n{reason}"),
                    None => title.clone(),
                };
                let whole = copy::of(whole);
                let title = copy::text(format!("{key}-title"), title).all(Some(whole.clone()));
                let reason = reason.map(|reason| {
                    let words = copy::text(format!("{key}-reason"), reason.clone())
                        .all(Some(whole.clone()));
                    let block = div().child(words);
                    copy::hover(format!("{key}-error"), block, copy::of(reason), cx)
                });
                card = card.child(
                    v_flex()
                        .min_w_0()
                        .debug_selector(|| "workflow-job".into())
                        .child(title)
                        .children(reason)
                        .children(self.live(&key, &job["activity"], cx)),
                );
            }
        }
        card
    }

    pub(in crate::features::workflows) fn proposal(
        &self,
        mut card: Div,
        s: &Snapshot,
        cx: &Context<Self>,
    ) -> Div {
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
                        div().flex_1().min_w_0().child(
                            copy::text(
                                format!("section-{i}"),
                                format!("{title} · {}", literal(field(item, "brief"))),
                            )
                            .pressed(),
                        ),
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
                card = card.child(copy::text("not-run", text(cx, "workflows.notRun")));
            }
            let name = format!(":section{section}");
            let source = body.read(cx).value();
            let place = ("output", name.clone());
            let document = self
                .reader()
                .and_then(|r| r.show(place, &name, &source, Look::Document, cx));
            let block = div()
                .debug_selector(|| "workflow-section-body".into())
                .min_w_0();
            card = card.child(match document {
                Some(document) => block.child(document),
                None => block
                    .max_h(rems(18.))
                    .child(self.area("section-body", body, cx)),
            });
        }
        for (i, phase) in list(&s.structured["proposal"]["phases"]).iter().enumerate() {
            let deps = list(&phase["depends_on"])
                .iter()
                .filter_map(Value::as_str)
                .collect::<Vec<_>>()
                .join(", ");
            let deliverables: Vec<_> = list(&phase["deliverables"])
                .iter()
                .filter_map(Value::as_str)
                .collect();
            let heading = format!("{} · {}", field(phase, "id"), field(phase, "title"));
            // A session reads the goal and what it delivers as one document.
            let listed: Vec<_> = deliverables.iter().map(|d| format!("- {d}")).collect();
            let body = format!("{}\n\n{}", field(phase, "goal"), listed.join("\n"));
            let deps = (!deps.is_empty())
                .then(|| format!("{}: {}", text(cx, "workflows.depends"), literal(&deps)));
            let mut whole = literal(&format!("{heading}\n{body}"));
            if let Some(deps) = &deps {
                whole = format!("{whole}\n{deps}");
            }
            let whole = copy::of(whole);
            let words = |id: String, shown: String| copy::text(id, shown).all(Some(whole.clone()));
            match self.prose("phase", i, &body, cx) {
                Some(document) => {
                    card = card
                        .child(words(format!("phase-{i}"), literal(&heading)))
                        .child(document)
                }
                None => {
                    let said = literal(&format!("{heading}\n{}", field(phase, "goal")));
                    card = card.child(words(format!("phase-{i}"), said));
                    for (n, item) in deliverables.into_iter().enumerate() {
                        let id = format!("phase-{i}-{n}");
                        let said = words(id, format!("• {}", literal(item)));
                        card = card.child(said.copies(copy::of(literal(item))));
                    }
                }
            }
            if let Some(deps) = deps {
                card = card.child(words(format!("phase-{i}-depends"), deps));
            }
        }
        for (name, raw) in s.planning_files().unwrap_or_default() {
            if name.starts_with("diagrams/")
                && let Ok(graph) = serde_json::from_str::<Value>(&raw)
            {
                // Copy all takes the diagram's own source.
                let whole = copy::of(literal(&raw));
                card = card.child(copy::label(format!("diagram-{name}"), literal(&name)));
                let nodes = list(&graph["nodes"])
                    .iter()
                    .map(|n| format!("{}: {}", field(n, "id"), field(n, "label")));
                let edges = list(&graph["edges"]).iter().map(|e| {
                    let (from, to) = (field(e, "from"), field(e, "to"));
                    format!("{from} → {to}  {}", field(e, "label"))
                });
                for (n, line) in nodes.chain(edges).enumerate() {
                    let id = format!("diagram-{name}-{n}");
                    card = card.child(copy::text(id, literal(&line)).all(Some(whole.clone())));
                }
            }
        }
        if !s.sections().is_empty() {
            card = card.child(
                h_flex().child(
                    ActionButton::new("workflow-save")
                        .copyable()
                        .small()
                        .debug_selector(|| "workflow-save".into())
                        .label(text(cx, "workflows.save"))
                        .on_click(cx.listener(|v, _, _, cx| v.save_plan(cx))),
                ),
            );
            if let Some(ok) = self.planning.saved {
                let key = if ok {
                    "workflows.saved"
                } else {
                    "workflows.saveFailed"
                };
                card = card.child(copy::text("saved", text(cx, key)));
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
