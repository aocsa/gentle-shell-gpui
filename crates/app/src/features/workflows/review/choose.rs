use super::super::session::{Choice, choice_card, choose_all, dragged};
use super::*;
use gentle_core::workflows::read::model_name;

/// The general reviewers, by the service's keys.
const GENERAL: [&str; 3] = ["correctness", "design", "tests"];

impl Review {
    /// Pull requests withhold possible secrets; a Local review also withholds
    /// what agents cannot read as text.
    pub(super) fn withheld_label(&self) -> &'static str {
        if self.local {
            "workflows.localHidden"
        } else {
            "workflows.withheld"
        }
    }

    fn options(&self, cx: &App) -> Option<Value> {
        let rows = self
            .selected
            .iter()
            .map(|key| {
                let mut r = json!({"key":key});
                for name in ["model", "effort", "brief"] {
                    let value = self.value(&format!("{key}-{name}"), cx);
                    if !value.is_empty() {
                        r[name] = value.into();
                    }
                }
                if let Some(kinds) = self.kinds_of(key) {
                    r["kinds"] = json!(kinds);
                }
                r
            })
            .collect();
        let params = selection(&self.key.0, rows, &self.exclude, !self.joined)?;
        Some(if self.catalog["userExclude"] == true {
            with_user_exclude(params, &self.catalog["exclude"], &self.named)
        } else {
            params
        })
    }
    /// The field of the text a review is posted with.
    pub fn summary(&self) -> Option<Entity<TextareaState>> {
        self.fields.get("summary").cloned()
    }

    /// Tick the reviewers `keys` the catalogue has, and no others.
    pub fn tick_only(&mut self, keys: &[String], cx: &mut Cx) {
        let known = list(&self.catalog["reviewers"]).iter();
        let known: BTreeSet<_> = known.map(|r| field(r, "key").to_owned()).collect();
        self.selected = keys
            .iter()
            .filter(|key| known.contains(*key))
            .cloned()
            .collect();
        self.plan(cx);
    }
    pub(super) fn plan(&mut self, cx: &mut Cx) {
        self.preview = Value::Null;
        self.task = None;
        self.error = None;
        if let Some(args) = self.options(cx) {
            self.query(
                cx,
                300,
                move |target, _| call_on(&target, "review.preview", args),
                |v, data, _| v.pr.preview = data,
            );
        }
    }
    /// The launch that got no answer, exactly as it was, while the choices are
    /// still its own; otherwise a new one.
    fn launch_request(&self, args: Value) -> Request {
        if let Some(lost) = &self.lost {
            let mut again = args.clone();
            again["key"] = lost.params["key"].clone();
            if again == lost.params {
                return lost.clone();
            }
        }
        Request::new("review.launch", args)
    }
    fn reviewer(&self, r: &Value, cx: &Cx) -> Div {
        let k = field(r, "key");
        let key = k.to_owned();
        let selected = self.selected.contains(k);
        let label = literal(field(r, "label").trim_start_matches("Reviewer: "));
        let focus = line(r, "focus");
        let id = format!("pr-role-{k}");
        let row = ui::option_row(SharedString::from(id.clone()), selected)
            .debug_selector(move || id)
            .aria_label(format!("{label} · {focus}"))
            .child(ui::checkbox_box(selected))
            .child({
                let whole = copy::of(format!("{label}\n{focus}"));
                let words = |part: &str, shown: String| {
                    copy::text(format!("pr-role-{part}-{k}"), shown)
                        .all(Some(whole.clone()))
                        .pressed()
                };
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .gap_1()
                    .child(
                        div()
                            .font_weight(FontWeight::BOLD)
                            .child(words("name", label)),
                    )
                    .child(div().text_color(ui::muted()).child(words("focus", focus)))
            })
            .on_click(cx.listener(move |v, event: &ClickEvent, _, cx| {
                if event.click_count() <= 1
                    && !dragged(event)
                    && !v.sending
                    && v.selected.as_ref() == Some(&v.pr.key.0)
                {
                    if !v.pr.selected.remove(&key) {
                        v.pr.selected.insert(key.clone());
                    }
                    v.pr.plan(cx);
                    cx.notify();
                }
            }))
            .test_support();
        let mut card = v_flex().min_w_0().rounded_md().child(row);
        if selected {
            card = card
                .bg(ui::surface_hover())
                .child(self.configured(k, cx).px_3().py_2());
        }
        card
    }

    /// The model, effort and focus of a ticked reviewer.
    fn configured(&self, k: &str, cx: &Cx) -> Div {
        let name = format!("{k}-effort");
        let current = self.value(&name, cx);
        let mut choices = h_flex().flex_wrap().gap_1();
        for effort in self.efforts(k, cx) {
            let input = self.fields[&name].clone();
            let chosen = current == effort;
            let caption = if chosen {
                format!("✓ {effort}")
            } else {
                effort.into()
            };
            choices = choices.child(
                button(
                    cx,
                    format!("pr-effort-{k}-{effort}"),
                    caption,
                    move |_, w, cx| {
                        input.update(cx, |s, cx| s.set_value(effort, w, cx));
                    },
                )
                .selected(chosen),
            );
        }
        let mut fields = v_flex()
            .min_w_0()
            .gap_2()
            .children(self.idle_line(k, cx))
            .child(
                h_flex()
                    .flex_wrap()
                    .items_start()
                    .gap_2()
                    .child(self.model_control(k, cx).flex_1().min_w(rems(13.)))
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w(rems(13.))
                            .gap_1()
                            .child(copy::text(
                                format!("pr-effort-label-{k}"),
                                text(cx, "workflows.effort"),
                            ))
                            .child(choices),
                    ),
            )
            .children(self.kind_boxes(k, cx));
        if k == "custom" {
            fields = fields.child(self.entry("custom-brief", text(cx, "workflows.brief")));
        }
        fields
    }

    pub(super) fn choose(&self, cx: &Cx) -> Div {
        let mut d = v_flex()
            .gap_2()
            .min_w_0()
            .child(
                h_flex()
                    .flex_wrap()
                    .gap_2()
                    .child(copy::label("pr-choose", text(cx, "workflows.choose")))
                    .child(
                        div()
                            .debug_selector(|| "pr-selected-count".into())
                            .child(copy::text(
                                "pr-selected-count-text",
                                text(cx, "workflows.selectedCount")
                                    .replace("{n}", &self.selected.len().to_string()),
                            )),
                    )
                    .children(self.model_for_all(cx)),
            )
            .children(self.typed_for_all(cx))
            .children(self.in_scope_row(cx))
            .children(
                list(&self.catalog["reviewers"])
                    .iter()
                    .map(|r| self.reviewer(r, cx)),
            )
            .child(
                h_flex().child(
                    button(
                        cx,
                        "pr-sections",
                        format!(
                            "{} · {}",
                            text(cx, "workflows.sections"),
                            text(
                                cx,
                                if self.joined {
                                    "settings.toggle.off"
                                } else {
                                    "settings.toggle.on"
                                }
                            )
                        ),
                        |v, _, cx| {
                            v.pr.joined = !v.pr.joined;
                            v.pr.plan(cx);
                        },
                    )
                    .selected(!self.joined),
                ),
            )
            .child(
                div()
                    .text_color(ui::muted())
                    .child(copy::text("pr-split-hint", text(cx, "workflows.splitHint"))),
            );
        d = d.children(self.withheld_files(cx));
        for (proposed, files) in self.file_groups() {
            d = d.child(self.group_heading(proposed, cx));
            for (i, path) in files {
                let shown = self.named_path(path, cx);
                if let Some(name) = covering(&self.exclude, path) {
                    let with = text(cx, "workflows.excludedWith").replace("{name}", &literal(name));
                    let said = format!("{shown} · {with}");
                    let said = copy::text(format!("pr-covered-text-{i}"), said);
                    d = d.child(
                        div()
                            .min_w_0()
                            .text_color(ui::muted())
                            .debug_selector(move || format!("pr-covered-{i}"))
                            .child(said),
                    );
                    continue;
                }
                let off = self.exclude.contains(path);
                let key = path.clone();
                d = d.child(
                    h_flex()
                        .gap_2()
                        .child(button(
                            cx,
                            format!("pr-file-{i}"),
                            text(
                                cx,
                                if off {
                                    "workflows.include"
                                } else {
                                    "workflows.exclude"
                                },
                            ),
                            move |v, _, cx| v.pr.turn_file(&key, cx),
                        ))
                        .child(
                            div()
                                .min_w_0()
                                .flex_1()
                                .child(copy::text(format!("pr-path-{i}"), shown)),
                        ),
                );
            }
        }
        self.sections_list(d, cx)
    }

    /// A path, with its kind where it is not production.
    fn named_path(&self, path: &str, cx: &App) -> String {
        match self.file_kind(path, cx) {
            Some(kind) => format!("{} · {kind}", literal(path)),
            None => literal(path),
        }
    }

    /// Leaves a file out, or takes it back.
    fn turn_file(&mut self, path: &str, cx: &mut Cx) {
        if self.exclude.remove(path) {
            self.named.remove(path);
        } else {
            self.exclude.insert(path.to_owned());
            self.named.insert(path.to_owned());
        }
        self.count();
        self.plan(cx);
    }

    /// Files the reviewers never get, whatever is ticked.
    fn withheld_files(&self, cx: &Cx) -> Option<impl IntoElement + use<>> {
        let withheld = list(&self.catalog["withheld"]);
        // Many files scroll here, so that they do not push the next step away.
        let mut files = v_flex()
            .id("pr-withheld-files")
            .debug_selector(|| "pr-withheld-files".into())
            .gap_1()
            .min_w_0()
            .max_h(rems(12.))
            .overflow_y_scroll();
        for (n, f) in withheld.iter().enumerate() {
            let said = format!(
                "{} · {} · {}",
                line(f, "path"),
                text(cx, self.withheld_label()),
                line(f, "reason")
            );
            files = files.child(
                div()
                    .debug_selector(|| "pr-withheld".into())
                    .text_color(ui::warning())
                    .child(copy::text(format!("pr-withheld-{n}"), said)),
            );
        }
        (!withheld.is_empty()).then_some(files)
    }

    /// The changed files the reviewers may get: those proposed for leaving
    /// out, then the others, each with its place in the list.
    fn file_groups(&self) -> Vec<(bool, Vec<(usize, &String)>)> {
        let hidden: BTreeSet<_> = list(&self.catalog["withheld"])
            .iter()
            .map(|f| field(f, "path"))
            .collect();
        let suggested: BTreeSet<_> = list(&self.catalog["exclude"])
            .iter()
            .filter_map(Value::as_str)
            .collect();
        [true, false]
            .into_iter()
            .filter_map(|proposed| {
                let files: Vec<_> = self
                    .paths
                    .iter()
                    .enumerate()
                    .filter(|(_, p)| {
                        !hidden.contains(p.as_str()) && suggested.contains(p.as_str()) == proposed
                    })
                    .collect();
                (!files.is_empty()).then_some((proposed, files))
            })
            .collect()
    }

    fn group_heading(&self, proposed: bool, cx: &Cx) -> Div {
        let key = if proposed {
            "workflows.proposed"
        } else {
            "workflows.included"
        };
        copy::label(key, text(cx, key)).debug_selector(move || {
            if proposed {
                "pr-proposed".into()
            } else {
                "pr-included".into()
            }
        })
    }

    fn sections_list(&self, mut d: Div, cx: &Cx) -> Div {
        let sections = list(&self.preview["sections"]);
        if !sections.is_empty() {
            d = d.child(copy::label(
                "pr-section-list",
                text(cx, "workflows.sectionList"),
            ));
        }
        for section in sections {
            let label = text(
                cx,
                if section["lines"] == 1 {
                    "workflows.oneLineSection"
                } else {
                    "workflows.sectionSize"
                },
            )
            .replace("{index}", &section["index"].to_string())
            .replace("{n}", &section["lines"].to_string());
            let label = match Self::section_kinds(section, cx) {
                Some(kinds) => format!("{label} · {kinds}"),
                None => label,
            };
            let id = format!("pr-section-{}", section["index"]);
            d = d.child(copy::text(
                id,
                format!("{label} · {}", section_files(section)),
            ));
        }
        d
    }

    /// Why the ticked reviewers cannot start, as a session says it.
    pub fn blocked(&self, cx: &App) -> Option<&'static str> {
        if self.selected.is_empty() {
            Some("workflows.session.pickReviewer")
        } else if self.options(cx).is_none() {
            Some("workflows.brief")
        } else {
            self.nobody_reads().then_some("workflows.kinds.nobody")
        }
    }

    /// None of the ticked reviewers has a file of the kinds it reads.
    fn nobody_reads(&self) -> bool {
        self.preview["turns"] == 0 && !list(&self.preview["idle"]).is_empty()
    }

    pub(super) fn launch(&self, s: &Snapshot, session: bool, cx: &Cx) -> Div {
        let mut row = h_flex().flex_wrap().gap_2();
        let (cost, start) = turn_keys(&self.preview);
        // A session's button names how many reviewers it starts.
        let counted = session.then(|| {
            let key = match self.selected.len() {
                0 => "workflows.session.startNone",
                1 => "workflows.session.startOne",
                _ => "workflows.session.startMany",
            };
            text(cx, key).replace("{n}", &self.selected.len().to_string())
        });
        if let Some(label) = turns(&text(cx, cost), &self.preview)
            && !self.nobody_reads()
            && let Some(mut args) = self.options(cx)
        {
            args["seq"] = json!(s.seq);
            let n = self.preview["turns"].clone();
            let start = counted
                .clone()
                .unwrap_or_else(|| text(cx, start).replace("{n}", &n.to_string()));
            row = row
                .child(
                    div()
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(copy::text("pr-turns", label)),
                )
                .child(
                    button(cx, "review.launch", start, move |v, w, cx| {
                        if v.pr.preview["turns"] == n
                            && args["seq"] == v.pr.key.1
                            && args["id"] == v.pr.key.0
                        {
                            let request = v.pr.launch_request(args.clone());
                            v.send(Some(request), w, cx);
                        }
                    })
                    .primary(),
                );
        } else if let Some(label) = counted {
            // Nothing to start yet: the button shows what it waits for.
            row = row.child(
                ActionButton::new("review.launch")
                    .copyable()
                    .small()
                    .primary()
                    .debug_selector(|| "review.launch-disabled".into())
                    .label(label)
                    .disabled(true),
            );
        }
        // Offered where the service can take the run back to its comments.
        if s.review["back"] == true {
            let args = json!({"id":s.id,"seq":s.seq});
            let said = text(cx, "workflows.backToComments");
            let back = move |v: &mut WorkflowsView, w: &mut Window, cx: &mut Cx| {
                v.send(Some(Request::new("review.back", args.clone())), w, cx);
            };
            row = row.child(button(cx, "review.back", said, back).ghost());
        }
        row
    }
}

impl WorkflowsView {
    /// A session's reviewers and files to leave out, each one a card. What a
    /// tick does is what the screen's row and button do.
    pub(super) fn reviewer_cards(&self, cx: &Context<Self>) -> Div {
        let review = &self.pr;
        let reviewers = list(&review.catalog["reviewers"]);
        let keys: Vec<String> = reviewers
            .iter()
            .map(|r| field(r, "key").to_owned())
            .collect();
        let all = keys.iter().all(|k| review.selected.contains(k));
        // A launch takes at most 16.
        let every = (!keys.is_empty() && keys.len() <= 16).then(|| {
            let keys = keys.clone();
            choose_all(
                all,
                move |view, _, cx| {
                    if view.may_choose() {
                        view.pr.selected = if all {
                            Default::default()
                        } else {
                            keys.iter().cloned().collect()
                        };
                        view.pr.plan(cx);
                    }
                },
                cx,
            )
        });
        // The step's heading already says what to choose.
        let count = match review.selected.len() {
            1 => "workflows.session.oneSelected",
            _ => "workflows.session.manySelected",
        };
        // The three that look at everything, where the service offers them.
        let general = GENERAL
            .iter()
            .all(|general| keys.iter().any(|key| key == general))
            .then(|| {
                ui::tab_stop(ActionButton::new("pr-general").copyable())
                    .small()
                    .ghost()
                    .debug_selector(|| "pr-general".into())
                    .label(text(cx, "workflows.read.generalThree"))
                    .on_click(cx.listener(|view, event: &ClickEvent, _, cx| {
                        if event.click_count() <= 1 && view.may_choose() {
                            let ticked = GENERAL.into_iter().map(str::to_owned);
                            view.pr.selected.extend(ticked);
                            view.pr.plan(cx);
                            cx.notify();
                        }
                    }))
            });
        let mut d = v_flex().gap_3().min_w_0().child(
            h_flex()
                .debug_selector(|| "pr-head".into())
                .flex_wrap()
                .gap_3()
                .child(
                    div().flex_1().min_w_0().child(
                        div()
                            .debug_selector(|| "pr-selected-count".into())
                            .text_color(ui::muted())
                            .child(copy::text(
                                "pr-selected-count-text",
                                text(cx, count).replace("{n}", &review.selected.len().to_string()),
                            )),
                    ),
                )
                .children(review.model_for_all(cx))
                .children(general)
                .children(every),
        );
        d = d
            .children(review.typed_for_all(cx))
            .children(review.in_scope_row(cx));
        for reviewer in reviewers {
            d = d.child(self.reviewer_card(reviewer, cx));
        }
        d = d
            .child(
                h_flex().child(
                    button(
                        cx,
                        "pr-sections",
                        format!(
                            "{} · {}",
                            text(cx, "workflows.sections"),
                            text(
                                cx,
                                if review.joined {
                                    "settings.toggle.off"
                                } else {
                                    "settings.toggle.on"
                                }
                            )
                        ),
                        |v, _, cx| {
                            v.pr.joined = !v.pr.joined;
                            v.pr.plan(cx);
                        },
                    )
                    .selected(!review.joined),
                ),
            )
            .child(
                div()
                    .text_color(ui::muted())
                    .child(copy::text("pr-split-hint", text(cx, "workflows.splitHint"))),
            );
        d = d.children(review.withheld_files(cx));
        d = self.file_cards(d, cx);
        review.sections_list(d, cx)
    }

    pub(super) fn may_choose(&self) -> bool {
        !self.sending && self.selected.as_ref() == Some(&self.pr.key.0)
    }

    fn reviewer_card(&self, r: &Value, cx: &Context<Self>) -> Div {
        let review = &self.pr;
        let k = field(r, "key");
        let key = k.to_owned();
        let selected = review.selected.contains(k);
        let name = literal(field(r, "label").trim_start_matches("Reviewer: "));
        let mut choice = Choice::new(
            format!("pr-role-{k}"),
            format!("pr-picked-{k}"),
            name,
            selected,
        );
        let focus = field(r, "focus");
        let mut what = vec![];
        if !focus.is_empty() {
            choice.written.push(literal(focus));
            let said = copy::text(format!("pr-focus-{k}"), literal(focus)).pressed();
            what.push(div().child(said));
        }
        if selected {
            choice
                .extra
                .push(review.configured(k, cx).into_any_element());
        } else {
            // Once ticked, its fields show these.
            let facts = [
                ("workflows.session.model", "model"),
                ("workflows.effort", "effort"),
            ];
            let mut said = vec![];
            for (label, name) in facts {
                let value = field(r, name);
                if value.trim().is_empty() {
                    continue;
                }
                let label = text(cx, label);
                choice.written.push(format!("{label}: {}", literal(value)));
                said.push(literal(if name == "model" {
                    model_name(value)
                } else {
                    value
                }));
            }
            if !said.is_empty() {
                let selector = format!("pr-model-{k}");
                let inside = selector.clone();
                let words = copy::text(selector, said.join(" · ")).pressed();
                let line = div()
                    .debug_selector(move || inside)
                    .text_xs()
                    .text_color(ui::muted());
                what.push(line.child(words));
            }
        }
        choice.what =
            (!what.is_empty()).then(|| v_flex().min_w_0().children(what).into_any_element());
        choice_card(
            choice,
            move |view, _, cx| {
                if view.may_choose() {
                    if !view.pr.selected.remove(&key) {
                        view.pr.selected.insert(key.clone());
                    }
                    view.pr.plan(cx);
                }
            },
            cx,
        )
    }

    /// The changed files, ticked while the reviewers get them.
    fn file_cards(&self, mut d: Div, cx: &Context<Self>) -> Div {
        let review = &self.pr;
        for (proposed, files) in review.file_groups() {
            d = d.child(review.group_heading(proposed, cx));
            let mut cards = v_flex().gap_1().min_w_0();
            for (i, path) in files {
                let off = review.exclude.contains(path);
                let covered = covering(&review.exclude, path);
                let mut choice = Choice::new(
                    format!("pr-file-{i}"),
                    format!("pr-kept-{i}"),
                    literal(path),
                    !off && covered.is_none(),
                );
                choice.code = true;
                if let Some(kind) = review.file_kind(path, cx) {
                    choice.label = Some(format!("{} · {kind}", literal(path)));
                    choice.written.push(kind.clone());
                    let said = copy::text(format!("pr-file-{i}-kind"), kind).pressed();
                    let line = div().text_xs().text_color(ui::muted());
                    choice.what = Some(line.child(said).into_any_element());
                }
                choice.blocked = covered.map(|name| {
                    text(cx, "workflows.excludedWith").replace("{name}", &literal(name))
                });
                let key = path.clone();
                cards = cards.child(choice_card(
                    choice,
                    move |view, _, cx| {
                        if view.may_choose() {
                            view.pr.turn_file(&key, cx);
                        }
                    },
                    cx,
                ));
            }
            d = d.child(cards);
        }
        d
    }
}
