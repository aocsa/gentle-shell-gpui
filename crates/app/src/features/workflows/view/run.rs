use super::*;
use gentle_core::workflows::name_runs;
use gentle_core::workflows::{field, list, step_words};

/// Implementation and benchmark runs have their own progress and questions.
pub(in crate::features::workflows) fn drives_itself(s: &Snapshot) -> bool {
    !s.implementation.is_null() || !s.optimization.is_null()
}

impl WorkflowsView {
    pub(in crate::features::workflows) fn progress(
        &self,
        s: &Snapshot,
        events: &[Event],
        cx: &App,
    ) -> Div {
        let done = s.done(events);
        let mut row = h_flex()
            .flex_wrap()
            .gap_2()
            .text_xs()
            .debug_selector(|| "workflow-progress".into());
        for node in s.run.template.phases() {
            let (mark, key, color) = if s.current_phase(node) {
                (
                    "●",
                    "workflows.current",
                    if s.run.status == "waiting_approval" {
                        ui::warning()
                    } else {
                        ui::accent()
                    },
                )
            } else if s.skipped(&node.id) {
                ("–", "workflows.stepSkipped", ui::muted())
            } else if done.contains(node.id.as_str()) {
                ("✓", "workflows.done", ui::success())
            } else {
                ("○", "workflows.pending", ui::faint())
            };
            let label = literal(&node.name());
            row = row.child(
                h_flex()
                    .gap_1()
                    .min_w_0()
                    .child(div().text_color(color).child(mark.to_owned()))
                    .child(
                        div()
                            .min_w_0()
                            .text_color(ui::muted())
                            .child(format!("{label} · {}", text(cx, key))),
                    ),
            );
        }
        row
    }

    pub(super) fn detail(
        &self,
        s: &Snapshot,
        events: &[Event],
        reveal_now: bool,
        cx: &Context<Self>,
    ) -> Div {
        let header = v_flex()
            .gap_2()
            .child(
                h_flex()
                    .flex_wrap()
                    .gap_2()
                    .child(
                        div()
                            .flex_1()
                            .min_w(rems(10.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(literal(&s.run.goal)),
                    )
                    .child(self.run_chip(s, cx)),
            )
            .when(!drives_itself(s), |header| {
                header.child(self.progress(s, events, cx))
            });
        ui::card()
            .debug_selector(|| "workflow-detail".into())
            .p_3()
            .gap_3()
            .flex_none()
            .min_w_0()
            .relative()
            .when(self.reveal_detail, |card| card.child(self.reveal(None, cx)))
            .child(header)
            .child(self.now_card(s, reveal_now, cx))
            .child(self.results(s, cx))
            .children(self.details_block(s, events, cx))
    }

    pub(in crate::features::workflows) fn run_chip(&self, s: &Snapshot, cx: &App) -> Div {
        if s.run.status == "cancelled" && self.optimization.dropped(&s.id) {
            dropped_chip("workflow-dropped".into(), cx)
        } else {
            status(&s.run.status, Some(s), None, cx)
        }
    }

    /// What the run does or asks now.
    pub(in crate::features::workflows) fn now_card(
        &self,
        s: &Snapshot,
        reveal_now: bool,
        cx: &Context<Self>,
    ) -> Div {
        let session = self.session.is_some();
        // What a session says once its service stops answering is not now.
        let stale = session && self.poll_error.is_some();
        let mut now = v_flex()
            .gap_2()
            .min_w_0()
            .relative()
            .debug_selector(|| "workflow-now".into())
            .when(
                s.publication.is_none()
                    && if session {
                        // Only around what it holds: the dock asks.
                        s.attempt.is_some() && !stale
                            || s.reason.is_some() && !drives_itself(s)
                            || !s.questions.is_empty()
                            || s.actions().contains(&"confirmed")
                    } else {
                        s.attempt.is_some()
                            || s.reason.is_some()
                            || s.run.status == "waiting_approval"
                    },
                |now| now.p_3().rounded_lg().bg(ui::well()),
            )
            .when(reveal_now, |row| row.child(self.reveal(None, cx)))
            .when(
                s.attempt.is_some()
                    && !stale
                    && s.posting.is_null()
                    && !s.current().is_some_and(|n| n.r#type == "pull-request"),
                |card| {
                    card.child(
                        h_flex()
                            .debug_selector(|| "workflow-working".into())
                            .gap_2()
                            .child(ui::spinner(gpui_kit::component::Size::Small, ui::info()))
                            .child(if s.current().is_some_and(|n| n.r#type == "publish") {
                                text(cx, "workflows.publishing")
                            } else {
                                format!(
                                    "{} · {}",
                                    text(cx, "workflows.working"),
                                    literal(&s.current().map_or_else(
                                        || step_words(&s.run.node).into(),
                                        |n| n.name()
                                    ))
                                )
                            }),
                    )
                },
            )
            .children(
                s.progress
                    .as_deref()
                    .filter(|_| session && !stale && s.attempt.is_some() && !s.reviewing())
                    .map(|progress| {
                        line("session-progress-note", literal(progress)).text_color(ui::muted())
                    }),
            )
            .children(s.retry_reason.as_deref().map(literal));
        let runs = self.page.as_ref().map_or(&[][..], |p| &p.runs);
        for (i, what) in list(&s.waiting)
            .iter()
            .filter_map(Value::as_str)
            .enumerate()
        {
            let said = fill(
                cx,
                "workflows.optWaiting",
                &[("{what}", literal(&name_runs(what, runs)))],
            );
            now = now.child(line(format!("workflow-waiting-{i}"), said).text_color(ui::info()));
        }
        now = now.children(left_behind("workflow", &s.leftovers, cx));
        if s.posted() {
            // Public, not stopped. The reason says what to know about it.
            now = now
                .child(
                    div()
                        .debug_selector(|| "pr-posted".into())
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(text(cx, "workflows.public")),
                )
                .children(
                    s.reason
                        .as_deref()
                        .map(|reason| div().text_color(ui::muted()).child(literal(reason))),
                );
        } else if let Some(reason) = s.reason.as_ref().filter(|_| !drives_itself(s)) {
            now = now.child(
                div()
                    .debug_selector(|| "workflow-stopped".into())
                    .child(format!(
                        "{}: {}",
                        text(cx, "workflows.stopped"),
                        literal(reason)
                    )),
            );
        }
        // A session also names failed reviewers: their step is folded away.
        if s.run.status == "waiting_approval" && (session || !s.reviewing()) && !drives_itself(s) {
            // A session's dock asks, and says what a loop's rounds cost.
            if !session && s.current().is_some_and(|n| n.r#type == "loop") {
                now = now.child(text(cx, "workflows.exhausted"));
            } else if !session && self.planning.fields.is_empty() && s.publication.is_none() {
                now = now.child(text(cx, "workflows.review"));
            }
            for (group, jobs) in &s.fanouts {
                if !s.questions.is_empty() {
                    continue;
                }
                let items = list(&jobs["items"]);
                let names = items
                    .iter()
                    .filter(|j| j["status"] == "failed")
                    .map(|j| literal(field(j, "name")))
                    .collect::<Vec<_>>();
                if names.is_empty() {
                    continue;
                }
                let key = match (s.run.template.planning && group == "research", names.len()) {
                    (true, 1) => "workflows.researchFailed",
                    (true, _) => "workflows.researchFailedMany",
                    _ => "workflows.itemsFailed",
                };
                let warning = text(cx, key)
                    .replace("{n}", &names.len().to_string())
                    .replace("{m}", &items.len().to_string())
                    .replace("{names}", &names.join(", "));
                now = now.child(
                    div()
                        .debug_selector(|| "workflow-failures".into())
                        .text_color(ui::warning())
                        .child(warning),
                );
            }
        }
        now = self.activity_card(now, s, cx);
        if s.reviewing() {
            now = now.child(self.review_card(s, cx));
        }
        now = self.publication(now, s, cx);
        if !s.implementation.is_null() {
            now = now.child(self.implementation_card(s, cx));
        }
        if !s.optimization.is_null() {
            now = now.child(self.optimization_card(s, cx));
        }
        now
    }

    /// What the steps produced.
    pub(in crate::features::workflows) fn results(&self, s: &Snapshot, cx: &Context<Self>) -> Div {
        let mut results = self.proposal(v_flex().min_w_0().gap_2(), s, cx);
        if !s.run.template.planning {
            results = self.drafts(results, s);
        }
        results
    }

    /// The collapsed history, attempts and events: its toggle, then them.
    pub(in crate::features::workflows) fn details_block(
        &self,
        s: &Snapshot,
        events: &[Event],
        cx: &Context<Self>,
    ) -> Vec<Div> {
        let toggle = ActionButton::new("workflow-details")
            .small()
            .ghost()
            .debug_selector(|| "workflow-details".into())
            .icon(Icon::new(if self.details_open {
                IconName::ChevronDown
            } else {
                IconName::ChevronRight
            }))
            .label(text(cx, "workflows.details"))
            .on_click(cx.listener(|v, _, _, cx| {
                v.details_open = !v.details_open;
                cx.notify();
            }));
        let mut block = vec![h_flex().child(toggle)];
        if self.details_open {
            block.push(self.details(s, events, cx));
        }
        block
    }

    fn drafts(&self, mut card: Div, s: &Snapshot) -> Div {
        let input = s.current().and_then(|node| node.input.as_ref());
        let mut artifacts = self
            .artifacts
            .iter()
            .filter(|(k, _)| !k.starts_with(':'))
            .collect::<Vec<_>>();
        artifacts.sort_by_key(|(name, _)| Some(*name) != input);
        for (name, _) in artifacts {
            card = card.children(self.output(name));
        }
        card
    }

    /// One output's name, then its text.
    pub(in crate::features::workflows) fn output(&self, name: &str) -> [Div; 2] {
        [
            ui::section_label(literal(name)),
            div()
                .debug_selector(|| "workflow-artifact".into())
                .w_full()
                .min_w_0()
                .max_h(rems(18.))
                .child(
                    Textarea::new(&self.artifacts[name])
                        .readonly(true)
                        .appearance(false)
                        .w_full()
                        .min_w_0(),
                ),
        ]
    }

    fn details(&self, s: &Snapshot, events: &[Event], cx: &Context<Self>) -> Div {
        let mut card = v_flex()
            .min_w_0()
            .gap_2()
            .p_3()
            .rounded_lg()
            .bg(ui::well())
            .text_xs();
        if let Some(repo) = &s.run.repository {
            card = card.child(literal(&repo.root));
            let mut summary = format!("{} · {:.12}", repo.branch, repo.head);
            if drives_itself(s) {
                card = card.child(text(cx, "workflows.implPinned"));
            } else if s.local() {
                card = card.child(text(cx, "workflows.localNote"));
            } else if s.run.template.repository == "read" {
                card = card.child(text(cx, "workflows.readOnly"));
            } else {
                summary.push_str(&format!(
                    " → {}",
                    repo.base_ref.as_ref().unwrap_or(&repo.base)
                ));
            }
            card = card.child(literal(&summary));
            if let Some(dir) = repo.other_common_dir() {
                card = card.child(format!(
                    "{}: {}",
                    text(cx, "workflows.common"),
                    literal(dir)
                ));
            }
        }
        for node in s.run.template.phases() {
            let count = s.attempts.get(&node.id).copied().unwrap_or(0);
            let mut phase = literal(&node.name());
            if let Some(round) = s.run.rounds.get(&node.id) {
                let limit = node.max_rounds.unwrap_or(1).max(1);
                let total = round.div_ceil(limit).saturating_mul(limit);
                phase.push_str(&format!(
                    " · {} {round} {} {total}",
                    text(cx, "workflows.round"),
                    text(cx, "workflows.of")
                ));
            }
            if count > 0 {
                phase.push_str(&format!(" · {}: {count}", text(cx, "workflows.attempts")));
            }
            if count > 0 || s.run.rounds.contains_key(&node.id) {
                card = card.child(phase);
            }
        }

        card = self.jobs(card, s, true, None, cx);
        if !s.history.is_empty() || !s.notes.is_empty() {
            card = card.child(ui::section_label(text(cx, "workflows.history")));
            for pair in &s.history {
                card = card
                    .child(literal(field(pair, "question")))
                    .child(literal(field(pair, "answer")));
            }
            for note in &s.notes {
                card = card.child(literal(field(note, "note")));
            }
        }
        if s.run.template.planning && self.artifacts.keys().any(|k| !k.starts_with(':')) {
            card = self.drafts(
                card.child(ui::section_label(text(cx, "workflows.earlier"))),
                s,
            );
        }
        let history = events
            .iter()
            .map(|e| format!("{} {}", e.seq, e.kind))
            .collect::<Vec<_>>()
            .join(" · ");
        card.child(ui::section_label(text(cx, "workflows.events")))
            .child(
                div()
                    .debug_selector(|| "workflow-events".into())
                    .child(literal(&history)),
            )
    }
}
