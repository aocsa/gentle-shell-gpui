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
            move |id| {
                call(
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
    pub(super) fn post_form(&self, s: &Snapshot, cx: &Cx) -> Div {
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
        let mut d = v_flex()
            .gap_2()
            .min_w_0()
            .child(ui::section_label(text(cx, "workflows.postHeading")))
            .child(row)
            .when(own, |d| d.child(text(cx, "workflows.own")))
            .child(self.pr.entry("summary", text(cx, "workflows.summary")));
        let p = &self.pr.payload;
        if let Some(t) = s.post_ticket(p, self.pr.event) {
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
                        .child(format!(
                            "@{} → {} #{} · {}",
                            line(p, "viewer"),
                            line(&p["target"], "repo"),
                            p["target"]["number"],
                            line(p, "event")
                        )),
                )
                .child(text(cx, "workflows.exact"))
                .child(line(p, "body"));
            for (i, c) in list(&p["comments"]).iter().enumerate() {
                preview = preview
                    .child(format!(
                        "#{} · {}:{} · {}",
                        p["inline"][i]["id"],
                        line(c, "path"),
                        place(c),
                        line(c, "side")
                    ))
                    .child(line(c, "body"));
            }
            for (key, label) in [
                ("inBody", "workflows.inBody"),
                ("excluded", "workflows.excluded"),
            ] {
                for c in list(&p[key]) {
                    preview = preview.child(format!(
                        "{} #{} · {} {}",
                        text(cx, label),
                        c["id"],
                        line(c, "path"),
                        line(c, "reason")
                    ));
                }
            }
            d = d.child(preview);
        }
        d
    }
    pub(super) fn post_bar(&self, s: &Snapshot, cx: &Cx) -> Div {
        let mut bar = v_flex().gap_1();
        let mut row = h_flex().gap_2().flex_wrap();
        if self.pr.editing.is_some() {
            return bar;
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
            bar = bar.child(
                div()
                    .debug_selector(|| "pr-destination".into())
                    .child(destination),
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
            bar = bar.child(text(cx, "workflows.previewRequired"));
            row = row
                .child(
                    ActionButton::new("pr-post-disabled")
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
            if self.pr.event.is_empty() {
                let own = s.pull_request["ownPullRequest"] != false;
                bar = bar.child(
                    div()
                        .debug_selector(|| "pr-event-hint".into())
                        .text_color(ui::muted())
                        .child(text(
                            cx,
                            if own {
                                "workflows.chooseComment"
                            } else {
                                "workflows.chooseEvent"
                            },
                        )),
                );
            }
            let args = json!({"id":s.id,"seq":s.seq});
            let finishing = self
                .confirm
                .as_ref()
                .is_some_and(|(seq, key)| *seq == s.seq && key == "review.finish");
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
            for (id, label) in [
                ("review.choose", "workflows.more"),
                (
                    "review.finish",
                    if finishing {
                        "workflows.confirmFinish"
                    } else {
                        "workflows.finish"
                    },
                ),
            ] {
                let args = args.clone();
                row = row.child(button(cx, id, text(cx, label), move |v, w, cx| {
                    if id == "review.finish" && !finishing {
                        v.confirm = Some((v.pr.key.1, id.into()));
                    } else {
                        v.send(Some(Request::new(id, args.clone())), w, cx);
                    }
                }));
            }
        }
        bar.child(row)
    }
    pub(super) fn post_status(&self, s: &Snapshot, cx: &Cx) -> Div {
        let phase = field(&s.posting, "phase");
        let label = match phase {
            "approved" => "workflows.preflight",
            "creating" => "workflows.privateDraft",
            "pending" => "workflows.checkDraft",
            "submitting" => "workflows.submitReview",
            "submitted" => "workflows.submitted",
            "public" => "workflows.public",
            _ => "",
        };
        v_flex()
            .gap_1()
            .child(if label.is_empty() {
                literal(phase)
            } else {
                text(cx, label)
            })
            .when(s.actions().contains(&"runs.cancel"), |d| {
                d.child(text(cx, "workflows.cancelPost"))
            })
    }
}
