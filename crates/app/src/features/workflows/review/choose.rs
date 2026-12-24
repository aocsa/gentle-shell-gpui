use super::*;

impl Review {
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
        selection(&self.key.0, rows, &self.exclude, !self.joined)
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
    pub(super) fn choose(&self, cx: &Cx) -> Div {
        let mut d = v_flex()
            .gap_2()
            .min_w_0()
            .child(ui::section_label(text(cx, "workflows.choose")));
        for r in list(&self.catalog["reviewers"]) {
            let k = field(r, "key");
            let selected = self.selected.contains(k);
            let key = k.to_owned();
            let label = if field(r, "label").is_empty() {
                literal(k)
            } else {
                line(r, "label")
            };
            d = d.child(
                h_flex()
                    .flex_wrap()
                    .gap_2()
                    .child(
                        button(cx, format!("pr-role-{k}"), label, move |v, _, cx| {
                            if !v.pr.selected.remove(&key) {
                                v.pr.selected.insert(key.clone());
                            }
                            v.pr.plan(cx);
                        })
                        .selected(selected),
                    )
                    .child(
                        div()
                            .min_w_0()
                            .flex_1()
                            .text_color(ui::muted())
                            .child(line(r, "focus")),
                    ),
            );
            if selected {
                d = d
                    .child(self.entry(&format!("{k}-model"), text(cx, "workflows.prModel")))
                    .child(self.entry(&format!("{k}-effort"), text(cx, "workflows.effort")));
                if k == "custom" {
                    d = d.child(self.entry("custom-brief", text(cx, "workflows.brief")));
                }
            }
        }
        d = d.child(
            h_flex().child(
                button(
                    cx,
                    "pr-sections",
                    text(cx, "workflows.sections"),
                    |v, _, cx| {
                        v.pr.joined = !v.pr.joined;
                        v.pr.plan(cx);
                    },
                )
                .selected(!self.joined),
            ),
        );
        let withheld = list(&self.catalog["withheld"]);
        for f in withheld {
            d = d.child(
                div()
                    .debug_selector(|| "pr-withheld".into())
                    .text_color(ui::warning())
                    .child(format!(
                        "{} · {} · {}",
                        line(f, "path"),
                        text(cx, "workflows.withheld"),
                        line(f, "reason")
                    )),
            );
        }
        for proposed in [true, false] {
            d = d.child(ui::section_label(text(
                cx,
                if proposed {
                    "workflows.proposed"
                } else {
                    "workflows.included"
                },
            )));
            for (i, path) in self.paths.iter().enumerate() {
                if withheld.iter().any(|w| w["path"] == *path)
                    || list(&self.catalog["exclude"]).iter().any(|e| e == path) != proposed
                {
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
                                if !v.pr.exclude.remove(&key) {
                                    v.pr.exclude.insert(key.clone());
                                }
                                v.pr.plan(cx);
                            },
                        ))
                        .child(div().min_w_0().flex_1().child(literal(path))),
                );
            }
        }
        for section in list(&self.preview["sections"]) {
            let files = list(&section["files"])
                .iter()
                .map(|f| format!("{} {}", line(f, "path"), names(&f["ranges"])))
                .collect::<Vec<_>>()
                .join(", ");
            d = d.child(format!(
                "#{} · {} · {files}",
                section["index"], section["lines"]
            ));
        }
        d
    }
    pub(super) fn launch(&self, s: &Snapshot, cx: &Cx) -> Div {
        let mut row = h_flex().flex_wrap().gap_2();
        if let Some(label) = turns(&text(cx, "workflows.prTurns"), &self.preview)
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
                        text(cx, "workflows.launch").replace("{n}", &n.to_string()),
                        move |v, w, cx| {
                            if v.pr.preview["turns"] == n
                                && args["seq"] == v.pr.key.1
                                && args["id"] == v.pr.key.0
                            {
                                v.send(Some(Request::new("review.launch", args.clone())), w, cx);
                            }
                        },
                    )
                    .primary(),
                );
        }
        row
    }
}
