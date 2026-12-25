//! Fix rounds in a Local review: the form that starts one, and what the
//! service says about each. Nothing here claims more than that.
use super::super::session::{Look, Reader};
use super::choose::pick_box;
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
            .child(div().font_weight(FontWeight::SEMIBOLD).child(title));
        if !field(round, "commit").is_empty() {
            let delivered = text(cx, "workflows.fixesDelivered")
                .replace("{branch}", &line(round, "branch"))
                .replace("{commit}", &format!("{:.12}", line(round, "commit")));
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
                    .child(counts.join(" · ")),
            );
        }
        let left = list(&round["leftOut"]).len();
        if left > 0 {
            card = card.child(
                div()
                    .text_color(ui::muted())
                    .child(text(cx, "workflows.fixesLeftOut").replace("{n}", &left.to_string())),
            );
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
        div().min_w_0().debug_selector(|| selector).child(content)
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
                    .child(text(cx, "workflows.fixesStillOpen"))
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
                    v.pr.fix = Some(FixForm {
                        checks: textarea(2, w, cx),
                        setup: textarea(1, w, cx),
                        place: CheckPlace::new(w, cx),
                        excluded: BTreeSet::new(),
                    });
                },
            )));
        };
        let mut card = ui::card()
            .gap_2()
            .p_3()
            .min_w_0()
            .debug_selector(|| "fix-form".into())
            .child(ui::section_label(text(cx, "workflows.fixesChoose")));
        let mut fixable = false;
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
                let reason = text(cx, "workflows.fixesBlocked").replace("{reason}", &literal(why));
                card = card.child(
                    v_flex()
                        .min_w_0()
                        .px_3()
                        .text_color(ui::muted())
                        .debug_selector(move || format!("fix-blocked-{id}"))
                        .child(title)
                        .child(reason),
                );
                continue;
            }
            fixable = true;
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
                        .child(pick_box(selected)),
                )
                .child(div().flex_1().min_w_0().child(title))
                .on_click(cx.listener(move |v, event: &ClickEvent, _, cx| {
                    if event.click_count() <= 1
                        && !v.sending
                        && v.selected.as_ref() == Some(&v.pr.key.0)
                        && let Some(form) = &mut v.pr.fix
                    {
                        if !form.excluded.remove(&id) {
                            form.excluded.insert(id);
                        }
                        cx.notify();
                    }
                }))
                .test_support();
            card = card.child(row);
        }
        if !fixable {
            card = card.child(
                div()
                    .text_color(ui::warning())
                    .child(text(cx, "workflows.fixesNothing")),
            );
        }
        if let Some(template) = page.service.imported(&page.catalog) {
            let name = format!("{} · #{}", literal(&template.slug), template.version);
            card = card.child(
                div()
                    .debug_selector(|| "fix-template".into())
                    .text_color(ui::muted())
                    .child(text(cx, "workflows.fixesTemplate").replace("{name}", &name)),
            );
        }
        card = card
            .child(
                div()
                    .text_color(ui::muted())
                    .child(text(cx, "workflows.fixesAbout")),
            )
            .child(
                div()
                    .debug_selector(|| "fix-access".into())
                    .text_color(ui::warning())
                    .child(text(cx, "workflows.implAccess")),
            )
            .child(
                div()
                    .text_color(ui::warning())
                    .child(text(cx, "workflows.fixesSecrets")),
            )
            .child(commands_field(
                "fix-checks",
                "workflows.implChecks",
                &form.checks,
                cx,
            ))
            .when(commands_missing(&form.checks, &form.setup, cx), |card| {
                card.child(
                    div()
                        .text_color(ui::warning())
                        .child(text(cx, "workflows.implNeedCheck")),
                )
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
                |v| v.pr.fix.as_mut().map(|f| &mut f.place),
                cx,
            ));
        }
        // The failure of this request, where it was asked for.
        if let Some((request, error)) = &self.failure
            && request.method == "implementation.create"
            && request.params["review"] == s.id.as_str()
        {
            card = card.child(
                div()
                    .debug_selector(|| "fix-error".into())
                    .text_color(ui::danger())
                    .child(view::message(error, cx)),
            );
        }
        // A session disables deciding while its service does not answer.
        let ready = !self.sending
            && self.failure.is_none()
            && !(self.session.is_some() && self.poll_error.is_some())
            && self.fix_request(cx).is_some();
        let start = button(
            cx,
            "fix-start",
            text(cx, "workflows.fixesStart"),
            |v, w, cx| {
                if v.failure.is_none()
                    && let Some(params) = v.fix_request(cx)
                {
                    v.send(Some(Request::new("implementation.create", params)), w, cx);
                }
            },
        )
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
            card.child(h_flex().flex_wrap().gap_2().child(start).child(button(
                cx,
                "fix-close",
                text(cx, "workflows.back"),
                |v, _, _| v.pr.fix = None,
            ))),
        )
    }
}
