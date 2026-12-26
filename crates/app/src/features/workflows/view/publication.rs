use super::*;
use gentle_core::workflows::Read;
use gentle_core::workflows::document::holds_nothing;
use std::collections::BTreeMap;

/// The outputs a run shows, by name. A `session` also shows what only the
/// entry of a Planning run holds, so that each result it lists opens, and
/// leaves out what holds nothing.
pub(super) fn drafts(s: &Snapshot, session: bool, cx: &App) -> BTreeMap<String, String> {
    let mut drafts = written(s, session, cx);
    if session {
        // ":" names a proposal's sections and the text to publish, kept as they are.
        drafts.retain(|name, body| name.starts_with(':') || !holds_nothing(body));
    }
    drafts
}

fn written(s: &Snapshot, session: bool, cx: &App) -> BTreeMap<String, String> {
    if s.run.template.planning {
        let mut files = s.planning_files().unwrap_or_default();
        let own: Vec<_> = s
            .artifacts
            .iter()
            .filter(|(name, _)| {
                session
                    && !files.contains_key(&format!("{name}.md"))
                    && s.planning_read(name, &files) == Read::Itself
            })
            .map(|(name, body)| (name.clone(), body.clone()))
            .collect();
        files.extend(own);
        files.remove("request.md");
        files.retain(|path, _| !path.starts_with("diagrams/"));
        for (i, section) in s.sections().iter().enumerate() {
            files.insert(
                format!(":section{i}"),
                gentle_core::workflows::field(section, "body").into(),
            );
        }
        return files
            .into_iter()
            .map(|(path, body)| (path, literal(&body)))
            .collect();
    }
    let mut drafts = s.artifacts.clone();
    if let Some(entries) = s.structured.as_object() {
        for (node, result) in entries {
            if let Some(files) = result["files"].as_object() {
                for (name, contents) in files {
                    if let Some(body) = contents.as_str() {
                        drafts.remove(node);
                        drafts.insert(format!("{node} · {name}"), body.into());
                    }
                }
            }
            if let Some(items) = result["findings"].as_array() {
                let field = |v: &Value| v.as_str().unwrap_or_default().to_owned();
                let fix = text(cx, "workflows.fix");
                let lines = items
                    .iter()
                    .map(|f| {
                        format!(
                            "{} · {}\n{}\n{fix}: {}",
                            field(&f["severity"]),
                            field(&f["where"]),
                            field(&f["problem"]),
                            field(&f["fix"])
                        )
                    })
                    .collect::<Vec<_>>();
                drafts.insert(
                    node.clone(),
                    if lines.is_empty() {
                        text(cx, "workflows.noFindings")
                    } else {
                        lines.join("\n\n")
                    },
                );
            }
        }
    }
    if let Some(body) = &s.publication_body {
        drafts.insert(":body".into(), body.clone());
    }
    if s.pull_request().is_some() {
        drafts.remove("publish");
    }
    drafts
        .into_iter()
        .map(|(path, body)| (path, literal(&body)))
        .collect()
}

impl WorkflowsView {
    pub(super) fn publication(&self, card: Div, s: &Snapshot, cx: &Context<Self>) -> Div {
        let Some(p) = &s.publication else {
            return card;
        };
        let mode = text(
            cx,
            if p.draft {
                "workflows.prDraft"
            } else {
                "workflows.ready"
            },
        );
        let review = text(
            cx,
            if p.review == "clean" {
                "workflows.clean"
            } else {
                "workflows.skipped"
            },
        );
        let mut gate = ui::card()
            .debug_selector(|| "workflow-publication".into())
            .p_3()
            .gap_2()
            .min_w_0()
            .when(!s.actions().is_empty(), |gate| {
                gate.child(
                    div()
                        .text_color(ui::warning())
                        .child(text(cx, "workflows.warning")),
                )
            })
            .child(literal(&format!("{}/{} · {}", p.host, p.repo, p.remote)))
            .child(format!(
                "{} → {} · {}: {}",
                literal(&p.branch),
                literal(&p.base),
                text(cx, "workflows.commits"),
                p.commits
            ))
            .child(
                div()
                    .id("workflow-head")
                    .aria_label(literal(&p.head))
                    .child(format!("{:.12}", literal(&p.head))),
            )
            .child(format!("{mode} · {review}"))
            .child(ui::section_label(text(cx, "workflows.prTitle")))
            .child(literal(&p.title));
        if let Some(body) = self.artifacts.get(":body") {
            gate = gate
                .child(ui::section_label(text(cx, "workflows.body")))
                .child(
                    div()
                        .debug_selector(|| "workflow-publication-body".into())
                        .min_w_0()
                        .w_full()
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
        let hash = literal(s.publication_hash.as_deref().unwrap_or_default());
        let digest = literal(&p.body_sha256);
        let body_label = text(cx, "workflows.bodyHash");
        let label = text(cx, "workflows.hash");
        gate = gate.child(
            div()
                .id("workflow-hashes")
                .text_color(ui::muted())
                .text_xs()
                .aria_label(format!("{body_label}: {digest} · {label}: {hash}"))
                .child(format!("{body_label}: {digest:.12} · {label}: {hash:.12}")),
        );
        if let Some(ticket) = &self.review {
            gate = gate.relative().child(self.reveal(Some(ticket.clone()), cx));
        }
        if s.pushed {
            gate = gate.child(text(cx, "workflows.pushed"));
        }
        if let Some((number, url)) = s.pull_request() {
            gate = gate.child(url.clone()).child(
                ActionButton::new("workflow-pr")
                    .small()
                    .label(format!("{} #{number}", text(cx, "workflows.openPr")))
                    .on_click(move |_, _, cx| cx.open_url(&url)),
            );
        }
        card.child(gate)
    }
}
