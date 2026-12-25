use super::*;

/// An empty box shows that several rows can be picked.
pub(in crate::features::workflows) fn pick_box(selected: bool) -> Div {
    h_flex()
        .size(rems(1.))
        .flex_none()
        .justify_center()
        .rounded_sm()
        .border_1()
        .border_color(ui::muted())
        .when(selected, |d| {
            d.child(gpui_kit::component::Icon::new(
                gpui_kit::assets::IconName::Check,
            ))
        })
}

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
    pub(super) fn plan(&mut self, cx: &mut Cx) {
        self.preview = Value::Null;
        self.task = None;
        self.error = None;
        if let Some(args) = self.options(cx) {
            self.query(
                cx,
                300,
                move |_| call("review.preview", args),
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
            .child(pick_box(selected))
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .gap_1()
                    .child(div().font_weight(FontWeight::BOLD).child(label))
                    .child(div().text_color(ui::muted()).child(focus)),
            )
            .on_click(cx.listener(move |v, event: &ClickEvent, _, cx| {
                if event.click_count() <= 1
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
            let name = format!("{k}-effort");
            let current = self.value(&name, cx);
            let mut choices = h_flex().flex_wrap().gap_1();
            for effort in ["off", "minimal", "low", "medium", "high", "xhigh", "max"] {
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
            let mut fields = v_flex().min_w_0().gap_2().px_3().py_2().child(
                h_flex()
                    .flex_wrap()
                    .items_start()
                    .gap_2()
                    .child(
                        self.entry(&format!("{k}-model"), text(cx, "workflows.prModel"))
                            .flex_1()
                            .min_w(rems(13.)),
                    )
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w(rems(13.))
                            .gap_1()
                            .child(text(cx, "workflows.effort"))
                            .child(choices),
                    ),
            );
            if k == "custom" {
                fields = fields.child(self.entry("custom-brief", text(cx, "workflows.brief")));
            }
            card = card.bg(ui::surface_hover()).child(fields);
        }
        card
    }

    pub(super) fn choose(&self, cx: &Cx) -> Div {
        let mut d = v_flex()
            .gap_2()
            .min_w_0()
            .child(
                h_flex()
                    .flex_wrap()
                    .gap_2()
                    .child(ui::section_label(text(cx, "workflows.choose")))
                    .child(
                        div().debug_selector(|| "pr-selected-count".into()).child(
                            text(cx, "workflows.selectedCount")
                                .replace("{n}", &self.selected.len().to_string()),
                        ),
                    ),
            )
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
                    .child(text(cx, "workflows.splitHint")),
            );
        let withheld = list(&self.catalog["withheld"]);
        // Many files scroll here, so that they do not push the next step away.
        let mut files = v_flex()
            .id("pr-withheld-files")
            .debug_selector(|| "pr-withheld-files".into())
            .gap_1()
            .min_w_0()
            .max_h(rems(12.))
            .overflow_y_scroll();
        for f in withheld {
            files = files.child(
                div()
                    .debug_selector(|| "pr-withheld".into())
                    .text_color(ui::warning())
                    .child(format!(
                        "{} · {} · {}",
                        line(f, "path"),
                        text(cx, self.withheld_label()),
                        line(f, "reason")
                    )),
            );
        }
        if !withheld.is_empty() {
            d = d.child(files);
        }
        let hidden: BTreeSet<_> = withheld.iter().map(|f| field(f, "path")).collect();
        let suggested: BTreeSet<_> = list(&self.catalog["exclude"])
            .iter()
            .filter_map(Value::as_str)
            .collect();
        for proposed in [true, false] {
            let mut files = self
                .paths
                .iter()
                .enumerate()
                .filter(|(_, p)| {
                    !hidden.contains(p.as_str()) && suggested.contains(p.as_str()) == proposed
                })
                .peekable();
            if files.peek().is_none() {
                continue;
            }
            d = d.child(
                ui::section_label(text(
                    cx,
                    if proposed {
                        "workflows.proposed"
                    } else {
                        "workflows.included"
                    },
                ))
                .debug_selector(move || {
                    if proposed {
                        "pr-proposed".into()
                    } else {
                        "pr-included".into()
                    }
                }),
            );
            for (i, path) in files {
                if let Some(name) = covering(&self.exclude, path) {
                    let with = text(cx, "workflows.excludedWith").replace("{name}", &literal(name));
                    d = d.child(
                        div()
                            .min_w_0()
                            .text_color(ui::muted())
                            .debug_selector(move || format!("pr-covered-{i}"))
                            .child(format!("{} · {with}", literal(path))),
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
                            move |v, _, cx| {
                                if v.pr.exclude.remove(&key) {
                                    v.pr.named.remove(&key);
                                } else {
                                    v.pr.exclude.insert(key.clone());
                                    v.pr.named.insert(key.clone());
                                }
                                v.pr.plan(cx);
                            },
                        ))
                        .child(div().min_w_0().flex_1().child(literal(path))),
                );
            }
        }
        let sections = list(&self.preview["sections"]);
        if !sections.is_empty() {
            d = d.child(ui::section_label(text(cx, "workflows.sectionList")));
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
            d = d.child(format!("{label} · {}", section_files(section)));
        }
        d
    }
    pub(super) fn launch(&self, s: &Snapshot, cx: &Cx) -> Div {
        let mut row = h_flex().flex_wrap().gap_2();
        let (cost, start) = turn_keys(&self.preview);
        if let Some(label) = turns(&text(cx, cost), &self.preview)
            && let Some(mut args) = self.options(cx)
        {
            args["seq"] = json!(s.seq);
            let n = self.preview["turns"].clone();
            row = row
                .child(div().font_weight(FontWeight::SEMIBOLD).child(label))
                .child(
                    button(
                        cx,
                        "review.launch",
                        text(cx, start).replace("{n}", &n.to_string()),
                        move |v, w, cx| {
                            if v.pr.preview["turns"] == n
                                && args["seq"] == v.pr.key.1
                                && args["id"] == v.pr.key.0
                            {
                                let request = v.pr.launch_request(args.clone());
                                v.send(Some(request), w, cx);
                            }
                        },
                    )
                    .primary(),
                );
        }
        row
    }
}
