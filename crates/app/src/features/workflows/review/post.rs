use super::*;

const EVENTS: [(&str, &str); 3] = [
    ("COMMENT", "workflows.comment"),
    ("APPROVE", "workflows.approve"),
    ("REQUEST_CHANGES", "workflows.rework"),
];

impl WorkflowsView {
    pub(in crate::features::workflows) fn drop_post(&mut self) {
        self.pr.invalidate();
        self.queue_preview(None);
    }
    fn preview_post(&mut self, cx: &mut Cx) {
        self.drop_post();
        let event = self.pr.event;
        let summary = self.pr.value("summary", cx);
        self.pr.summary = summary.clone();
        self.pr.query(
            cx,
            0,
            move |target, id| {
                call_on(
                    &target,
                    "review.payload",
                    json!({"id":id,"event":event,"summary":summary}),
                )
            },
            |v, data, _| {
                if let Some((s, _)) = v.page.as_ref().and_then(|p| p.detail.as_ref())
                    && let Some(ticket) = s.post_ticket(&data, v.pr.event)
                {
                    v.queue_preview(Some(ticket));
                    v.pr.payload = data;
                }
            },
        );
    }
    pub(in crate::features::workflows) fn post_request(&self, cx: &App) -> Option<Request> {
        let s = &self.page.as_ref()?.detail.as_ref()?.0;
        let t = s.post_ticket(&self.pr.payload, self.pr.event)?;
        if self.poll_error.is_some()
            || self.selected.as_ref() != Some(&t.id)
            || self.pending.as_ref() != Some(&t)
            || self.pr.confirmed.as_ref() != Some(&t)
            || self.pr.value("summary", cx) != self.pr.summary
        {
            return None;
        }
        Some(Request::new(
            "review.post",
            json!({"id":t.id,"seq":t.seq,"event":self.pr.event,"summary":self.pr.summary,"hash":t.hash}),
        ))
    }
    /// What the review says of the pull request: one of these comes first.
    fn verdicts(&self, s: &Snapshot, cx: &Cx) -> Div {
        let own = s.pull_request["ownPullRequest"] != false;
        let mut row = h_flex().gap_2().flex_wrap();
        for (event, key) in EVENTS {
            if own && event != "COMMENT" {
                continue;
            }
            row = row.child(
                button(cx, event, text(cx, key), move |v, _, _| {
                    v.drop_post();
                    v.pr.event = event;
                })
                .selected(self.pr.event == event),
            );
        }
        row
    }
    pub(super) fn post_form(&self, s: &Snapshot, cx: &Cx) -> Div {
        let own = s.pull_request["ownPullRequest"] != false;
        let mut d = v_flex()
            .gap_2()
            .min_w_0()
            .child(copy::label(
                "pr-post-heading",
                text(cx, "workflows.postHeading"),
            ))
            // A session's dock has them, beside what they lead to.
            .when(self.session.is_none(), |d| d.child(self.verdicts(s, cx)))
            .when(own, |d| {
                d.child(copy::text("pr-own", text(cx, "workflows.own")))
            })
            .child(self.pr.entry("summary", text(cx, "workflows.summary")));
        let p = &self.pr.payload;
        if let Some(t) = s.post_ticket(p, self.pr.event) {
            let formatted = self.reader().is_some() && !self.exact_body;
            let body = line(p, "body");
            let target = format!(
                "@{} → {} #{} · {}",
                line(p, "viewer"),
                line(&p["target"], "repo"),
                p["target"]["number"],
                line(p, "event")
            );
            let words = copy::text("pr-exact-body", body.clone());
            let body = copy::hover("pr-exact-block", div().child(words), copy::of(body), cx);
            let mut preview = v_flex()
                .relative()
                .min_w_0()
                .gap_2()
                .p_2()
                .bg(ui::well())
                .debug_selector(|| "pr-payload".into())
                .when(self.review.as_ref() == Some(&t), |d| {
                    d.child(self.reveal(Some(t), cx))
                })
                .child(
                    div()
                        .debug_selector(|| "pr-target".into())
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(copy::text("pr-target-text", target)),
                )
                .children(self.reader().map(|_| self.body_switch(cx)))
                .child(copy::text(
                    "pr-exact",
                    text(
                        cx,
                        match formatted {
                            true => "workflows.read.exactNote",
                            false => "workflows.exact",
                        },
                    ),
                ));
            if formatted {
                return d.child(self.post_formatted(preview, p, cx));
            }
            preview = preview.child(body);
            for (i, c) in list(&p["comments"]).iter().enumerate() {
                let at = format!(
                    "#{} · {}:{} · {}",
                    p["inline"][i]["id"],
                    line(c, "path"),
                    place(c),
                    line(c, "side")
                );
                let said = line(c, "body");
                let id = format!("pr-inline-{i}");
                let words = copy::text(format!("{id}-body"), said.clone());
                preview = preview
                    .child(copy::text(format!("{id}-at"), at))
                    .child(copy::hover(id, div().child(words), copy::of(said), cx));
            }
            for (key, label) in [
                ("inBody", "workflows.inBody"),
                ("excluded", "workflows.excluded"),
            ] {
                for (n, c) in list(&p[key]).iter().enumerate() {
                    let said = format!(
                        "{} #{} · {} {}",
                        text(cx, label),
                        c["id"],
                        line(c, "path"),
                        line(c, "reason")
                    );
                    preview = preview.child(copy::text(format!("pr-{key}-{n}"), said));
                }
            }
            d = d.child(preview);
        }
        d
    }
    /// What will be posted as GitHub shows it: the review's text, then each
    /// comment under its place, and which ones stay out.
    fn post_formatted(&self, mut preview: Div, p: &Value, cx: &Cx) -> Div {
        // The mark the service finds its review by, which GitHub hides.
        let body = field(p, "body");
        let body = match body.trim_start().starts_with("<!--") {
            true => body.split_once("-->").map_or("", |(_, rest)| rest),
            false => body,
        };
        if !body.trim().is_empty() {
            preview = preview.child(self.prose_or("pr-post-body", 0, body.trim(), cx));
        }
        for (i, c) in list(&p["comments"]).iter().enumerate() {
            let at = c["line"].as_u64().unwrap_or_default();
            let at = match c["start_line"].as_u64().filter(|start| *start != at) {
                Some(start) => format!("{}:{start}–{at}", line(c, "path")),
                None => format!("{}:{at}", line(c, "path")),
            };
            preview = preview.child(
                v_flex()
                    .gap_1()
                    .min_w_0()
                    .debug_selector(move || format!("pr-post-{i}"))
                    .child(
                        div()
                            .font_family(ui::mono())
                            .text_size(ui::code_rems(12.))
                            .child(copy::text(format!("pr-post-at-{i}"), at)),
                    )
                    .child(self.prose_or("pr-post", i, field(c, "body"), cx)),
            );
        }
        for (key, label) in [
            ("inBody", "workflows.inBody"),
            ("excluded", "workflows.read.staysOut"),
        ] {
            let ids: Vec<_> = list(&p[key])
                .iter()
                .map(|c| format!("#{}", c["id"]))
                .collect();
            if !ids.is_empty() {
                let said = format!("{}: {}", text(cx, label), ids.join(", "));
                let said = copy::text(format!("pr-post-{key}"), said);
                preview = preview.child(div().text_xs().text_color(ui::muted()).child(said));
            }
        }
        preview
    }
    pub(super) fn post_bar(
        &self,
        s: &Snapshot,
        said: &mut Vec<AnyElement>,
        cx: &Cx,
    ) -> Option<Div> {
        let mut row = h_flex().gap_2().flex_wrap();
        if self.pr.editing.is_some() {
            return None;
        }
        // A Local review is never posted.
        if s.local() {
            return Some(self.gate_buttons(s, row, cx));
        }
        let p = &self.pr.payload;
        if let Some(t) = s
            .post_ticket(p, self.pr.event)
            .filter(|t| self.poll_error.is_none() && self.pending.as_ref() == Some(t))
        {
            let armed = self.pr.confirmed.as_ref() == Some(&t);
            let n = list(&p["comments"]).len() + list(&p["inBody"]).len();
            let count = text(
                cx,
                if n == 1 {
                    "workflows.prOneComment"
                } else {
                    "workflows.prCount"
                },
            )
            .replace("{n}", &n.to_string());
            let event = EVENTS
                .iter()
                .find(|(event, _)| *event == self.pr.event)
                .map(|(_, key)| text(cx, key))
                .unwrap_or_default();
            let destination = text(cx, "workflows.postDestination")
                .replace("{count}", &count)
                .replace("{event}", &event)
                .replace("{repo}", &line(&p["target"], "repo"))
                .replace("{number}", &p["target"]["number"].to_string());
            said.push(
                div()
                    .debug_selector(|| "pr-destination".into())
                    .child(copy::text("pr-destination-text", destination))
                    .into_any_element(),
            );
            row = row
                .child(
                    button(
                        cx,
                        "review.post",
                        text(
                            cx,
                            if armed {
                                "workflows.confirmReview"
                            } else {
                                "workflows.post"
                            },
                        ),
                        move |v, w, cx| {
                            if v.pending.as_ref() != Some(&t) {
                                return;
                            }
                            if armed {
                                if let Some(req) = v.post_request(cx) {
                                    v.send(Some(req), w, cx);
                                }
                            } else {
                                v.pr.confirmed = Some(t.clone());
                            }
                        },
                    )
                    .primary(),
                )
                .child(button(
                    cx,
                    "pr-back",
                    text(cx, "workflows.back"),
                    |v, _, _| v.drop_post(),
                ));
        } else if let Some(ticket) = s.post_ticket(p, self.pr.event) {
            let required = text(cx, "workflows.previewRequired");
            said.push(copy::text("pr-preview-required", required).into_any_element());
            row = row
                .child(
                    ActionButton::new("pr-post-disabled")
                        .copyable()
                        .debug_selector(|| "pr-post-disabled".into())
                        .small()
                        .label(text(cx, "workflows.post"))
                        .disabled(true),
                )
                .child(
                    button(
                        cx,
                        "pr-show-preview",
                        text(cx, "workflows.showPreview"),
                        move |v, _, _| {
                            if v.page
                                .as_ref()
                                .and_then(|p| {
                                    p.detail.as_ref()?.0.post_ticket(&v.pr.payload, v.pr.event)
                                })
                                .as_ref()
                                == Some(&ticket)
                            {
                                v.queue_preview(Some(ticket.clone()));
                            }
                        },
                    )
                    .disabled(self.poll_error.is_some()),
                );
        } else {
            if self.session.is_some() {
                row = row.child(self.verdicts(s, cx));
            } else if self.pr.event.is_empty() {
                let own = s.pull_request["ownPullRequest"] != false;
                said.push(
                    div()
                        .debug_selector(|| "pr-event-hint".into())
                        .text_color(ui::muted())
                        .child(copy::text(
                            "pr-event-hint-text",
                            text(
                                cx,
                                if own {
                                    "workflows.chooseComment"
                                } else {
                                    "workflows.chooseEvent"
                                },
                            ),
                        ))
                        .into_any_element(),
                );
            }
            row = row.child(
                button(
                    cx,
                    "review.payload",
                    text(cx, "workflows.previewReview"),
                    |v, _, cx| v.preview_post(cx),
                )
                .disabled(self.pr.event.is_empty())
                .primary(),
            );
            row = self.gate_buttons(s, row, cx);
        }
        Some(row)
    }
    /// Choose more reviewers, or finish.
    fn gate_buttons(&self, s: &Snapshot, mut row: Div, cx: &Cx) -> Div {
        let args = json!({"id":s.id,"seq":s.seq});
        let finishing = self
            .confirm
            .as_ref()
            .is_some_and(|(seq, key)| *seq == s.seq && key == "review.finish");
        let finish = match (s.local(), finishing) {
            (false, false) => "workflows.finish",
            (false, true) => "workflows.confirmFinish",
            (true, false) => "workflows.localFinish",
            (true, true) => "workflows.localConfirmFinish",
        };
        for (id, label) in [
            ("review.choose", "workflows.more"),
            ("review.finish", finish),
        ] {
            let args = args.clone();
            let gate = button(cx, id, text(cx, label), move |v, w, cx| {
                if id == "review.finish" && !finishing {
                    v.confirm = Some((v.pr.key.1, id.into()));
                } else {
                    v.send(Some(Request::new(id, args.clone())), w, cx);
                }
            });
            // Finishing is the main action of a session's Local review.
            let gate = if id == "review.finish" && s.local() && self.session.is_some() {
                gate.primary()
            } else {
                gate
            };
            // A click is ignored while the service does not answer: say so.
            row = row.child(if self.poll_error.is_some() {
                gate.debug_selector(move || format!("{id}-disabled"))
                    .disabled(true)
            } else {
                gate
            });
        }
        row
    }
    pub(super) fn post_status(&self, s: &Snapshot, cx: &Cx) -> Div {
        let viewer = literal(field(&s.posting["payload"], "viewer"));
        let mut d = v_flex().gap_1().min_w_0();
        for key in post_notes(s) {
            let note = if key.is_empty() {
                literal(field(&s.posting, "phase"))
            } else {
                text(cx, key).replace("{viewer}", &viewer)
            };
            let words = copy::text(format!("post-{key}"), note);
            d = d.child(div().debug_selector(move || key.into()).child(words));
        }
        d
    }
}

/// Message keys for a posting record, headline first (empty for an unknown
/// phase). They state only what the record proves: without a creation receipt,
/// or with a review GitHub does not show, nothing is "not posted" or "deleted".
fn post_notes(s: &Snapshot) -> Vec<&'static str> {
    let p = &s.posting;
    let phase = field(p, "phase");
    let held = s.run.status == "paused" && s.attempt.is_none();
    let confirmed = p["confirmedCreate"] == true;
    let cancel = p["cancel"] == true;
    let mut notes = vec![match phase {
        "approved" if held => "workflows.postHeldApproved",
        "approved" => "workflows.preflight",
        "creating" | "pending" if held && !confirmed => "workflows.postCreationUnconfirmed",
        "creating" => "workflows.privateDraft",
        "pending" if held => "workflows.postHeldDraft",
        "pending" => "workflows.checkDraft",
        "submitting" if held => "workflows.postSubmitUnconfirmed",
        "submitting" => "workflows.submitReview",
        "submitted" if held => "workflows.postSubmittedHeld",
        "submitted" => "workflows.submitted",
        "deleting" if held => "workflows.postDeleteUnconfirmed",
        "deleting" => "workflows.postDeleting",
        "deleted" if confirmed => "workflows.postDeleted",
        "deleted" => "workflows.postDeletedUnverified",
        "rejected" => "workflows.postRejected",
        "public" => "workflows.public",
        "cancelled" if p["deletionUncertain"] == true => "workflows.postDeletionUncertain",
        "cancelled" if confirmed => "workflows.postCancelledDeleted",
        "cancelled" => "workflows.postCancelledUnknown",
        _ => "",
    }];
    if phase == "cancelled" && p["submitRequested"] == true {
        notes.push("workflows.postSubmitRequested");
    }
    if phase == "public" {
        let result = &p["result"];
        if result["foundByContent"] == true {
            notes.push("workflows.postFoundByContent");
        }
        // Null means the follow-up failed; older results have no field at all.
        match result.get("drift") {
            Some(drift) if drift.is_null() => notes.push("workflows.postDriftUnknown"),
            Some(drift) => notes.extend(
                [
                    ("repository", "workflows.postDriftRepository"),
                    ("viewer", "workflows.postDriftViewer"),
                    ("head", "workflows.postDriftHead"),
                    ("base", "workflows.postDriftBase"),
                    ("state", "workflows.postDriftState"),
                ]
                .into_iter()
                .filter(|(name, _)| drift[*name] == true)
                .map(|(_, key)| key),
            ),
            None => {}
        }
    }
    if !s.actions().contains(&"runs.cancel") {
        return notes;
    }
    let finished = matches!(phase, "rejected" | "deleted");
    let uncertain = !confirmed && !finished && phase != "approved";
    if p["authorConflict"].is_string() {
        notes.push("workflows.postAuthorConflict");
        notes.push(if uncertain {
            "workflows.postAuthorLocalCancel"
        } else {
            "workflows.postAuthorStuck"
        });
        return notes;
    }
    if finished {
        notes.push("workflows.postStartOver");
        return notes;
    }
    // The server ends such a run without reading or changing GitHub.
    if cancel && !confirmed {
        notes.push("workflows.postCancelPending");
        return notes;
    }
    notes.push(match phase {
        "approved" => "workflows.postApprovedHelp",
        _ if uncertain && held => "workflows.postUncertainHelp",
        _ if uncertain => "workflows.postUncertainRunning",
        "submitted" => "workflows.postSubmittedHelp",
        "deleting" => "workflows.postCancelRequested",
        _ if cancel => "workflows.postCancelRequested",
        _ => "workflows.cancelPost",
    });
    if held && phase != "approved" {
        notes.push("workflows.postMissing");
    }
    notes.push("workflows.postViewer");
    notes
}
