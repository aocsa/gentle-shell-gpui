use super::super::diff::{diff_row, diff_rows, mono};
use super::super::findings;
use super::super::session::{Look, Reader};
use super::*;
use gentle_core::workflows::read::plain_title;

const PAGE: usize = 12;

fn draft_body(c: &Value, diff: &Value, reader: Option<&Reader>, cx: &Cx) -> Div {
    let mut body = v_flex().gap_1().min_w_0();
    let key = format!("comment-{}", c["id"]);
    // Copy all takes the comment as it is written.
    let whole = copy::of(literal(field(c, "body")));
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
                    None => {
                        let id = format!("{key}-{n}");
                        let said = literal(&prose);
                        let words =
                            copy::text(format!("{id}-text"), said.clone()).all(Some(whole.clone()));
                        let block = div().child(words);
                        body.child(copy::hover(id, block, copy::of(said), cx))
                    }
                };
            }
            DraftPart::Suggestion(code) if excerpt.is_none() => {
                let id = format!("{key}-{n}");
                let said = literal(&code);
                let words = copy::text(format!("{id}-code"), said.clone());
                let title = copy::text(format!("{id}-title"), text(cx, "workflows.suggestion"));
                let code = copy::hover(id, mono().child(words), copy::of(said), cx);
                let block = findings::suggested(title, code);
                body = body.child(block.debug_selector(|| "pr-suggestion".into()));
            }
            _ => {}
        }
    }
    if let Some((context, changes)) = excerpt {
        let id = format!("{key}-excerpt");
        let said = copy::of(literal(&context));
        let rows = diff_rows(&id, context.lines(), true, said.clone());
        body = body.child(copy::hover(id, rows, said, cx));
        for (at, (before, after)) in changes.into_iter().enumerate() {
            let id = format!("{key}-replacement-{at}");
            let title = copy::text(format!("{id}-title"), text(cx, "workflows.suggestion"));
            // The new text, as it would be written.
            let written = copy::of(literal(&after));
            let patch = [("-", &before), ("+", &after)]
                .iter()
                .flat_map(|(sign, content)| {
                    content.split('\n').map(move |row| format!("{sign}{row}"))
                })
                .collect::<Vec<_>>()
                .join("\n");
            let patch = copy::of(patch);
            let mut change = v_flex()
                .debug_selector(|| "pr-replacement".into())
                .min_w_0()
                .p_2()
                .rounded_md()
                .bg(ui::surface())
                .child(title);
            for (sign, content) in [("-", before), ("+", after)] {
                for (n, row) in content.split('\n').enumerate() {
                    let row_id = format!("{id}{sign}{n}");
                    change = change.child(diff_row(row_id, sign, row, patch.clone()));
                }
            }
            body = body.child(copy::hover(id, change, written, cx));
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
            .child(copy::text(
                format!("{key}-delete"),
                text(cx, "workflows.deleteLines"),
            ));
        if let Some(lines) = covered_lines(diff, c) {
            let mut rows = v_flex()
                .min_w_0()
                .debug_selector(|| "pr-delete-lines".into());
            let whole = copy::of(literal(&lines));
            for (n, row) in lines.split('\n').enumerate() {
                let id = format!("{key}-deleted-{n}");
                rows = rows.child(diff_row(id, "-", row, whole.clone()));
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
    let id = format!("more-{total}-{shown}");
    list.child(div().text_color(ui::muted()).child(copy::text(id, rest)))
}

/// The files of kinds no chosen reviewer reads: nothing of them was read.
fn unread(selector: &'static str, files: &[Value], shown: usize, cx: &Cx) -> Div {
    let title = text(cx, "workflows.kinds.unread").replace("{n}", &files.len().to_string());
    let title = copy::text(format!("{selector}-title"), title);
    let mut column = v_flex()
        .min_w_0()
        .debug_selector(move || selector.into())
        .child(div().text_color(ui::warning()).child(title));
    for (n, file) in files.iter().take(shown).enumerate() {
        let kind = kinds::kind_name(field(file, "kind"), cx);
        let said = format!("{} · {kind}", line(file, "path"));
        column = column.child(copy::text(format!("{selector}-{n}"), said));
    }
    more(column, files.len(), shown, cx)
}

/// The files given to no reviewer, each with why.
fn left_out(selector: SharedString, files: &[Value], shown: usize, cx: &Cx) -> Div {
    let title = text(cx, "workflows.coverageExcluded").replace("{n}", &files.len().to_string());
    let mut column = v_flex()
        .min_w_0()
        .debug_selector({
            let selector = selector.clone();
            move || selector.to_string()
        })
        .child(
            div()
                .font_weight(FontWeight::SEMIBOLD)
                .child(copy::text(format!("{selector}-title"), title)),
        );
    for (n, file) in files.iter().take(shown).enumerate() {
        let mut row = line(file, "path");
        if !field(file, "oldPath").is_empty() {
            let was = text(cx, "workflows.localWas").replace("{path}", &line(file, "oldPath"));
            row.push_str(&format!(" ({was})"));
        }
        let said = format!("{row} · {}", line(file, "reason"));
        column = column.child(copy::text(format!("{selector}-{n}"), said));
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
    /// One of a comment's fields as a choice; it holds the value sent, as a
    /// written one does.
    fn choices(
        &self,
        key: &'static str,
        label: &'static str,
        options: &[(&'static str, &'static str)],
        cx: &Cx,
    ) -> Div {
        let current = self.value(key, cx);
        let each = options.iter().map(|&(value, said)| {
            let pick = move |v: &mut WorkflowsView, w: &mut Window, cx: &mut Cx| {
                v.drop_post();
                if let Some(field) = v.pr.fields.get(key) {
                    field.update(cx, |field, cx| field.set_value(value, w, cx));
                }
            };
            button(cx, format!("pr-{key}-{value}"), text(cx, said), pick).selected(current == value)
        });
        let each: Vec<_> = each.collect();
        v_flex()
            .min_w_0()
            .gap_1()
            .child(copy::text(format!("pr-{key}-label"), text(cx, label)))
            .child(h_flex().flex_wrap().gap_2().children(each))
    }
    fn editor(&self, c: &Value, cx: &Cx) -> Div {
        let mut d = v_flex().gap_1().min_w_0().p_2().bg(ui::well());
        if c.is_null() {
            for (key, label) in [("file", "workflows.prFile"), ("line", "workflows.prLine")] {
                d = d.child(self.entry(key, text(cx, label)));
            }
            let sides = [
                ("RIGHT", "workflows.sideNew"),
                ("LEFT", "workflows.sideOld"),
            ];
            d = d.child(self.choices("side", "workflows.side", &sides, cx));
        }
        for (key, label) in [
            ("title", "workflows.draftTitle"),
            ("body", "workflows.prBody"),
        ] {
            d = d.child(self.entry(key, text(cx, label)));
        }
        // The ones the service takes: a comment has one of them.
        let severities = [
            ("blocking", "workflows.severityBlocking"),
            ("major", "workflows.severityMajor"),
            ("minor", "workflows.severityMinor"),
            ("nit", "workflows.severityNit"),
        ];
        d = d.child(self.choices("severity", "workflows.severity", &severities, cx));
        let current = conflict(c, &self.rows);
        if let Some(row) = current {
            let latest = row.clone();
            let body = line(row, "body");
            let said = copy::text("pr-conflict-body", body.clone());
            d = d.child(
                v_flex()
                    .debug_selector(|| "pr-conflict".into())
                    .child(copy::text(
                        "pr-conflict-title",
                        text(cx, "workflows.staleComment"),
                    ))
                    .child(copy::text("pr-conflict-severity", line(row, "severity")))
                    .child(copy::text("pr-conflict-name", line(row, "title")))
                    .child(copy::hover(
                        "pr-conflict-said",
                        div().child(said),
                        copy::of(body),
                        cx,
                    ))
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
        let problems = note(s, &names(&s.review["problems"]));
        let problems = (!problems.is_empty()).then(|| copy::text("pr-problems", problems));
        let mut d = v_flex().gap_2().children(problems);
        // Older services report the latest batch alone, and no excluded files.
        let batches = self.coverage["batches"].as_array();
        for (n, f) in list(&self.coverage["withheld"]).iter().enumerate() {
            let said = format!(
                "{}: {} · {}",
                text(cx, self.withheld_label()),
                line(f, "path"),
                line(f, "reason")
            );
            d = d.child(copy::text(format!("tab-withheld-{n}"), said));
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
        let given_to_nobody = list(&self.coverage["unread"]);
        if !given_to_nobody.is_empty() {
            let all = given_to_nobody.len();
            d = d.child(unread("tab-unread", given_to_nobody, all, cx));
        }
        let left = self.unaccounted();
        if !left.is_empty() {
            let left: Vec<_> = left.into_iter().map(literal).collect();
            let said = format!("{}: {}", text(cx, "workflows.unaccounted"), left.join(", "));
            d = d.child(copy::text("tab-unaccounted", said));
        }
        let Some(batches) = batches else {
            return self.items(d, "tab", s, list(&self.coverage["items"]), cx);
        };
        for batch in batches {
            if batches.len() > 1 {
                let n = batch["batch"].to_string();
                let title = text(cx, "workflows.coverageBatch").replace("{n}", &n);
                let words = copy::text(format!("tab-batch-title-{n}"), title);
                d = d.child(
                    div()
                        .font_weight(FontWeight::SEMIBOLD)
                        .debug_selector(move || format!("tab-batch-{n}"))
                        .child(words),
                );
            }
            let id = format!("tab-{}", batch["batch"]);
            d = self.items(d, &id, s, list(&batch["items"]), cx);
        }
        d
    }

    fn items(&self, mut d: Div, id: &str, s: &Snapshot, items: &[Value], cx: &Cx) -> Div {
        for (n, item) in items.iter().enumerate() {
            let mut said = format!(
                "{} #{}",
                role_label(&s.run.template.roles, field(item, "role")),
                item["section"],
            );
            if !list(&item["problems"]).is_empty() {
                said.push_str(&format!(" · {}", note(s, &names(&item["problems"]))));
            }
            d = d.child(copy::text(format!("{id}-item-{n}"), said));
            for (key, label) in [
                ("files", "workflows.assigned"),
                ("missing", "workflows.missing"),
            ] {
                if list(&item[key]).is_empty() {
                    continue;
                }
                let said = format!("{}: {}", text(cx, label), names(&item[key]));
                d = d.child(copy::text(format!("{id}-item-{n}-{key}"), said));
            }
        }
        d
    }

    /// The files a reviewer was given and none accounted for. The service
    /// counts what was excluded or given to nobody too, which have their own
    /// lists.
    fn unaccounted(&self) -> Vec<&str> {
        let told = ["excluded", "unread"].map(|key| list(&self.coverage[key]));
        let told: BTreeSet<_> = told
            .into_iter()
            .flatten()
            .map(|file| field(file, "path"))
            .collect();
        let all = list(&self.coverage["unaccounted"]).iter();
        all.filter_map(Value::as_str)
            .filter(|path| !told.contains(path))
            .collect()
    }

    /// Under the overview: what no reviewer was given or accounted for, over
    /// every batch. The page of problems and coverage says it itself.
    pub(super) fn gaps(&self, s: &Snapshot, cx: &Cx) -> Option<Div> {
        let page = self.filter == 2;
        if page || self.key.0 != s.id || !drafts_shown(s) || !self.coverage["batches"].is_array() {
            return None;
        }
        let excluded = list(&self.coverage["excluded"]);
        let unaccounted = self.unaccounted();
        let given_to_nobody = list(&self.coverage["unread"]);
        if excluded.is_empty() && unaccounted.is_empty() && given_to_nobody.is_empty() {
            return None;
        }
        let mut block = v_flex().gap_2().min_w_0();
        if !given_to_nobody.is_empty() {
            block = block.child(unread("coverage-unread", given_to_nobody, SHOWN, cx));
        }
        if !excluded.is_empty() {
            block = block.child(left_out("coverage-excluded".into(), excluded, SHOWN, cx));
        }
        if !unaccounted.is_empty() {
            let title = text(cx, "workflows.coverageUnaccounted")
                .replace("{n}", &unaccounted.len().to_string());
            let title = copy::text("coverage-unaccounted-title", title);
            let mut files = v_flex()
                .min_w_0()
                .debug_selector(|| "coverage-unaccounted".into())
                .child(div().text_color(ui::warning()).child(title));
            let each = unaccounted.iter().take(SHOWN);
            for (n, file) in each.enumerate() {
                let id = format!("coverage-unaccounted-{n}");
                files = files.child(copy::text(id, literal(file)));
            }
            block = block.child(more(files, unaccounted.len(), SHOWN, cx));
        }
        Some(block)
    }

    /// What a review with no comment left came to: every one removed, or what
    /// the reviewers that ran found. `None` before any reviewer ran.
    fn outcome(&self, s: &Snapshot, reader: Option<&Reader>, cx: &Cx) -> Option<Div> {
        if self.key.0 != s.id || !self.rows.is_array() {
            return None;
        }
        if !comments(&self.rows, true).is_empty() {
            let said = text(cx, "workflows.read.allRemoved");
            return Some(view::line("pr-removed-all", said));
        }
        // Older services report the latest batch alone.
        let items: Vec<&Value> = match self.coverage["batches"].as_array() {
            Some(batches) => batches.iter().flat_map(|b| list(&b["items"])).collect(),
            None => list(&self.coverage["items"]).iter().collect(),
        };
        let mut roles: Vec<&str> = vec![];
        for item in &items {
            if !roles.contains(&field(item, "role")) {
                roles.push(field(item, "role"));
            }
        }
        if roles.is_empty() {
            return None;
        }
        // One that gave no complete answer, or left files out, is not said to
        // have found nothing.
        let answered = |role: &&str| {
            let mut its = items.iter().filter(|item| field(item, "role") == *role);
            its.all(|item| list(&item["problems"]).is_empty() && list(&item["missing"]).is_empty())
        };
        let (clean, unanswered): (Vec<&str>, Vec<&str>) = roles.into_iter().partition(answered);
        let named = |roles: &[&str], key: &'static str| {
            let mut names: Vec<_> = roles
                .iter()
                .map(|role| role_label(&s.run.template.roles, role))
                .collect();
            let last = names.pop()?;
            let names = match names.is_empty() {
                true => last,
                false => text(cx, "workflows.session.listAnd")
                    .replace("{list}", &names.join(", "))
                    .replace("{last}", &last),
            };
            Some(text(cx, key).replace("{names}", &names))
        };
        let mut block = v_flex().gap_2().min_w_0();
        if let Some(said) = named(&clean, "workflows.read.foundNothing") {
            block = block.child(view::line("pr-nothing", said).font_weight(FontWeight::SEMIBOLD));
        }
        if let Some(said) = named(&unanswered, "workflows.read.noAnswer") {
            block = block.child(view::line("pr-no-answer", said).text_color(ui::warning()));
        }
        // What each one said of what it read.
        let summaries = items.iter().filter_map(|item| {
            let summary = field(item, "summary");
            (!summary.trim().is_empty()).then(|| (field(item, "role"), summary))
        });
        for (n, (role, summary)) in summaries.enumerate() {
            let name = role_label(&s.run.template.roles, role);
            let name = view::line(format!("pr-said-name-{n}"), name).text_color(ui::muted());
            let place = ("pr-summary", n.to_string());
            let document = reader.and_then(|r| r.show(place, "", summary, Look::Prose, cx));
            let said = document.unwrap_or_else(|| {
                view::line(format!("pr-summary-{n}"), literal(summary)).into_any_element()
            });
            block = block.child(v_flex().min_w_0().child(name).child(said));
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
        // Until the first answer there is nothing to call empty; a failed one
        // is said with the buttons.
        if !self.rows.is_array() {
            let loading = text(cx, "workflows.commentsLoading");
            return d.children(
                self.error
                    .is_none()
                    .then(|| view::line("pr-loading", loading).text_color(ui::muted())),
            );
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
                    .child(copy::text("pr-page", format!("{} / {pages}", page + 1)))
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
        if self.filter == 0 && all.is_empty() {
            d = d.children(self.outcome(s, reader, cx));
        }
        // Ordered by severity, so each card names its own file.
        for c in all.into_iter().skip(page * PAGE).take(PAGE) {
            let p = &c["placement"];
            let path = field(p, "file");
            let id = c["id"].clone();
            let (card_id, place_id) = (format!("pr-card-{id}"), format!("pr-place-{id}"));
            let at = if path.is_empty() {
                text(cx, "workflows.general")
            } else {
                literal(path)
            };
            let lines = location(
                p,
                &text(cx, "workflows.line"),
                &text(cx, "workflows.lines"),
                &text(cx, "workflows.removedLine"),
            );
            // Copy all takes the comment, with where it is.
            let title = line(c, "title");
            let body = literal(field(c, "body"));
            let whole = format!("#{id} {title}\n{at} {lines}\n{body}");
            let whole = copy::of(whole);
            let words = |part: &str, shown: String| {
                copy::text(format!("pr-{part}-text-{id}"), shown).all(Some(whole.clone()))
            };
            let color = match field(c, "severity") {
                "blocking" => ui::danger(),
                "major" => ui::warning(),
                _ => ui::muted(),
            };
            let chip = copy::chip(words("severity", line(c, "severity")), color);
            let mut card = findings::card()
                .debug_selector(move || card_id)
                .child(
                    findings::head(chip)
                        .child(words("number", format!("#{id}")))
                        .child(
                            findings::place(words("path", at.clone()))
                                .debug_selector(move || place_id),
                        )
                        .child(words("location", lines.clone()))
                        .child(findings::by(words("by", reviewer_names(s, &c["roles"])))),
                )
                .child(
                    div()
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(words("title", plain_title(&title))),
                )
                .child(draft_body(c, &self.diff, reader, cx))
                .children(fix::comment_line(s, c, reader, cx));
            let history = list(&c["history"]);
            let show = self.history == id;
            for (n, h) in history
                .iter()
                .rev()
                .take(if show {
                    history.len()
                } else {
                    usize::from(removed)
                })
                .enumerate()
            {
                let said = format!(
                    "{} · {} · {}",
                    line(h, "stage"),
                    line(h, "state"),
                    note(s, field(h, "note"))
                );
                card = card.child(words(&format!("history-{n}"), said));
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
