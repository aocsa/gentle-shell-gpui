use super::*;
use crate::shared::copy;
use gentle_core::workflows::name_runs;
use gentle_core::workflows::read::first_line;
use gentle_core::workflows::{field, list, step_words};
use std::cell::OnceCell;
use std::rc::Rc;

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
        let steps = Rc::new(OnceCell::<SharedString>::new());
        let all = steps.clone();
        let all = copy::later(move |_| all.get().cloned().unwrap_or_default());
        let mut lines = vec![];
        for (i, node) in s.run.template.phases().enumerate() {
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
            let mut said = format!("{label} · {}", text(cx, key));
            if let Some((time, live)) = self.time_said(s, &node.id, cx) {
                said = format!("{said} · {time}");
                if live {
                    row = row.child(ui::each_second());
                }
            }
            lines.push(said.clone());
            let said = copy::text(format!("progress-{i}"), said).all(Some(all.clone()));
            row = row.child(
                h_flex()
                    .gap_1()
                    .min_w_0()
                    .child(div().text_color(color).child(mark.to_owned()))
                    .child(div().min_w_0().text_color(ui::muted()).child(said)),
            );
        }
        _ = steps.set(lines.join("\n").into());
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
                            .child(copy::hover(
                                "detail-goal",
                                div().child(copy::text("detail-goal-text", literal(&s.run.goal))),
                                copy::of(literal(&s.run.goal)),
                                cx,
                            )),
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
            dropped_chip("workflow-dropped".into(), false, cx)
        } else {
            status(("run", false), &s.run.status, Some(s), None, cx)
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
                            .child(copy::text(
                                "working",
                                if s.current().is_some_and(|n| n.r#type == "publish") {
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
                                },
                            )),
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
            .children(
                s.retry_reason
                    .as_deref()
                    .map(|why| self.failed("retry-reason", None, why, cx)),
            );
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
                        .child(copy::text("posted", text(cx, "workflows.public"))),
                )
                .children(s.reason.as_deref().map(|reason| {
                    let reason = literal(reason);
                    let said = copy::text("posted-reason-text", reason.clone());
                    let block = div().text_color(ui::muted()).child(said);
                    copy::hover("posted-reason", block, copy::of(reason), cx)
                }));
        } else if let Some(reason) = s
            .reason
            .as_ref()
            // The person's own pause is no failure: the state says it.
            .filter(|reason| !drives_itself(s) && *reason != "operator pause")
        {
            let stopped = Some(text(cx, "workflows.stopped"));
            now = now.child(self.failed("workflow-stopped", stopped, reason, cx));
        }
        // A session also names failed reviewers: their step is folded away.
        if s.run.status == "waiting_approval" && (session || !s.reviewing()) && !drives_itself(s) {
            // A session's dock asks, and says what a loop's rounds cost.
            if !session && s.current().is_some_and(|n| n.r#type == "loop") {
                now = now.child(copy::text("exhausted", text(cx, "workflows.exhausted")));
            } else if !session && self.planning.fields.is_empty() && s.publication.is_none() {
                now = now.child(copy::text("to-review", text(cx, "workflows.review")));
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
                        .child(copy::text(format!("failures-{group}"), warning)),
                );
            }
        }
        // A run that drives itself has no steps of its own to say it at.
        if drives_itself(s) {
            now = now.children(self.step_time(s, &s.run.node, cx));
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

    /// A failure told by its first meaningful line; all of it is behind
    /// "Details", and is what Copy takes. `id` names its place.
    fn failed(
        &self,
        id: &'static str,
        label: Option<String>,
        reason: &str,
        cx: &Context<Self>,
    ) -> Div {
        let whole = literal(reason);
        let (first, more) = first_line(&whole);
        let labelled = |said: String| match &label {
            Some(label) => format!("{label}: {said}"),
            None => said,
        };
        let written = copy::of(labelled(whole.clone()));
        let words = copy::text(format!("{id}-text"), labelled(first)).copies(written.clone());
        let line = div().debug_selector(move || id.into()).child(words);
        let block = v_flex()
            .gap_1()
            .min_w_0()
            .child(copy::hover(id, line, written, cx));
        if !more {
            return block;
        }
        let open = self.failures.contains(id);
        let toggle = ActionButton::new(SharedString::from(format!("{id}-details")))
            .copyable()
            .small()
            .ghost()
            .debug_selector(move || format!("{id}-details"))
            .label(text(
                cx,
                match open {
                    true => "workflows.session.hide",
                    false => "workflows.details",
                },
            ))
            .on_click(cx.listener(move |view, _, _, cx| {
                if !view.failures.remove(id) {
                    view.failures.insert(id);
                }
                cx.notify();
            }));
        block.child(h_flex().child(toggle)).when(open, |block| {
            let words = copy::text(format!("{id}-full-text"), whole);
            let well = ui::well_box().p_2().min_w_0().child(words);
            block.child(well.debug_selector(move || format!("{id}-full")))
        })
    }

    /// What the steps produced.
    pub(in crate::features::workflows) fn results(&self, s: &Snapshot, cx: &Context<Self>) -> Div {
        let mut results = self.proposal(v_flex().min_w_0().gap_2(), s, cx);
        if !s.run.template.planning {
            results = self.drafts(results, s, "drafts", cx);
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
            .copyable()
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

    /// `place` tells these fields apart from the same ones drawn elsewhere.
    fn drafts(&self, mut card: Div, s: &Snapshot, place: &str, cx: &App) -> Div {
        let input = s.current().and_then(|node| node.input.as_ref());
        let mut artifacts = self
            .artifacts
            .iter()
            .filter(|(k, _)| !k.starts_with(':'))
            .collect::<Vec<_>>();
        artifacts.sort_by_key(|(name, _)| Some(*name) != input);
        for (name, _) in artifacts {
            card = card.children(self.output(place, name, cx));
        }
        card
    }

    /// One output's name, then its text.
    pub(in crate::features::workflows) fn output(
        &self,
        place: &str,
        name: &str,
        cx: &App,
    ) -> [Div; 2] {
        let id = format!("{place}-{name}");
        [
            copy::label(format!("{id}-name"), literal(name)),
            self.area(id, &self.artifacts[name], cx)
                .debug_selector(|| "workflow-artifact".into())
                .max_h(rems(18.)),
        ]
    }

    /// A read-only field: Copy takes its selection or all of it.
    pub(in crate::features::workflows) fn area(
        &self,
        id: impl Into<SharedString>,
        body: &Entity<TextareaState>,
        cx: &App,
    ) -> Div {
        let (chosen, whole) = (body.clone(), body.clone());
        let whole = copy::later(move |cx| whole.read(cx).value());
        let own = copy::later(move |cx| {
            let state = chosen.read(cx);
            match state.selected_value() {
                selected if selected.is_empty() => state.value(),
                selected => selected,
            }
        });
        let field = Textarea::new(body)
            .readonly(true)
            .appearance(false)
            // The field's own menu gives way to the text's.
            .context_menu(|menu, _, _| menu)
            .w_full()
            .min_w_0();
        let id: SharedString = id.into();
        let field = div().id(format!("{id}-field")).w_full().child(field);
        let field = copy::menu(field, whole.clone(), own, Some(whole.clone()));
        let block = div().w_full().min_w_0().child(field);
        copy::hover(id, block, whole, cx).w_full()
    }

    fn details(&self, s: &Snapshot, events: &[Event], cx: &Context<Self>) -> Div {
        let mut card = v_flex()
            .min_w_0()
            .gap_2()
            .p_3()
            .rounded_lg()
            .bg(ui::well())
            .text_xs();
        // Copy all takes the lines of these details, as they are written.
        let whole = Rc::new(OnceCell::<SharedString>::new());
        let all = whole.clone();
        let all = copy::later(move |_| all.get().cloned().unwrap_or_default());
        let mut lines: Vec<String> = vec![];
        let mut said = |shown: String, written: String| {
            let words = copy::text(format!("detail-line-{}", lines.len()), shown)
                .copies(copy::of(written.clone()))
                .all(Some(all.clone()));
            lines.push(written);
            words
        };
        let as_is = |line: String| (line.clone(), line);
        let (run, id) = as_is(format!(
            "{}: {}",
            text(cx, "workflows.session.aboutRun"),
            literal(&s.id)
        ));
        card = card.child(said(run, id));
        if let Some(repo) = &s.run.repository {
            let (root, written) = as_is(literal(&repo.root));
            card = card.child(said(root, written));
            let mut summary = format!("{} · {:.12}", repo.branch, repo.head);
            let mut full = format!("{} · {}", repo.branch, repo.head);
            let note = if drives_itself(s) {
                Some("workflows.implPinned")
            } else if s.local() {
                Some("workflows.localNote")
            } else if s.run.template.repository == "read" {
                Some("workflows.readOnly")
            } else {
                let base = format!(" → {}", repo.base_ref.as_ref().unwrap_or(&repo.base));
                summary.push_str(&base);
                full.push_str(&base);
                None
            };
            if let Some(note) = note {
                let (note, written) = as_is(text(cx, note));
                card = card.child(said(note, written));
            }
            card = card.child(said(literal(&summary), literal(&full)));
            if let Some(dir) = repo.other_common_dir() {
                let line = format!("{}: {}", text(cx, "workflows.common"), literal(dir));
                card = card.child(said(line.clone(), line));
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
                card = card.child(said(phase.clone(), phase));
            }
        }

        card = self.jobs(card, s, true, None, cx);
        if !s.history.is_empty() || !s.notes.is_empty() {
            card = card.child(copy::label("detail-history", text(cx, "workflows.history")));
            let messages = s
                .history
                .iter()
                .flat_map(|pair| [field(pair, "question"), field(pair, "answer")])
                .chain(s.notes.iter().map(|note| field(note, "note")));
            for (n, message) in messages.enumerate() {
                let (line, written) = as_is(literal(message));
                let block = div().child(said(line, written.clone()));
                let id = format!("detail-said-{n}");
                card = card.child(copy::hover(id, block, copy::of(written), cx));
            }
        }
        if s.run.template.planning && self.artifacts.keys().any(|k| !k.starts_with(':')) {
            let heading = copy::label("detail-earlier", text(cx, "workflows.earlier"));
            card = self.drafts(card.child(heading), s, "earlier", cx);
        }
        let history = events
            .iter()
            .map(|e| format!("{} {}", e.seq, e.kind))
            .collect::<Vec<_>>()
            .join(" · ");
        let (events, written) = as_is(literal(&history));
        let events = said(events, written);
        _ = whole.set(lines.join("\n").into());
        card.child(copy::label("detail-events", text(cx, "workflows.events")))
            .child(
                div()
                    .debug_selector(|| "workflow-events".into())
                    .child(events),
            )
    }
}
