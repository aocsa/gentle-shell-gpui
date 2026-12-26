use super::super::diff::{diff_rows, mono};
use super::super::session::{Look, Reader};
use super::*;

const PAGE: usize = 12;

fn draft_body(c: &Value, diff: &Value, reader: Option<&Reader>, cx: &Cx) -> Div {
    let mut body = v_flex().gap_1().min_w_0();
    let excerpt = excerpt(diff, c);
    let parts = draft_parts(field(c, "body"));
    let deletes = parts.contains(&DraftPart::Deletion);
    for (n, part) in parts.into_iter().enumerate() {
        match part {
            DraftPart::Text(prose) => {
                let place = ("comment", format!("{}-{n}", c["id"]));
                let document = reader.and_then(|r| r.show(place, "", &prose, Look::Prose, cx));
                body = match document {
                    Some(document) => body.child(document),
                    None => body.child(literal(&prose)),
                };
            }
            DraftPart::Suggestion(code) if excerpt.is_none() => {
                body = body.child(
                    v_flex()
                        .debug_selector(|| "pr-suggestion".into())
                        .gap_1()
                        .rounded_md()
                        .bg(ui::surface())
                        .p_2()
                        .child(text(cx, "workflows.suggestion"))
                        .child(mono().child(literal(&code))),
                );
            }
            _ => {}
        }
    }
    if let Some((context, changes)) = excerpt {
        body = body.child(diff_rows(context.lines()));
        for (before, after) in changes {
            let mut change = v_flex()
                .debug_selector(|| "pr-replacement".into())
                .min_w_0()
                .p_2()
                .rounded_md()
                .bg(ui::surface())
                .child(text(cx, "workflows.suggestion"));
            for (sign, content, color) in [("-", before, ui::danger()), ("+", after, ui::success())]
            {
                for row in content.split('\n') {
                    change = change.child(
                        mono()
                            .text_color(color)
                            .child(format!("{sign} {}", literal(row))),
                    );
                }
            }
            body = body.child(change);
        }
    }
    if deletes {
        let mut gone = v_flex()
            .debug_selector(|| "pr-delete".into())
            .min_w_0()
            .gap_1()
            .p_2()
            .rounded_md()
            .bg(ui::surface())
            .child(text(cx, "workflows.deleteLines"));
        if let Some(lines) = covered_lines(diff, c) {
            let mut rows = v_flex()
                .min_w_0()
                .debug_selector(|| "pr-delete-lines".into());
            for row in lines.split('\n') {
                let row = format!("- {}", literal(row));
                rows = rows.child(mono().text_color(ui::danger()).child(row));
            }
            gone = gone.child(rows);
        }
        body = body.child(gone);
    }
    body
}

fn reviewer_names(s: &Snapshot, roles: &Value) -> String {
    list(roles)
        .iter()
        .filter_map(Value::as_str)
        .map(|k| role_label(&s.run.template.roles, k))
        .collect::<Vec<_>>()
        .join(", ")
}

fn note(s: &Snapshot, raw: &str) -> String {
    let mut result = literal(raw);
    if let Some(roles) = s.run.template.roles.as_object() {
        for k in roles.keys().filter(|k| k.starts_with("reviewer_")) {
            result = result.replace(k, &role_label(&s.run.template.roles, k));
        }
    }
    result
}
/// Files listed under the overview before pointing at the full list.
const SHOWN: usize = 20;

fn more(list: Div, total: usize, shown: usize, cx: &Cx) -> Div {
    if total <= shown {
        return list;
    }
    let rest = text(cx, "workflows.coverageMore").replace("{n}", &(total - shown).to_string());
    list.child(div().text_color(ui::muted()).child(rest))
}

/// The files given to no reviewer, each with why.
fn left_out(selector: SharedString, files: &[Value], shown: usize, cx: &Cx) -> Div {
    let title = text(cx, "workflows.coverageExcluded").replace("{n}", &files.len().to_string());
    let mut column = v_flex()
        .min_w_0()
        .debug_selector(move || selector.to_string())
        .child(div().font_weight(FontWeight::SEMIBOLD).child(title));
    for file in files.iter().take(shown) {
        let mut row = line(file, "path");
        if !field(file, "oldPath").is_empty() {
            let was = text(cx, "workflows.localWas").replace("{path}", &line(file, "oldPath"));
            row.push_str(&format!(" ({was})"));
        }
        column = column.child(format!("{row} · {}", line(file, "reason")));
    }
    more(column, files.len(), shown, cx)
}
impl Review {
    pub fn edit(&mut self, c: &Value, w: &mut Window, cx: &mut Cx) {
        self.editing = Some(c.clone());
        for key in ["title", "body", "severity", "file", "line", "side"] {
            self.fields.remove(key);
            let value = match key {
                "severity" if c.is_null() => "minor",
                "side" => "RIGHT",
                _ => field(c, key),
            };
            self.input(key, value, w, cx);
        }
    }
    fn save(&self, c: &Value, cx: &App) -> Option<(&'static str, Value)> {
        let mut args = json!({"id":self.key.0,"revision":c["revision"],"comment":c["id"]});
        for k in ["title", "body", "severity"] {
            let value = self.value(k, cx);
            if value.trim().is_empty() {
                return None;
            }
            args[k] = value.into();
        }
        if c.is_null() {
            let file = self.value("file", cx);
            let n = self.value("line", cx);
            args["revision"] = json!(0);
            args["file"] = json!((!file.is_empty()).then_some(&file));
            args["line"] = Value::Null;
            if !n.is_empty() {
                if file.is_empty() {
                    return None;
                }
                args["line"] = json!(n.parse::<u64>().ok()?);
                args["side"] = self.value("side", cx).into();
            }
            return Some(("comments.add", args));
        }
        Some(("comments.edit", args))
    }
    fn editor(&self, c: &Value, cx: &Cx) -> Div {
        let mut d = v_flex().gap_1().min_w_0().p_2().bg(ui::well());
        if c.is_null() {
            for (key, label) in [
                ("file", "workflows.prFile"),
                ("line", "workflows.prLine"),
                ("side", "workflows.side"),
            ] {
                d = d.child(self.entry(key, text(cx, label)));
            }
        }
        for (key, label) in [
            ("title", "workflows.draftTitle"),
            ("body", "workflows.prBody"),
            ("severity", "workflows.severity"),
        ] {
            d = d.child(self.entry(key, text(cx, label)));
        }
        let current = conflict(c, &self.rows);
        if let Some(row) = current {
            let latest = row.clone();
            d = d.child(
                v_flex()
                    .debug_selector(|| "pr-conflict".into())
                    .child(text(cx, "workflows.staleComment"))
                    .child(line(row, "severity"))
                    .child(line(row, "title"))
                    .child(line(row, "body"))
                    .child(h_flex().child(button(
                        cx,
                        "pr-rebase",
                        text(cx, "workflows.rebase"),
                        move |v, _, _| v.pr.editing = Some(latest.clone()),
                    ))),
            );
        }
        d.child(
            h_flex()
                .gap_2()
                .flex_wrap()
                .child(
                    button(
                        cx,
                        "pr-save",
                        text(cx, "workflows.saveDraft"),
                        |v, w, cx| {
                            if let Some(c) = &v.pr.editing
                                && conflict(c, &v.pr.rows).is_none()
                                && let Some((method, args)) = v.pr.save(c, cx)
                            {
                                v.send(Some(Request::new(method, args)), w, cx);
                            }
                        },
                    )
                    .disabled(current.is_some() || self.save(c, cx).is_none()),
                )
                .child(button(
                    cx,
                    "pr-discard",
                    text(cx, "workflows.back"),
                    |v, _, _| v.pr.editing = None,
                )),
        )
    }
    fn problems(&self, s: &Snapshot, cx: &Cx) -> Div {
        let mut d = v_flex()
            .gap_2()
            .child(note(s, &names(&s.review["problems"])));
        // Older services report the latest batch alone, and no excluded files.
        let batches = self.coverage["batches"].as_array();
        for f in list(&self.coverage["withheld"]) {
            d = d.child(format!(
                "{}: {} · {}",
                text(cx, self.withheld_label()),
                line(f, "path"),
                line(f, "reason")
            ));
        }
        let excluded = list(&self.coverage["excluded"]);
        if batches.is_some() && !excluded.is_empty() {
            d = d.child(left_out(
                "tab-excluded".into(),
                excluded,
                excluded.len(),
                cx,
            ));
        }
        d = d.child(format!(
            "{}: {}",
            text(cx, "workflows.unaccounted"),
            names(&self.coverage["unaccounted"])
        ));
        let Some(batches) = batches else {
            return self.items(d, s, list(&self.coverage["items"]), cx);
        };
        for batch in batches {
            if batches.len() > 1 {
                let n = batch["batch"].to_string();
                let title = text(cx, "workflows.coverageBatch").replace("{n}", &n);
                d = d.child(
                    div()
                        .font_weight(FontWeight::SEMIBOLD)
                        .debug_selector(move || format!("tab-batch-{n}"))
                        .child(title),
                );
            }
            d = self.items(d, s, list(&batch["items"]), cx);
        }
        d
    }

    fn items(&self, mut d: Div, s: &Snapshot, items: &[Value], cx: &Cx) -> Div {
        for item in items {
            d = d.child(format!(
                "{} #{} · {}",
                role_label(&s.run.template.roles, field(item, "role")),
                item["section"],
                note(s, &names(&item["problems"]))
            ));
            for (key, label) in [
                ("files", "workflows.assigned"),
                ("missing", "workflows.missing"),
            ] {
                d = d.child(format!("{}: {}", text(cx, label), names(&item[key])));
            }
        }
        d
    }

    /// Under the overview: what no reviewer was given or accounted for, over
    /// every batch.
    pub(super) fn gaps(&self, s: &Snapshot, cx: &Cx) -> Option<Div> {
        if self.key.0 != s.id || !drafts_shown(s) || !self.coverage["batches"].is_array() {
            return None;
        }
        let excluded = list(&self.coverage["excluded"]);
        let unaccounted = list(&self.coverage["unaccounted"]);
        if excluded.is_empty() && unaccounted.is_empty() {
            return None;
        }
        let mut block = v_flex().gap_2().min_w_0();
        if !excluded.is_empty() {
            block = block.child(left_out("coverage-excluded".into(), excluded, SHOWN, cx));
        }
        if !unaccounted.is_empty() {
            let title = text(cx, "workflows.coverageUnaccounted")
                .replace("{n}", &unaccounted.len().to_string());
            let mut files = v_flex()
                .min_w_0()
                .debug_selector(|| "coverage-unaccounted".into())
                .child(div().text_color(ui::warning()).child(title));
            for file in unaccounted.iter().take(SHOWN).filter_map(Value::as_str) {
                files = files.child(literal(file));
            }
            block = block.child(more(files, unaccounted.len(), SHOWN, cx));
        }
        Some(block)
    }

    pub(super) fn comments(&self, s: &Snapshot, reader: Option<&Reader>, cx: &Cx) -> Div {
        let editable = s.gate("review") && self.editing.is_none();
        let mut row = h_flex().gap_2().flex_wrap();
        for (i, key) in [
            "workflows.active",
            "workflows.removed",
            "workflows.problems",
        ]
        .into_iter()
        .enumerate()
        {
            row = row.child(
                button(
                    cx,
                    format!("pr-filter-{i}"),
                    text(cx, key),
                    move |v, _, _| {
                        v.pr.filter = i;
                        v.pr.page = 0;
                    },
                )
                .selected(self.filter == i),
            );
        }
        if editable {
            row = row.child(button(
                cx,
                "pr-add",
                text(cx, "workflows.addComment"),
                |v, w, cx| {
                    v.drop_post();
                    v.pr.edit(&Value::Null, w, cx);
                },
            ));
        }
        let mut d = v_flex().min_w_0().gap_2().child(row);
        if let Some(c) = &self.editing
            && s.gate("review")
        {
            d = d.child(self.editor(c, cx));
        }
        if self.filter == 2 {
            return d.child(self.problems(s, cx));
        }
        let removed = self.filter == 1;
        let all = comments(&self.rows, removed);
        let pages = all.len().div_ceil(PAGE).max(1);
        let page = self.page.min(pages - 1);
        if pages > 1 {
            d = d.child(
                h_flex()
                    .gap_2()
                    .child(
                        button(
                            cx,
                            "pr-prev",
                            text(cx, "workflows.prevPage"),
                            move |v, _, _| v.pr.page = page.saturating_sub(1),
                        )
                        .disabled(page == 0),
                    )
                    .child(format!("{} / {pages}", page + 1))
                    .child(
                        button(
                            cx,
                            "pr-next",
                            text(cx, "workflows.nextPage"),
                            move |v, _, _| v.pr.page = page + 1,
                        )
                        .disabled(page + 1 >= pages),
                    ),
            );
        }
        // Ordered by severity, so each card names its own file.
        for c in all.into_iter().skip(page * PAGE).take(PAGE) {
            let p = &c["placement"];
            let path = field(p, "file");
            let id = c["id"].clone();
            let (card_id, place_id) = (format!("pr-card-{id}"), format!("pr-place-{id}"));
            let mut card = v_flex()
                .debug_selector(move || card_id)
                .gap_1()
                .min_w_0()
                .bg(ui::well())
                .p_2()
                .child(
                    h_flex()
                        .gap_2()
                        .flex_wrap()
                        .child(ui::chip(
                            line(c, "severity"),
                            match field(c, "severity") {
                                "blocking" => ui::danger(),
                                "major" => ui::warning(),
                                _ => ui::muted(),
                            },
                        ))
                        .child(format!("#{id}"))
                        .child(
                            mono()
                                .debug_selector(move || place_id)
                                .font_weight(FontWeight::SEMIBOLD)
                                .child(if path.is_empty() {
                                    text(cx, "workflows.general")
                                } else {
                                    literal(path)
                                }),
                        )
                        .child(location(
                            p,
                            &text(cx, "workflows.line"),
                            &text(cx, "workflows.lines"),
                            &text(cx, "workflows.removedLine"),
                        ))
                        .child(
                            div()
                                .min_w_0()
                                .text_color(ui::muted())
                                .child(reviewer_names(s, &c["roles"])),
                        ),
                )
                .child(
                    div()
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(line(c, "title")),
                )
                .child(draft_body(c, &self.diff, reader, cx))
                .children(fix::comment_line(s, c, reader, cx));
            let history = list(&c["history"]);
            let show = self.history == id;
            for h in history.iter().rev().take(if show {
                history.len()
            } else {
                usize::from(removed)
            }) {
                card = card.child(format!(
                    "{} · {} · {}",
                    line(h, "stage"),
                    line(h, "state"),
                    note(s, field(h, "note"))
                ));
            }
            let mut buttons = h_flex().gap_2().flex_wrap();
            if !path.is_empty() {
                let key = path.to_owned();
                buttons = buttons.child(
                    button(
                        cx,
                        format!("pr-diff-{id}"),
                        text(cx, "workflows.diff"),
                        move |v, _, cx| {
                            let r = &mut v.pr;
                            r.diff = Value::Null;
                            if key == r.open {
                                r.open.clear();
                                return;
                            }
                            r.open = key.clone();
                            let path = key.clone();
                            r.query(
                                cx,
                                0,
                                move |target, id| context(&target, &id, Some(&path)),
                                |v, data, _| v.pr.diff = data,
                            );
                        },
                    )
                    .selected(self.open == path),
                );
            }
            if safe_link(&s.pull_request, field(c, "url")) {
                let url = line(c, "url");
                buttons = buttons.child(button(
                    cx,
                    format!("pr-comment-{id}"),
                    text(cx, "workflows.openReview"),
                    move |_, _, cx| cx.open_url(&url),
                ));
            }
            if editable {
                if !removed {
                    let draft = c.clone();
                    buttons = buttons.child(button(
                        cx,
                        format!("pr-edit-{id}"),
                        text(cx, "workflows.editComment"),
                        move |v, w, cx| {
                            v.drop_post();
                            v.pr.edit(&draft, w, cx);
                            v.reveal_detail = true;
                        },
                    ));
                }
                let args = json!({"id":s.id,"comment":id,"revision":c["revision"]});
                let (method, label) = if removed {
                    ("comments.restore", "workflows.restore")
                } else {
                    ("comments.delete", "workflows.delete")
                };
                buttons = buttons.child(button(
                    cx,
                    format!("{method}-{id}"),
                    text(cx, label),
                    move |v, w, cx| v.send(Some(Request::new(method, args.clone())), w, cx),
                ));
            }
            buttons = buttons.child(button(
                cx,
                format!("pr-history-{id}"),
                text(cx, "workflows.commentHistory"),
                move |v, _, _| v.pr.history = if show { Value::Null } else { id.clone() },
            ));
            d = d.child(card.child(buttons));
        }
        d
    }
}
