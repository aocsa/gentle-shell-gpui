use super::*;
use std::collections::BTreeMap;

pub(super) fn drafts(s: &Snapshot, cx: &App) -> BTreeMap<String, String> {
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
}

impl WorkflowsView {
    pub(super) fn publication(&self, mut card: Div, s: &Snapshot, cx: &Context<Self>) -> Div {
        if let Some(repo) = &s.run.repository {
            card = card.child(repo.root.clone()).child(format!(
                "{} · {:.12} → {}",
                repo.branch,
                repo.head,
                repo.base_ref.as_ref().unwrap_or(&repo.base)
            ));
            if let Some(dir) = repo.other_common_dir() {
                card = card.child(format!("{}: {dir}", text(cx, "workflows.common")));
            }
        }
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
            .child(format!("{}/{} · {}", p.host, p.repo, p.remote))
            .child(format!(
                "{} → {} · {}: {}",
                p.branch,
                p.base,
                text(cx, "workflows.commits"),
                p.commits
            ))
            .child(
                div()
                    .id("workflow-head")
                    .aria_label(p.head.clone())
                    .child(format!("{:.12}", p.head)),
            )
            .child(format!("{mode} · {review}"))
            .child(ui::section_label(text(cx, "workflows.prTitle")))
            .child(p.title.clone());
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
        let hash = s.publication_hash.as_deref().unwrap_or_default();
        let body_label = text(cx, "workflows.bodyHash");
        let label = text(cx, "workflows.hash");
        gate = gate.child(
            div()
                .id("workflow-hashes")
                .text_color(ui::muted())
                .text_xs()
                .aria_label(format!("{body_label}: {} · {label}: {hash}", p.body_sha256))
                .child(format!(
                    "{body_label}: {:.12} · {label}: {hash:.12}",
                    p.body_sha256
                )),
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
