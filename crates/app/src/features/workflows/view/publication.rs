use super::super::session::Look;
use super::*;
use crate::shared::copy;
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
    /// Formatted to read, or the exact text that is published.
    pub(in crate::features::workflows) fn body_switch(&self, cx: &Context<Self>) -> Div {
        let labels = [
            text(cx, "workflows.read.formatted"),
            text(cx, "workflows.read.exactText"),
        ];
        let view = cx.entity().downgrade();
        let switch = ui::segmented_keys(
            "publication-view-choice",
            text(cx, "workflows.read.bodyView"),
            &labels,
            Some(usize::from(self.exact_body)),
            move |chosen, _, cx| {
                let exact = *chosen == 1;
                _ = view.update(cx, |view, cx| {
                    view.exact_body = exact;
                    cx.notify();
                });
            },
        );
        h_flex().child(
            div()
                .debug_selector(|| "publication-view".into())
                .child(switch),
        )
    }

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
        let target = format!("{}/{} · {}", p.host, p.repo, p.remote);
        let commits = text(cx, "workflows.commits");
        let route = format!("{} → {} · {commits}: {}", p.branch, p.base, p.commits);
        let hash = literal(s.publication_hash.as_deref().unwrap_or_default());
        let digest = literal(&p.body_sha256);
        let body_label = text(cx, "workflows.bodyHash");
        let label = text(cx, "workflows.hash");
        let hashes = format!("{body_label}: {digest} · {label}: {hash}");
        let kind = format!("{mode} · {review}");
        // Copy all takes what is published, its commit and hashes whole.
        let whole = [&target, &route, &p.head, &kind, &p.title, &hashes]
            .map(|line| literal(line))
            .join("\n");
        let whole = copy::of(whole);
        let said = |id: &'static str, shown: String| copy::text(id, shown).all(Some(whole.clone()));
        let mut gate = ui::card()
            .debug_selector(|| "workflow-publication".into())
            .p_3()
            .gap_2()
            .min_w_0()
            .when(!s.actions().is_empty(), |gate| {
                gate.child(
                    div()
                        .text_color(ui::warning())
                        .child(said("publication-warning", text(cx, "workflows.warning"))),
                )
            })
            .child(said("publication-target", literal(&target)))
            .child(said("publication-route", literal(&route)))
            .child(
                div()
                    .id("workflow-head")
                    .aria_label(literal(&p.head))
                    .child(
                        said("publication-head", format!("{:.12}", literal(&p.head)))
                            .copies(copy::of(literal(&p.head))),
                    ),
            )
            .child(said("publication-kind", kind))
            .child(copy::label(
                "publication-title-label",
                text(cx, "workflows.prTitle"),
            ))
            .child(said("publication-title", literal(&p.title)));
        if let Some(body) = self.artifacts.get(":body") {
            gate = gate.child(copy::label(
                "publication-body-label",
                text(cx, "workflows.body"),
            ));
            let exact = self
                .area("publication-body", body, cx)
                .debug_selector(|| "workflow-publication-body".into())
                .max_h(rems(18.));
            let written = body.read(cx).value();
            let formatted = self.reader().and_then(|reader| {
                let place = ("publication-body", "body".to_owned());
                reader.show(place, "body.md", &written, Look::Prose, cx)
            });
            gate = match formatted {
                Some(document) => gate
                    .child(self.body_switch(cx))
                    .child(
                        line(
                            "publication-exact-note",
                            text(cx, "workflows.read.exactNote"),
                        )
                        .text_xs()
                        .text_color(ui::muted()),
                    )
                    .child(match self.exact_body {
                        true => exact.into_any_element(),
                        false => document,
                    }),
                // Where nothing formats it, the exact text is all there is.
                None => gate.child(exact),
            };
        }
        gate = gate.child(
            div()
                .id("workflow-hashes")
                .text_color(ui::muted())
                .text_xs()
                .aria_label(hashes.clone())
                .child(
                    said(
                        "publication-hashes",
                        format!("{body_label}: {digest:.12} · {label}: {hash:.12}"),
                    )
                    .copies(copy::of(hashes)),
                ),
        );
        if let Some(ticket) = &self.review {
            gate = gate.relative().child(self.reveal(Some(ticket.clone()), cx));
        }
        if s.pushed {
            gate = gate.child(said("publication-pushed", text(cx, "workflows.pushed")));
        }
        if let Some((number, url)) = s.pull_request() {
            gate = gate.child(said("publication-url", url.clone())).child(
                ActionButton::new("workflow-pr")
                    .copyable()
                    .small()
                    .label(format!("{} #{number}", text(cx, "workflows.openPr")))
                    .on_click(move |_, _, cx| cx.open_url(&url)),
            );
        }
        card.child(gate)
    }
}
