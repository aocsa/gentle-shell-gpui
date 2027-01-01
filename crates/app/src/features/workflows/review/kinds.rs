//! The kinds of code each reviewer reads: production, tests and benchmarks.
//! By default every reviewer reads every kind; only what is taken away is
//! kept, so a reviewer ticked later, or a kind that comes into scope, starts
//! as the rest.

use super::super::session::dragged;
use super::*;
use gpui_kit::base::A11yDisabledExt as _;

/// What a kind is called where it names several files or a reviewer.
pub(super) fn kind_name(kind: &str, cx: &App) -> String {
    match kind {
        "production" => text(cx, "workflows.kinds.production"),
        "tests" => text(cx, "workflows.kinds.tests"),
        "benchmark" => text(cx, "workflows.kinds.benchmark"),
        other => literal(other),
    }
}

fn names_of<'a>(kinds: impl IntoIterator<Item = &'a str>, cx: &App) -> String {
    kinds
        .into_iter()
        .map(|kind| kind_name(kind, cx))
        .collect::<Vec<_>>()
        .join(", ")
}

/// A checkbox with its words. Without `press` it cannot be changed.
fn kind_box(
    id: String,
    said: String,
    state: Toggled,
    press: Option<impl Fn(&mut Review, &mut Cx) + 'static>,
    cx: &Cx,
) -> AnyElement {
    let boxed = match state {
        Toggled::Mixed => ui::checkbox_mixed(),
        state => ui::checkbox_box(state == Toggled::True),
    };
    let selector = id.clone();
    let words = copy::text(format!("{id}-text"), said.clone()).pressed();
    let row = h_flex()
        .id(SharedString::from(id))
        .debug_selector(move || selector)
        .role(Role::CheckBox)
        .aria_label(said)
        .aria_toggled(state)
        .min_w_0()
        .max_w_full()
        .gap_2()
        .px_1()
        .py_0p5()
        .rounded_md()
        .border_1()
        .border_color(transparent_black())
        .child(boxed)
        .child(div().min_w_0().child(words));
    let Some(press) = press else {
        return row
            .text_color(ui::muted())
            .a11y_disabled(true)
            .test_support()
            .into_any_element();
    };
    ui::tab_stop(row)
        .cursor_pointer()
        .hover(|s| s.bg(ui::surface_hover()))
        .on_click(cx.listener(move |v, event: &ClickEvent, _, cx| {
            if event.click_count() <= 1 && !dragged(event) && v.may_choose() {
                press(&mut v.pr, cx);
                cx.notify();
            }
        }))
        .test_support()
        .into_any_element()
}

impl Review {
    /// Counts what each kind in scope holds: the files the reviewers get.
    pub(super) fn count(&mut self) {
        self.shares = in_scope(&self.catalog["files"], &self.exclude);
    }

    /// The kinds in scope; none for an older service, which lists no files.
    fn scope(&self) -> Vec<&'static str> {
        self.shares.iter().map(|share| share.kind).collect()
    }

    /// The `kinds` the reviewer `key` is sent with, if any.
    pub(super) fn kinds_of(&self, key: &str) -> Option<Vec<&'static str>> {
        narrowed(&self.scope(), self.off.get(key)?)
    }

    fn reads(&self, key: &str, kind: &str) -> bool {
        self.off.get(key).is_none_or(|off| !off.contains(kind))
    }

    /// Whether `kind` can be taken from `key`: it keeps another one in scope.
    fn can_lose(&self, key: &str, kind: &str, scope: &[&str]) -> bool {
        self.reads(key, kind)
            && scope
                .iter()
                .any(|other| *other != kind && self.reads(key, other))
    }

    fn take(&mut self, key: &str, kind: &'static str) {
        self.off.entry(key.to_owned()).or_default().insert(kind);
    }

    fn give(&mut self, key: &str, kind: &str) {
        if let Some(off) = self.off.get_mut(key) {
            off.remove(kind);
        }
    }

    fn reviewer_keys(&self) -> Vec<String> {
        list(&self.catalog["reviewers"])
            .iter()
            .map(|r| field(r, "key").to_owned())
            .collect()
    }

    /// The row over the reviewers: each kind in scope with its size, changed
    /// for every reviewer. Nothing with one kind only.
    pub(super) fn in_scope_row(&self, cx: &Cx) -> Option<Div> {
        let shares = &self.shares;
        if shares.len() < 2 {
            return None;
        }
        let scope = self.scope();
        let keys = self.reviewer_keys();
        let ticked: Vec<_> = keys.iter().filter(|k| self.selected.contains(*k)).collect();
        // With nobody ticked it says what one ticked now would read.
        let told = if ticked.is_empty() {
            keys.iter().collect()
        } else {
            ticked
        };
        let label = copy::text("pr-in-scope-label", text(cx, "workflows.kinds.inScope"));
        let mut row = h_flex()
            .debug_selector(|| "pr-in-scope".into())
            .flex_wrap()
            .items_center()
            .gap_x_3()
            .gap_y_1()
            .min_w_0()
            .child(div().text_color(ui::muted()).child(label));
        for share in shares {
            let kind = share.kind;
            let counted = |n: u64, one, many| {
                let key = if n == 1 { one } else { many };
                text(cx, key).replace("{n}", &n.to_string())
            };
            let mut lines = counted(
                share.lines,
                "workflows.kinds.oneLine",
                "workflows.kinds.lines",
            );
            if let Some(percent) = share.percent {
                lines = format!("{lines} ({percent}%)");
            }
            let files = counted(
                share.files as u64,
                "workflows.kinds.oneFile",
                "workflows.kinds.files",
            );
            let said = format!("{} · {lines} · {files}", kind_name(kind, cx));
            let reading = told.iter().filter(|k| self.reads(k, kind)).count();
            let state = match reading {
                0 => Toggled::False,
                n if n == told.len() => Toggled::True,
                _ => Toggled::Mixed,
            };
            let all = state == Toggled::True;
            // Taking it away must be able to change somebody's choice.
            let works = !all || told.iter().any(|k| self.can_lose(k, kind, &scope));
            let (scope, keys) = (scope.clone(), keys.clone());
            let press = works.then_some(move |review: &mut Review, cx: &mut Cx| {
                for key in &keys {
                    if !all {
                        review.give(key, kind);
                    } else if review.can_lose(key, kind, &scope) {
                        review.take(key, kind);
                    }
                }
                review.plan(cx);
            });
            row = row.child(kind_box(format!("pr-kind-{kind}"), said, state, press, cx));
        }
        Some(row)
    }

    /// A ticked reviewer's own boxes.
    pub(super) fn kind_boxes(&self, key: &str, cx: &Cx) -> Option<Div> {
        let scope = self.scope();
        if scope.len() < 2 {
            return None;
        }
        let mut row = h_flex().flex_wrap().gap_x_3().gap_y_1().min_w_0();
        for &kind in &scope {
            let reads = self.reads(key, kind);
            let works = !reads || self.can_lose(key, kind, &scope);
            let state = if reads { Toggled::True } else { Toggled::False };
            let owner = key.to_owned();
            let press = works.then_some(move |review: &mut Review, cx: &mut Cx| {
                if reads {
                    review.take(&owner, kind);
                } else {
                    review.give(&owner, kind);
                }
                review.plan(cx);
            });
            row = row.child(kind_box(
                format!("pr-kind-{key}-{kind}"),
                kind_name(kind, cx),
                state,
                press,
                cx,
            ));
        }
        let label = copy::text(
            format!("pr-kinds-label-{key}"),
            text(cx, "workflows.kinds.reads"),
        );
        Some(v_flex().min_w_0().gap_1().child(label).child(row))
    }

    /// That the plan gives this reviewer no turn, and what it reads.
    pub(super) fn idle_line(&self, key: &str, cx: &Cx) -> Option<Div> {
        list(&self.preview["idle"])
            .iter()
            .any(|idle| idle == key)
            .then(|| {
                let reads = KINDS.into_iter().filter(|kind| self.reads(key, kind));
                let said =
                    text(cx, "workflows.kinds.idle").replace("{kinds}", &names_of(reads, cx));
                let selector = format!("pr-idle-{key}");
                let words = copy::text(format!("pr-idle-{key}-text"), said);
                div()
                    .debug_selector(move || selector)
                    .min_w_0()
                    .text_color(ui::warning())
                    .child(words)
            })
    }

    /// The kind of a changed file, when it is not production.
    pub(super) fn file_kind(&self, path: &str, cx: &App) -> Option<String> {
        let file = list(&self.catalog["files"])
            .iter()
            .find(|file| file["path"] == path)?;
        let kind = field(file, "kind");
        (!kind.is_empty() && kind != "production").then(|| kind_name(kind, cx))
    }

    /// The kinds a section of the plan holds, when not every kind.
    pub(super) fn section_kinds(section: &Value, cx: &App) -> Option<String> {
        let kinds = list(&section["kinds"]).iter().filter_map(Value::as_str);
        let names = names_of(kinds, cx);
        (!names.is_empty()).then_some(names)
    }
}
