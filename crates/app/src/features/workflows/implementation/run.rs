//! One Implementation run: progress, the offer, questions and where the work is.
use super::super::diff::mono;
use super::super::session::{Look, Note, Reader};
use super::super::view::{fill, line};
use super::*;
use crate::shared::copy;
use gentle_core::workflows::document::is_markdown;
use gentle_core::workflows::read::plain_title;
use gentle_core::workflows::sidebar::implementation_stage;

/// `id` is for a heading drawn more than once.
fn heading(id: &str, cx: &App, key: &'static str) -> Div {
    copy::label(format!("{key}-{id}"), text(cx, key))
}

/// A command in a box of its own, with its Copy button.
fn command_block(id: String, command: String, cx: &App) -> Div {
    let words = copy::text(format!("{id}-text"), command.clone());
    copy::hover(id, mono().child(words), copy::of(command), cx)
}

fn count(value: &Value) -> u64 {
    value.as_u64().unwrap_or(0)
}

fn stage(cx: &App, stage: &str) -> String {
    implementation_stage(stage).map_or_else(|| literal(stage), |key| text(cx, key))
}

fn task_state(cx: &App, state: TaskState) -> String {
    let key = match state {
        TaskState::NotStarted => "workflows.implNotStarted",
        TaskState::Implementing => "workflows.implImplementing",
        TaskState::WritingTests => "workflows.implWritingTests",
        TaskState::WaitingImplement => "workflows.implWaitImplement",
        TaskState::WaitingTests => "workflows.implWaitTests",
        TaskState::Done => "workflows.implTaskDone",
        TaskState::Merged => "workflows.implMerged",
        TaskState::Other(step) if !step.is_empty() => return literal(&step),
        TaskState::Other(_) => "workflows.implUnknown",
    };
    text(cx, key)
}

fn result_label(id: String, cx: &App, result: &Value) -> Div {
    let (label, color) = if passed(result) {
        (text(cx, "workflows.implPassed"), ui::success())
    } else {
        let why = match (result["stopped"].as_str(), result["code"].as_i64()) {
            (Some(why), _) => literal(why),
            (None, Some(code)) => fill(cx, "workflows.implExit", &[("{n}", code.to_string())]),
            _ => text(cx, "workflows.implNoResult"),
        };
        (
            format!("{} · {why}", text(cx, "workflows.implFailed")),
            ui::danger(),
        )
    };
    div().text_color(color).child(copy::text(id, label))
}

impl WorkflowsView {
    pub(in crate::features::workflows) fn implementation_card(
        &self,
        s: &Snapshot,
        cx: &Context<Self>,
    ) -> Div {
        let i = &s.implementation;
        let mut card = v_flex().gap_2().min_w_0();
        // A finished run opens with what came out of it.
        let finished = matches!(s.run.status.as_str(), "completed" | "cancelled");
        if finished {
            card = implementation_branch(card, s, cx);
        }
        card = card
            .children(self.fix_of(s, cx))
            .children(self.child_of(s, cx));
        let phases = list(&i["phases"]);
        if let Some(index) = i["phase"].as_u64()
            && (index as usize) < phases.len()
        {
            let position = fill(
                cx,
                "workflows.implPhase",
                &[
                    ("{x}", (index + 1).to_string()),
                    ("{y}", phases.len().to_string()),
                ],
            );
            let said = match s.phase_title(index as usize) {
                Some(title) => format!("{position}: {title}"),
                None => position,
            };
            card = card.child(line("impl-phase", said).font_weight(FontWeight::SEMIBOLD));
        }
        if !finished {
            card = card.child(line(
                "impl-stage",
                format!(
                    "{}: {}",
                    text(cx, "workflows.implStage"),
                    stage(cx, field(i, "stage"))
                ),
            ));
        }
        if count(&i["round"]) > 0 {
            card = card.child(line(
                "impl-round",
                fill(
                    cx,
                    "workflows.implRound",
                    &[
                        ("{n}", count(&i["round"]).to_string()),
                        ("{m}", count(&i["roundLimit"]).to_string()),
                    ],
                ),
            ));
        }
        let turns = self
            .page
            .as_ref()
            .and_then(|p| p.service.turns.as_ref())
            .filter(|t| t.id == s.id);
        let mut used = match turns {
            Some(turns) => fill(
                cx,
                "workflows.implTurns",
                &[("{n}", turns.count.to_string())],
            ),
            None => text(cx, "workflows.implTurnsUnknown"),
        };
        let running = s.running_agents();
        if running > 0 {
            let more = fill(cx, "workflows.implRunning", &[("{n}", running.to_string())]);
            used.push_str(&format!(" (+{more})"));
        }
        card = card.child(line("impl-turns", used).map(|turns| {
            if self.session.is_some() {
                turns.text_xs().text_color(ui::muted())
            } else {
                turns.text_size(rems(1.15)).font_weight(FontWeight::BOLD)
            }
        }));
        if count(&i["roundLimit"]) > 0 {
            card = card.child(
                line(
                    "impl-limits",
                    fill(
                        cx,
                        "workflows.implLimits",
                        &[("{n}", count(&i["roundLimit"]).to_string())],
                    ),
                )
                .text_xs()
                .text_color(ui::muted()),
            );
        }
        if !field(i, "checkHost").is_empty() {
            let host = literal(field(i, "checkHost"));
            card = card.child(line(
                "impl-check-host",
                fill(cx, "workflows.checksOnUsed", &[("{host}", host)]),
            ));
        }
        if let Some(problem) = i["problem"].as_str() {
            let said = text(cx, "workflows.implProblem");
            let warning = div().min_w_0().text_color(ui::warning());
            card = card.child(match self.prose("impl-problem", 0, problem, cx) {
                Some(document) => v_flex()
                    .min_w_0()
                    .child(warning.child(copy::text("impl-problem-title", format!("{said}:"))))
                    .child(document),
                None => {
                    let said = format!("{said}: {}", literal(problem));
                    let words = copy::text("impl-problem-text", said.clone());
                    let block = warning.child(words);
                    copy::hover("impl-problem-block", block, copy::of(said), cx)
                }
            });
        }
        // A session keeps merged tasks and approved phases with what came
        // before.
        let grouped = self.session.is_some() && !s.builds_change();
        if !grouped || s.merged_tasks().is_empty() {
            card = self.implementation_tasks(card, s, cx);
        }
        for (n, merge) in list(&i["merges"]).iter().enumerate() {
            let refused = &merge["refused"];
            if refused.is_object() {
                let said = format!(
                    "{}: {} {} · {}",
                    text(cx, "workflows.implRefused"),
                    literal(field(refused, "task")),
                    literal(field(refused, "path")),
                    literal(field(refused, "reason"))
                );
                let said = copy::text(format!("impl-refused-{n}"), said);
                card = card.child(div().text_color(ui::warning()).child(said));
            }
        }
        // With an offer, its own results are shown in the offer.
        if s.offer().is_none() {
            card = self.implementation_results(card, s, list(&i["results"]), cx);
        }
        card = implementation_findings(card, s, self.reader(), cx);
        let comments = list(&i["feedback"]);
        if !comments.is_empty() {
            card = card.child(heading("card", cx, "workflows.implComments"));
            for (n, comment) in comments.iter().filter_map(Value::as_str).enumerate() {
                let comment = literal(comment);
                let id = format!("impl-comment-{n}");
                let words = copy::text(format!("{id}-text"), comment.clone());
                let block = div().child(words);
                card = card.child(copy::hover(id, block, copy::of(comment), cx));
            }
        }
        let approvals = list(&i["approvals"]);
        let behind = if grouped {
            s.moved_approvals().len()
        } else {
            0
        };
        let approvals = &approvals[behind..];
        if !approvals.is_empty() {
            card = card.child(heading("card", cx, "workflows.implApproved"));
            for (n, approval) in approvals.iter().enumerate() {
                let phase = literal(field(approval, "phase"));
                let commit = literal(field(approval, "commit"));
                let said = copy::text(
                    format!("impl-approved-{n}"),
                    format!("✓ {phase} · {commit:.12}"),
                );
                card = card.child(said.copies(copy::of(format!("✓ {phase} · {commit}"))));
            }
        }
        if s.offer().is_some() && !s.builds_change() {
            card = card.child(self.implementation_offer(s, cx));
        }
        if let Some(question) = s.question().filter(|_| !s.builds_change()) {
            let mut asked = v_flex()
                .gap_2()
                .min_w_0()
                .debug_selector(|| "impl-question".into())
                .child(div().text_color(ui::warning()).child(copy::text(
                    "impl-question-title",
                    text(cx, "workflows.implQuestion"),
                )))
                .child(self.prose_or("impl-question", 0, &question.reason, cx));
            if question.kind != "service" && self.session.is_none() {
                asked = asked.child(self.comment_box("workflows.implRetryHint", cx));
            }
            card = card.child(asked);
        }
        if !finished {
            card = implementation_branch(card, s, cx);
        }
        card
    }

    pub(in crate::features::workflows) fn comment_box(
        &self,
        key: &'static str,
        cx: &Context<Self>,
    ) -> Div {
        let label = text(cx, key);
        let said = copy::text(format!("{key}-comment"), label.clone());
        v_flex().gap_1().min_w_0().child(said).when_some(
            self.implementation.comment.as_ref(),
            |column, state| {
                column.child(
                    div()
                        .id("impl-comment")
                        .aria_label(label)
                        .debug_selector(|| "impl-comment".into())
                        .min_w_0()
                        .child(Textarea::new(state).w_full()),
                )
            },
        )
    }

    pub(in crate::features::workflows) fn implementation_tasks(
        &self,
        mut card: Div,
        s: &Snapshot,
        cx: &Context<Self>,
    ) -> Div {
        let tasks = list(&s.implementation["tasks"]);
        if tasks.is_empty() {
            return card;
        }
        card = card.child(heading("card", cx, "workflows.implTasks"));
        for (n, task) in tasks.iter().enumerate() {
            let id = field(task, "id");
            card = card.child(line(
                format!("impl-task-{n}"),
                format!(
                    "{}: {} · {}",
                    literal(id),
                    literal(&plain_title(field(task, "title"))),
                    task_state(cx, s.task_state(id))
                ),
            ));
        }
        let repair = "@integration";
        if list(&s.implementation["units"])
            .iter()
            .any(|u| u["task"] == repair)
        {
            let said = format!(
                "{} · {}",
                text(cx, "workflows.implRepair"),
                task_state(cx, s.task_state(repair))
            );
            card = card.child(copy::text("impl-repair", said));
        }
        card
    }

    fn implementation_results(
        &self,
        mut card: Div,
        s: &Snapshot,
        results: &[Value],
        cx: &Context<Self>,
    ) -> Div {
        let missing = if s.offer().is_some() {
            s.missing_checks()
        } else {
            Vec::new()
        };
        if results.is_empty() && missing.is_empty() {
            return card;
        }
        card = card.child(heading("card", cx, "workflows.implResults"));
        for (n, result) in results.iter().enumerate() {
            let name = field(result, "name");
            let open = self.implementation.open.contains(&n);
            let output = field(result, "output");
            let mut row = v_flex()
                .gap_1()
                .min_w_0()
                .debug_selector(move || format!("impl-check-{n}"))
                .child(
                    div()
                        .min_w_0()
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(copy::text(format!("impl-check-name-{n}"), literal(name))),
                )
                .child(command_block(
                    format!("impl-command-{n}"),
                    literal(&s.command_line(name)),
                    cx,
                ))
                .child(result_label(format!("impl-result-{n}"), cx, result));
            if !output.trim().is_empty() {
                let label = text(
                    cx,
                    if open {
                        "workflows.implHideOutput"
                    } else {
                        "workflows.implShowOutput"
                    },
                );
                row = row.child(
                    h_flex().child(
                        ActionButton::new(("impl-show-output", n))
                            .copyable()
                            .small()
                            .ghost()
                            .debug_selector(move || format!("impl-show-output-{n}"))
                            .label(label)
                            .on_click(cx.listener(move |view, _, _, cx| {
                                let open = &mut view.implementation.open;
                                if !open.remove(&n) {
                                    open.insert(n);
                                }
                                cx.notify();
                            })),
                    ),
                );
                if open {
                    // One text, however many lines, so that they select together.
                    let said = output.lines().collect::<Vec<_>>().join("\n");
                    let said = SharedString::from(literal(&said));
                    let id = format!("impl-output-{n}");
                    let words = copy::text(format!("{id}-text"), said.clone());
                    let well = ui::well_box()
                        .p_2()
                        .min_w_0()
                        .child(words)
                        .debug_selector(move || format!("impl-output-{n}"));
                    row = row.child(copy::hover(id, well, copy::of(said), cx));
                }
            }
            card = card.child(row);
        }
        for name in missing {
            let said = format!(
                "{} · {}",
                literal(&name),
                text(cx, "workflows.implNoResult")
            );
            let id = format!("impl-check-missing-{name}");
            card = card.child(
                div()
                    .min_w_0()
                    .debug_selector(|| "impl-check-missing".into())
                    .text_color(ui::danger())
                    .child(copy::text(id, said)),
            );
        }
        card
    }

    fn implementation_offer(&self, s: &Snapshot, cx: &Context<Self>) -> Div {
        let offer = &s.implementation["offer"];
        let ticket = s.offer();
        let mut card = ui::card()
            .relative()
            .debug_selector(|| "impl-offer".into())
            .p_3()
            .gap_2()
            .min_w_0()
            .child(heading("offer", cx, "workflows.implOffer"))
            .when(ticket.is_some() && self.review == ticket, |card| {
                card.child(self.reveal(ticket.clone(), cx))
            })
            .child(line(
                "impl-commit",
                format!(
                    "{}: {}",
                    text(cx, "workflows.implCommit"),
                    literal(field(offer, "commit"))
                ),
            ));
        if s.approvable().is_none() {
            card = card.child(
                line(
                    "impl-cannot-approve",
                    text(cx, "workflows.implCannotApprove"),
                )
                .text_color(ui::danger()),
            );
        }
        card = match s.left_out() {
            Some(commits) if commits.is_empty() => {
                card.child(line("impl-omits-none", text(cx, "workflows.implOmitsNone")))
            }
            Some(commits) => {
                let mut warning = v_flex()
                    .gap_1()
                    .min_w_0()
                    .p_2()
                    .rounded_md()
                    .bg(ui::warning().opacity(0.12))
                    .text_color(ui::warning())
                    .font_weight(FontWeight::SEMIBOLD)
                    .debug_selector(|| "impl-omits".into())
                    .child(copy::text("impl-omits", text(cx, "workflows.implOmits")));
                for (n, (commit, phase)) in commits.into_iter().enumerate() {
                    let what = match phase {
                        Some(phase) => fill(
                            cx,
                            "workflows.implOmitApproved",
                            &[("{phase}", literal(&phase))],
                        ),
                        None => text(cx, "workflows.implOmitMerged"),
                    };
                    let said = format!("{} · {what}", literal(&commit));
                    warning = warning.child(copy::text(format!("impl-omit-{n}"), said));
                }
                card.child(warning)
            }
            None => card.child(div().text_color(ui::warning()).child(copy::text(
                "impl-omits-unknown",
                text(cx, "workflows.implOmitsUnknown"),
            ))),
        };
        card = self.implementation_results(card, s, list(&offer["results"]), cx);
        let (files, cut) = s.unmerged_files();
        if !files.is_empty() || cut {
            let mut warning = v_flex()
                .gap_1()
                .min_w_0()
                .text_color(ui::warning())
                .debug_selector(|| "impl-unmerged".into())
                .child(copy::text(
                    "impl-unmerged-title",
                    text(cx, "workflows.implUnmerged"),
                ));
            for (n, (path, task, ignored)) in files.into_iter().enumerate() {
                let why = text(
                    cx,
                    if ignored {
                        "workflows.implIgnored"
                    } else {
                        "workflows.implOutOfScope"
                    },
                );
                let said = format!("{} · {} · {why}", literal(&path), literal(&task));
                warning = warning.child(copy::text(format!("impl-unmerged-{n}"), said));
            }
            if cut {
                let said = text(cx, "workflows.implCut");
                warning = warning.child(copy::text("impl-unmerged-cut", said));
            }
            card = card.child(warning);
        }
        self.implementation
            .diff
            .show(
                card.child(heading("offer", cx, "workflows.implDiff")),
                &DIFF,
                cx,
            )
            .children(
                (self.session.is_none())
                    .then(|| self.comment_box("workflows.implSendBackHint", cx)),
            )
    }

    /// `runs.create` for a Local review of what a fix run delivered.
    fn result_request(&self, cx: &App) -> Option<Value> {
        let page = self.page.as_ref()?;
        let (s, _) = page.detail.as_ref()?;
        let (root, branch, base) = s.result_review()?;
        let template = page.service.local_review(&page.catalog)?;
        let goal = self.implementation.result.as_ref()?.read(cx).value();
        if self.selected.as_ref() != Some(&s.id) || goal.trim().is_empty() {
            return None;
        }
        Some(
            json!({"template":template.slug,"version":template.version,"goal":goal.as_ref(),
            "repository":root,"baseCommit":base,"branch":branch}),
        )
    }

    /// A fix run: the review it works for, and the way to look at its result.
    fn fix_of(&self, s: &Snapshot, cx: &Context<Self>) -> Option<Div> {
        let review = s.fix_of()?.to_owned();
        let of = &s.implementation["review"];
        let ids = list(&of["comments"])
            .iter()
            .filter_map(Value::as_u64)
            .map(|id| id.to_string())
            .collect::<Vec<_>>()
            .join(", ");
        let mut block = v_flex()
            .gap_1()
            .min_w_0()
            .debug_selector(|| "fix-of".into())
            .child(copy::text(
                "fix-of-text",
                fill(cx, "workflows.fixesOf", &[("{ids}", ids)]),
            ));
        for left in list(&of["leftOut"]) {
            let id = count(&left["id"]).to_string();
            block = block.child(
                line(
                    format!("fix-left-{id}"),
                    fill(
                        cx,
                        "workflows.fixesLeftComment",
                        &[("{id}", id), ("{reason}", literal(field(left, "reason")))],
                    ),
                )
                .text_color(ui::muted()),
            );
        }
        let button = |id: &'static str, key: &'static str| {
            ActionButton::new(id)
                .copyable()
                .small()
                .debug_selector(move || id.into())
                .label(text(cx, key))
        };
        let mut row =
            h_flex()
                .flex_wrap()
                .gap_2()
                .child(
                    button("fix-back", "workflows.fixesBack").on_click(cx.listener(
                        move |view, _, _, cx| {
                            view.open_run(review.clone(), cx);
                        },
                    )),
                );
        let offered = self
            .page
            .as_ref()
            .is_some_and(|p| p.service.local_review(&p.catalog).is_some());
        let Some((root, branch, base)) = s.result_review().filter(|_| offered) else {
            return Some(block.child(row));
        };
        let Some(goal) = &self.implementation.result else {
            let prefill = fill(cx, "workflows.fixesGoal", &[("{branch}", literal(branch))]);
            row = row.child(
                button("fix-result", "workflows.fixesResult")
                    .primary()
                    .on_click(cx.listener(move |view, _, window, cx| {
                        let goal = cx.new(|cx| {
                            gpui_kit::component::input::InputState::new(window, cx)
                                .default_value(prefill.clone())
                        });
                        cx.subscribe(&goal, |_, _, _: &InputEvent, cx| cx.notify())
                            .detach();
                        view.implementation.result = Some(goal);
                        cx.notify();
                    })),
            );
            return Some(block.child(row));
        };
        let about = |commit: String| {
            let values = [("{branch}", literal(branch)), ("{commit}", commit)];
            fill(cx, "workflows.fixesResultAbout", &values)
        };
        let about = copy::text("result-about", about(format!("{:.12}", literal(base))))
            .copies(copy::of(about(literal(base))));
        let ready = !self.sending
            && self.failure.is_none()
            && self.poll_error.is_none()
            && self.result_request(cx).is_some();
        let start = button("result-start", "workflows.start")
            .primary()
            .disabled(!ready)
            .on_click(cx.listener(|view, event: &ClickEvent, window, cx| {
                if event.click_count() <= 1
                    && view.failure.is_none()
                    && let Some(params) = view.result_request(cx)
                {
                    view.send(Some(Request::new("runs.create", params)), window, cx);
                }
            }));
        let cancel =
            button("result-cancel", "workflows.back").on_click(cx.listener(|view, _, _, cx| {
                view.implementation.result = None;
                cx.notify();
            }));
        let confirm = v_flex()
            .gap_1()
            .min_w_0()
            .p_2()
            .rounded_md()
            .bg(ui::well())
            .debug_selector(|| "result-review".into())
            .child(about)
            .child(
                div()
                    .min_w_0()
                    .child(copy::text("result-root", literal(root))),
            )
            .child(heading("result", cx, "workflows.goal"))
            .child(
                div()
                    .debug_selector(|| "result-goal".into())
                    .child(gpui_kit::component::input::Input::new(goal)),
            )
            .child(h_flex().flex_wrap().gap_2().child(start).child(cancel));
        Some(block.child(row).child(confirm))
    }

    /// The decisions the run is waiting for, kept in the footer or the dock.
    pub(in crate::features::workflows) fn implementation_bar(
        &self,
        s: &Snapshot,
        note: Note,
        said: &mut Vec<AnyElement>,
        cx: &Context<Self>,
    ) -> Option<Div> {
        let mut row = h_flex().flex_wrap().gap_2();
        let idle = !self.sending && self.failure.is_none() && self.poll_error.is_none();
        let send = |id: &'static str, label: String, method: &'static str| {
            let ready = idle && self.decision(method, cx).is_some();
            let shown = s.offer();
            let asked = s.question();
            ActionButton::new(id)
                .copyable()
                .small()
                .debug_selector(move || {
                    if ready {
                        id.into()
                    } else {
                        format!("{id}-disabled")
                    }
                })
                .label(label)
                .disabled(!ready)
                .on_click(cx.listener(move |view, event: &ClickEvent, window, cx| {
                    let current = view.page.as_ref().and_then(|p| p.detail.as_ref());
                    // Never decide something other than what this button showed.
                    if event.click_count() > 1
                        || current.is_none_or(|(s, _)| s.offer() != shown || s.question() != asked)
                    {
                        return;
                    }
                    if let Some(request) = view.decision(method, cx) {
                        view.send(Some(request), window, cx);
                    }
                }))
        };
        if let Some(ticket) = s.offer() {
            if self.pending.as_ref() == Some(&ticket) && self.poll_error.is_none() {
                let approvable = s.approvable().is_some() && self.implementation.diff_read(s);
                let approve = approvable.then(|| {
                    let commit = format!("{:.12}", field(&s.implementation["offer"], "commit"));
                    send(
                        "impl-approve",
                        fill(cx, "workflows.implApprove", &[("{commit}", commit)]),
                        "implementation.approve",
                    )
                    .when(note != Note::Open, |b| b.primary())
                });
                let back = match note {
                    Note::Closed => self
                        .note_opener(s, "workflows.implSendBack", cx)
                        .when(!approvable, |b| b.primary()),
                    _ => send(
                        "impl-send-back",
                        text(cx, "workflows.implSendBack"),
                        "implementation.send_back",
                    )
                    .when(note == Note::Open, |b| b.primary()),
                };
                // The note being written is the main action, and comes first.
                row = match (note, approve) {
                    (Note::Open, approve) => row.child(back).children(approve),
                    (_, approve) => row.children(approve).child(back),
                };
                row = row.child(
                    ActionButton::new("impl-back")
                        .copyable()
                        .small()
                        .label(text(cx, "workflows.back"))
                        .on_click(cx.listener(|view, _, _, cx| {
                            view.close_note();
                            view.queue_preview(None);
                            cx.notify();
                        })),
                );
            } else {
                let reading = self.implementation.diff.text.is_none();
                row = row.child(
                    ActionButton::new("impl-review-offer")
                        .copyable()
                        .small()
                        .primary()
                        .debug_selector(|| "impl-review-offer".into())
                        .label(text(cx, "workflows.implReviewOffer"))
                        .disabled(!idle || reading)
                        .on_click(cx.listener(move |view, _, _, cx| {
                            let current = view.page.as_ref().and_then(|p| p.detail.as_ref());
                            if current.and_then(|(s, _)| s.offer()).as_ref() == Some(&ticket) {
                                view.queue_preview(Some(ticket.clone()));
                                cx.notify();
                            }
                        })),
                );
            }
        }
        if let Some(question) = s.question() {
            // The whole reason is in the run; the footer keeps a bounded copy.
            // A session's dock scrolls all it says as one.
            said.push(
                div()
                    .id("impl-asked")
                    .when(note == Note::Inline, |d| {
                        d.max_h(rems(4.)).overflow_y_scroll()
                    })
                    .child(self.prose_or("impl-asked", 0, &question.reason, cx))
                    .into_any_element(),
            );
            row = row.child(
                send(
                    "impl-retry",
                    text(cx, "workflows.implRetry"),
                    "implementation.retry",
                )
                .primary(),
            );
        }
        (s.offer().is_some() || s.question().is_some()).then_some(row)
    }
}

fn implementation_branch(card: Div, s: &Snapshot, cx: &App) -> Div {
    let i = &s.implementation;
    let branch = literal(field(i, "branch"));
    let mut approvals = list(&i["approvals"]);
    let delivered = s.delivered();
    // An approval is recorded before the branch moves to it: `approved` names
    // the commit it was really moved to, also after a cancel.
    let at = field(i, "approved");
    if !at.is_empty() && approvals.last().is_some_and(|a| field(a, "commit") != at) {
        approvals = &approvals[..approvals.len() - 1];
    }
    // The branch exists only once something was approved and delivered.
    if branch.is_empty()
        || s.run.status != "completed" && approvals.is_empty() && delivered.is_none()
    {
        return card;
    }
    let commit = match (delivered, approvals.last()) {
        (Some(commit), _) => commit,
        (None, Some(approval)) => field(approval, "commit"),
        (None, None) => field(i, "approved"),
    };
    let command = format!("git log -p {branch}");
    let mut result = v_flex()
        .gap_1()
        .min_w_0()
        .p_2()
        .rounded_md()
        .bg(ui::surface())
        .debug_selector(|| "impl-result".into());
    result = result.child(match delivered {
        // Cancelled too late to stop the delivery.
        Some(commit) => line(
            "impl-delivered",
            fill(
                cx,
                "workflows.implDelivered",
                &[("{branch}", branch), ("{commit}", literal(commit))],
            ),
        )
        .text_color(ui::warning()),
        None => line(
            "impl-branch",
            fill(cx, "workflows.implBranch", &[("{branch}", branch)]),
        ),
    });
    if !commit.is_empty() {
        result = result.child(line(
            "impl-result-commit",
            format!(
                "{}: {}",
                text(cx, "workflows.implApprovedCommit"),
                literal(commit)
            ),
        ));
    }
    card.child(
        result
            .child(copy::text("impl-look", text(cx, "workflows.implLook")))
            .child(command_block(
                "impl-look-command".into(),
                command.clone(),
                cx,
            ))
            .child(
                h_flex().child(
                    ActionButton::new("impl-copy")
                        .copyable()
                        .small()
                        .debug_selector(|| "impl-copy".into())
                        .label(text(cx, "workflows.implCopy"))
                        .on_click(move |_, _, cx| {
                            cx.write_to_clipboard(ClipboardItem::new_string(command.clone()))
                        }),
                ),
            ),
    )
}

fn implementation_findings(
    mut card: Div,
    s: &Snapshot,
    reader: Option<&Reader>,
    cx: &Context<WorkflowsView>,
) -> Div {
    let Some(reviews) = s.implementation["reviews"]
        .as_object()
        .filter(|reviews| !reviews.is_empty())
    else {
        return card;
    };
    let title = heading("card", cx, "workflows.implFindings");
    card = card.child(title.debug_selector(|| "impl-findings".into()));
    for (reviewer, findings) in reviews {
        for (n, finding) in list(findings).iter().enumerate() {
            let heading = format!(
                "{} · {} · {}",
                literal(reviewer),
                literal(field(finding, "severity")),
                literal(field(finding, "where"))
            );
            let fix = text(cx, "workflows.fix");
            let (problem, mend) = (field(finding, "problem"), field(finding, "fix"));
            let marked = is_markdown("", problem) || is_markdown("", mend);
            let body = format!("{problem}\n\n{fix}: {mend}");
            let key = format!("impl-finding-{reviewer}-{n}");
            let place = ("impl-finding", format!("{reviewer}-{n}"));
            let document = reader
                .filter(|_| marked)
                .and_then(|r| r.show(place, "finding.md", &body, Look::Prose, cx));
            card = card.child(match document {
                Some(document) => v_flex()
                    .min_w_0()
                    .child(copy::text(format!("{key}-title"), heading))
                    .child(document),
                None => {
                    let said = format!("{heading}\n{}\n{fix}: {}", literal(problem), literal(mend));
                    let words = copy::text(format!("{key}-text"), said.clone());
                    copy::hover(key, div().min_w_0().child(words), copy::of(said), cx)
                }
            });
        }
    }
    let clean = s.clean_reviewers();
    if !clean.is_empty() {
        let names = clean
            .into_iter()
            .map(literal)
            .collect::<Vec<_>>()
            .join(", ");
        card = card.child(line(
            "impl-no-findings",
            format!("{names}: {}", text(cx, "workflows.noFindings")),
        ));
    }
    card
}

#[cfg(test)]
mod tests {
    use super::stage;

    #[gpui_kit::test]
    fn a_building_run_says_it_waits_for_the_measurement(cx: &mut gpui_kit::TestAppContext) {
        cx.update(|cx| {
            gpui_kit::init(cx);
            assert_eq!(stage(cx, "measure"), "Waiting while the change is measured");
        });
    }
}

#[cfg(test)]
mod stage_label_tests {
    #[gpui_kit::test]
    fn a_stage_keeps_its_label(cx: &mut gpui_kit::TestAppContext) {
        cx.update(gpui_kit::init);
        cx.update(|cx| {
            for (sent, shown) in [
                ("work", "Agents are working on tasks"),
                ("measure", "Waiting while the change is measured"),
                ("", "Unknown"),
                ("warp\u{202e}", "warp\u{fffd}"),
            ] {
                assert_eq!(super::stage(cx, sent), shown, "{sent}");
            }
        });
    }
}
