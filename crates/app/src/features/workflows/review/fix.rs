//! Fix rounds in a Local review: the form that starts one, and what the
//! service says about each. Nothing here claims more than that.
use super::super::session::{Choice, Look, Reader, choice_card, choose_all, code, dragged};
use super::*;
use crate::features::workflows::implementation::{
    CheckPlace, check_place_field, commands_field, commands_missing, textarea,
};
use gentle_core::workflows::fix::{fix_counts, fix_params, with_check_host};

pub(in crate::features::workflows) struct FixForm {
    pub checks: Entity<TextareaState>,
    pub setup: Entity<TextareaState>,
    pub place: CheckPlace,
    /// Comments the user took out; every other fixable one goes.
    excluded: BTreeSet<u64>,
}

/// A comment's fix state in plain words.
fn state_label(cx: &App, state: &str) -> String {
    let key = match state {
        "open" => "workflows.fixesStateOpen",
        "addressed_by_agents" => "workflows.fixesStateAddressed",
        "not_addressed" => "workflows.fixesStateNot",
        "not_delivered" => "workflows.fixesStateUndelivered",
        "changed" => "workflows.fixesStateChanged",
        other => return literal(other),
    };
    text(cx, key)
}

fn link(cx: &Cx, id: String, key: &'static str, run: &str) -> ActionButton {
    let run = run.to_owned();
    button(cx, id, text(cx, key), move |v, _, cx| {
        v.open_run(run.clone(), cx)
    })
}

/// The review's fix rounds, under its header.
pub(super) fn rounds(s: &Snapshot, cx: &Cx) -> Option<Div> {
    let rounds = list(&s.fixes);
    if rounds.is_empty() {
        return None;
    }
    let mut block = v_flex()
        .gap_2()
        .min_w_0()
        .debug_selector(|| "local-fixes".into());
    for (i, round) in rounds.iter().enumerate() {
        let status = match field(round, "status") {
            "open" => text(cx, "workflows.fixesRunning"),
            "completed" => text(cx, "workflows.fixesFinished"),
            "cancelled" => text(cx, "workflows.fixesCancelled"),
            other => literal(other),
        };
        let title = text(cx, "workflows.fixesRound")
            .replace("{n}", &(i + 1).to_string())
            .replace("{status}", &status);
        let mut card = v_flex()
            .gap_1()
            .min_w_0()
            .p_2()
            .rounded_md()
            .bg(ui::well())
            .debug_selector(move || format!("fix-round-{i}"))
            .child(
                div()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(copy::text(format!("fix-title-{i}"), title)),
            );
        if !field(round, "commit").is_empty() {
            let at = |commit: String| {
                text(cx, "workflows.fixesDelivered")
                    .replace("{branch}", &line(round, "branch"))
                    .replace("{commit}", &commit)
            };
            let delivered = copy::text(
                format!("fix-delivered-text-{i}"),
                at(format!("{:.12}", line(round, "commit"))),
            )
            .copies(copy::of(at(line(round, "commit"))));
            card = card.child(
                div()
                    .min_w_0()
                    .debug_selector(move || format!("fix-delivered-{i}"))
                    .child(delivered),
            );
        }
        let counts = fix_counts(round)
            .into_iter()
            .map(|(state, n)| format!("{}: {n}", state_label(cx, &state)))
            .collect::<Vec<_>>();
        if !counts.is_empty() {
            card = card.child(
                div()
                    .min_w_0()
                    .debug_selector(move || format!("fix-counts-{i}"))
                    .child(copy::text(
                        format!("fix-counts-text-{i}"),
                        counts.join(" · "),
                    )),
            );
        }
        let left = list(&round["leftOut"]).len();
        if left > 0 {
            let said = text(cx, "workflows.fixesLeftOut").replace("{n}", &left.to_string());
            let said = copy::text(format!("fix-left-out-{i}"), said);
            card = card.child(div().text_color(ui::muted()).child(said));
        }
        let run = field(round, "run");
        if !run.is_empty() {
            card = card.child(h_flex().child(link(
                cx,
                format!("fix-link-{i}"),
                "workflows.fixesLink",
                run,
            )));
        }
        block = block.child(card);
    }
    Some(block)
}

/// What the latest round that took a comment says about it.
pub(super) fn comment_line(
    s: &Snapshot,
    c: &Value,
    reader: Option<&Reader>,
    cx: &Cx,
) -> Option<Div> {
    let (round, fix) = s.comment_fix(&c["id"])?;
    let id = c["id"].clone();
    let state = field(fix, "state");
    let color = match state {
        "not_addressed" | "not_delivered" | "changed" => ui::warning(),
        "open" => ui::info(),
        _ => ui::fg(),
    };
    let row = |part: &str, content: String| {
        let selector = format!("fix-{part}-{id}");
        let words = copy::text(format!("{selector}-text"), content);
        div().min_w_0().debug_selector(|| selector).child(words)
    };
    let mut lines = v_flex()
        .gap_1()
        .min_w_0()
        .child(row("state", state_label(cx, state)).text_color(color));
    if fix["fileChanged"] == false {
        lines = lines.child(row("unchanged", text(cx, "workflows.fixesUnchanged")));
    }
    let reason = field(fix, "text");
    if matches!(state, "not_addressed" | "not_delivered") && !reason.is_empty() {
        let place = ("fix-reason", id.to_string());
        let document = reader.and_then(|r| r.show(place, "", reason, Look::Prose, cx));
        lines = lines.child(match document {
            Some(document) => div().min_w_0().child(document),
            None => row("reason", literal(reason)).text_color(ui::muted()),
        });
    }
    if let (Some(now), Some(then)) = (c["revision"].as_u64(), fix["revision"].as_u64())
        && now != then
        // The state itself already says so.
        && state != "changed"
    {
        lines = lines.child(row("earlier", text(cx, "workflows.fixesEarlier")));
    }
    let run = field(round, "run");
    if !run.is_empty() {
        lines = lines.child(h_flex().child(link(
            cx,
            format!("fix-run-{id}"),
            "workflows.fixesLink",
            run,
        )));
    }
    Some(lines)
}

impl WorkflowsView {
    /// `implementation.create` for the form, while it can be accepted.
    fn fix_request(&self, cx: &App) -> Option<Value> {
        let page = self.page.as_ref()?;
        let (s, _) = page.detail.as_ref()?;
        let form = self.pr.fix.as_ref()?;
        if !page.service.fixes
            || !s.can_fix()
            || self.selected.as_ref() != Some(&s.id)
            || self.pr.key.0 != s.id
        {
            return None;
        }
        let chosen: Vec<u64> = comments(&self.pr.rows, false)
            .into_iter()
            .filter(|c| s.withheld(c).is_none())
            .filter_map(|c| c["id"].as_u64())
            .filter(|id| !form.excluded.contains(id))
            .collect();
        let template = page.service.imported(&page.catalog);
        let params = fix_params(
            &s.id,
            &chosen,
            &form.checks.read(cx).value(),
            &form.setup.read(cx).value(),
            template.map(|r| (r.slug.as_str(), r.version)),
        )?;
        let host = form.place.chosen(page.service.check_host, cx);
        with_check_host(params, host.as_deref())
    }

    /// "Fix with agents", or why there is no new round to start.
    pub(super) fn fix_panel(&self, s: &Snapshot, cx: &Cx) -> Option<Div> {
        let page = self.page.as_ref()?;
        if !page.service.fixes {
            return None;
        }
        if let Some(run) = s.open_fix() {
            return Some(
                v_flex()
                    .gap_1()
                    .min_w_0()
                    .debug_selector(|| "fix-still-open".into())
                    .child(copy::text(
                        "fix-still-open-text",
                        text(cx, "workflows.fixesStillOpen"),
                    ))
                    .child(h_flex().child(link(
                        cx,
                        "fix-link-open".into(),
                        "workflows.fixesLink",
                        run,
                    ))),
            );
        }
        let rows = comments(&self.pr.rows, false);
        if !s.can_fix() || rows.is_empty() {
            return None;
        }
        let Some(form) = &self.pr.fix else {
            return Some(h_flex().child(button(
                cx,
                "fix-open",
                text(cx, "workflows.fixesOpen"),
                |v, w, cx| {
                    let (checks, setup) = (textarea(2, w, cx), textarea(1, w, cx));
                    let detail = v.page.as_ref().and_then(|page| page.detail.as_ref());
                    let at = detail.and_then(|(s, _)| s.run.repository.as_ref());
                    let at = at.map(|repo| repo.root.clone()).unwrap_or_default();
                    v.write_checks(&at, &checks, &setup, w, cx);
                    v.pr.fix = Some(FixForm {
                        checks,
                        setup,
                        place: CheckPlace::new(w, cx),
                        excluded: BTreeSet::new(),
                    });
                },
            )));
        };
        let session = self.session.is_some();
        let fixable: Vec<u64> = rows
            .iter()
            .filter(|c| s.withheld(c).is_none())
            .filter_map(|c| c["id"].as_u64())
            .collect();
        let chosen = fixable
            .iter()
            .filter(|id| !form.excluded.contains(id))
            .count();
        // A fix round takes at most 512 comments.
        let every = (session && (1..=512).contains(&fixable.len())).then(|| {
            let ids = fixable.clone();
            let all = chosen == ids.len();
            choose_all(
                all,
                move |view, _, _| {
                    if let Some(form) = view.pr.fix.as_mut().filter(|_| !view.sending) {
                        form.excluded = if all {
                            ids.iter().copied().collect()
                        } else {
                            Default::default()
                        };
                    }
                },
                cx,
            )
        });
        let heading = copy::label("fix-choose", text(cx, "workflows.fixesChoose"));
        let mut card = ui::card()
            .gap_2()
            .p_3()
            .min_w_0()
            .debug_selector(|| "fix-form".into())
            .child(match every {
                Some(all) => h_flex()
                    .gap_3()
                    .child(div().flex_1().min_w_0().child(heading))
                    .child(all),
                None => heading,
            });
        if session {
            for comment in rows {
                card = card.children(self.fix_choice(s, comment, &form.excluded, cx));
            }
        } else {
            for comment in rows {
                let Some(id) = comment["id"].as_u64() else {
                    continue;
                };
                let title = format!(
                    "#{id} · {} · {}",
                    line(comment, "severity"),
                    line(comment, "title")
                );
                if let Some(why) = s.withheld(comment) {
                    let reason =
                        text(cx, "workflows.fixesBlocked").replace("{reason}", &literal(why));
                    let whole = copy::of(format!("{title}\n{reason}"));
                    let words = |part: &str, shown: String| {
                        copy::text(format!("fix-blocked-{part}-{id}"), shown)
                            .all(Some(whole.clone()))
                    };
                    card = card.child(
                        v_flex()
                            .min_w_0()
                            .px_3()
                            .text_color(ui::muted())
                            .debug_selector(move || format!("fix-blocked-{id}"))
                            .child(words("title", title))
                            .child(words("why", reason)),
                    );
                    continue;
                }
                let selected = !form.excluded.contains(&id);
                let row = ui::option_row(("fix-comment", id as usize), selected)
                    .debug_selector(move || format!("fix-comment-{id}"))
                    .aria_label(title.clone())
                    .child(
                        div()
                            .flex_none()
                            .when(selected, |mark| {
                                mark.debug_selector(move || format!("fix-selected-{id}"))
                            })
                            .child(ui::checkbox_box(selected)),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .child(copy::text(format!("fix-row-{id}"), title).pressed()),
                    )
                    .on_click(cx.listener(move |v, event: &ClickEvent, _, cx| {
                        if event.click_count() <= 1 && !dragged(event) {
                            v.tick_comment(id);
                            cx.notify();
                        }
                    }))
                    .test_support();
                card = card.child(row);
            }
        }
        if fixable.is_empty() {
            let said = copy::text("fix-nothing", text(cx, "workflows.fixesNothing"));
            card = card.child(div().text_color(ui::warning()).child(said));
        }
        if let Some(template) = page.service.imported(&page.catalog) {
            let name = format!("{} · #{}", literal(&template.slug), template.version);
            card = card.child(
                div()
                    .debug_selector(|| "fix-template".into())
                    .text_color(ui::muted())
                    .child(copy::text(
                        "fix-template-text",
                        text(cx, "workflows.fixesTemplate").replace("{name}", &name),
                    )),
            );
        }
        card = card
            .child(
                div()
                    .text_color(ui::muted())
                    .child(copy::text("fix-about", text(cx, "workflows.fixesAbout"))),
            )
            .child(
                div()
                    .debug_selector(|| "fix-access".into())
                    .text_color(ui::warning())
                    .child(copy::text(
                        "fix-access-text",
                        text(cx, "workflows.implAccess"),
                    )),
            )
            .child(div().text_color(ui::warning()).child(copy::text(
                "fix-secrets",
                text(cx, "workflows.fixesSecrets"),
            )))
            .child(commands_field(
                "fix-checks",
                "workflows.implChecks",
                &form.checks,
                cx,
            ))
            .when(commands_missing(&form.checks, &form.setup, cx), |card| {
                card.child(div().text_color(ui::warning()).child(copy::text(
                    "fix-need-check",
                    text(cx, "workflows.implNeedCheck"),
                )))
            })
            .child(commands_field(
                "fix-setup",
                "workflows.implSetup",
                &form.setup,
                cx,
            ));
        if page.service.check_host {
            card = card.child(check_place_field(
                "fix",
                &form.place,
                self.host.name(cx),
                |v| v.pr.fix.as_mut().map(|f| &mut f.place),
                cx,
            ));
        }
        // The failure of this request, where it was asked for.
        if let Some((request, error)) = &self.failure
            && request.method == "implementation.create"
            && request.params["review"] == s.id.as_str()
        {
            let said = view::message(error, cx);
            let block = div()
                .debug_selector(|| "fix-error".into())
                .text_color(ui::danger())
                .child(copy::text("fix-error-text", said.clone()));
            card = card.child(copy::hover("fix-error", block, copy::of(said), cx));
        }
        // A session disables deciding while its service does not answer.
        let ready = !self.sending
            && self.failure.is_none()
            && !(self.session.is_some() && self.poll_error.is_some())
            && self.fix_request(cx).is_some();
        // A session's button names how many comments it fixes.
        let label = if session {
            let key = match chosen {
                0 => "workflows.session.fixNone",
                1 => "workflows.session.fixOne",
                _ => "workflows.session.fixMany",
            };
            text(cx, key).replace("{n}", &chosen.to_string())
        } else {
            text(cx, "workflows.fixesStart")
        };
        let none = (session && chosen == 0 && !fixable.is_empty()).then(|| {
            div()
                .debug_selector(|| "session-fix-reason".into())
                .text_color(ui::muted())
                .child(copy::text(
                    "session-fix-reason-text",
                    text(cx, "workflows.session.pickComment"),
                ))
        });
        let start = button(cx, "fix-start", label, |v, w, cx| {
            if v.failure.is_none()
                && let Some(params) = v.fix_request(cx)
            {
                v.send(Some(Request::new("implementation.create", params)), w, cx);
            }
        })
        .primary()
        .disabled(!ready)
        .debug_selector(move || {
            if ready {
                "fix-start"
            } else {
                "fix-start-disabled"
            }
            .into()
        });
        Some(
            card.children(none)
                .child(h_flex().flex_wrap().gap_2().child(start).child(button(
                    cx,
                    "fix-close",
                    text(cx, "workflows.back"),
                    |v, _, _| v.pr.fix = None,
                ))),
        )
    }

    fn tick_comment(&mut self, id: u64) {
        if !self.sending
            && self.selected.as_ref() == Some(&self.pr.key.0)
            && let Some(form) = &mut self.pr.fix
            && !form.excluded.remove(&id)
        {
            form.excluded.insert(id);
        }
    }

    /// One draft comment as a session's card.
    fn fix_choice(
        &self,
        s: &Snapshot,
        comment: &Value,
        excluded: &BTreeSet<u64>,
        cx: &Cx,
    ) -> Option<Div> {
        let id = comment["id"].as_u64()?;
        let blocked = s.withheld(comment);
        let mut choice = Choice::new(
            format!("fix-comment-{id}"),
            format!("fix-selected-{id}"),
            format!("#{id} {}", line(comment, "title")),
            blocked.is_none() && !excluded.contains(&id),
        );
        choice.blocked = blocked
            .map(|why| text(cx, "workflows.fixesBlocked").replace("{reason}", &literal(why)));
        let severity = field(comment, "severity");
        choice.value = (!severity.is_empty()).then(|| {
            let color = match severity {
                "blocking" => ui::danger(),
                "major" => ui::warning(),
                _ => ui::muted(),
            };
            let said = text(cx, "workflows.session.severity");
            (literal(severity), said, color)
        });
        let place = &comment["placement"];
        let file = field(place, "file");
        if !file.is_empty() {
            let at = place["line"]
                .as_u64()
                .map_or_else(|| file.to_owned(), |line| format!("{file}:{line}"));
            let label = text(cx, "workflows.session.where");
            choice.written.push(format!("{label}: {}", literal(&at)));
            let at = code(&format!("fix-where-{id}"), [at.as_str()]);
            choice.facts.push((label, at.into_any_element()));
        }
        let reviewers = list(&comment["roles"])
            .iter()
            .filter_map(Value::as_str)
            .map(|k| role_label(&s.run.template.roles, k))
            .collect::<Vec<_>>()
            .join(", ");
        choice.fact(text(cx, "workflows.session.reviewers"), &reviewers);
        let body = field(comment, "body");
        if !body.is_empty() {
            choice.written.push(literal(body));
            let fold = self.detail_fold(
                format!("comment:{id}"),
                text(cx, "workflows.session.comment"),
                || {
                    let said = self.prose_or("fix-comment", id, body, cx);
                    v_flex().min_w_0().child(said)
                },
                cx,
            );
            choice.extra.push(fold.into_any_element());
        }
        Some(choice_card(
            choice,
            move |view, _, _| view.tick_comment(id),
            cx,
        ))
    }
}
