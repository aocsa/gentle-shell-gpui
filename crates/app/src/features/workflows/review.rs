use super::*;
use crate::platform::workflows::{
    Target, call_all, call_on, decode, takes_user_exclude, user_exclude_probe,
};
use crate::shared::{button::ActionButton, copy, language::text, ui};
use gentle_core::workflows::{field, list, literal, review::*};
use gpui_kit::component::{Selectable as _, h_flex, input::Textarea, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use std::collections::{BTreeMap, BTreeSet};

mod choose;
mod comments;
mod fix;
mod kinds;
mod local;
mod models;
mod post;

type Cx<'a> = Context<'a, WorkflowsView>;
/// The comments are on screen: at the gate, or over a run that is done.
fn drafts_shown(s: &Snapshot) -> bool {
    s.gate("review") || s.posting["result"].is_object() || s.local() && s.run.status == "completed"
}

#[derive(Default)]
pub(super) struct Review {
    pub key: (String, u64),
    /// A Local review: no pull request behind these screens.
    pub local: bool,
    export: Option<local::Export>,
    /// The "Fix with agents" form, while open.
    pub fix: Option<fix::FixForm>,
    pub catalog: Value,
    pub paths: Vec<String>,
    pub selected: BTreeSet<String>,
    exclude: BTreeSet<String>,
    /// What each kind of code in scope holds: counted when the catalog or what
    /// is excluded changes, for every drawing.
    shares: Vec<Share>,
    /// The kinds of code taken from each reviewer, by its key.
    off: BTreeMap<String, BTreeSet<&'static str>>,
    models: models::Models,
    /// Paths the user excluded by hand, not by a proposal of the catalog.
    named: BTreeSet<String>,
    /// The launch that got no answer.
    pub lost: Option<Request>,
    /// The reviewers ticked when the person went back to the comments, for
    /// when they choose again.
    pub kept: BTreeSet<String>,
    joined: bool,
    pub preview: Value,
    fields: BTreeMap<String, Entity<TextareaState>>,
    pub rows: Value,
    /// The run and sequence `rows` were read at; `None` while they are read.
    read: Option<(String, u64)>,
    coverage: Value,
    filter: usize,
    page: usize,
    history: Value,
    pub editing: Option<Value>,
    pub diff: Value,
    open: String,
    pub event: &'static str,
    pub payload: Value,
    summary: String,
    pub confirmed: Option<Ticket>,
    expanded: bool,
    pub error: Option<Error>,
    task: Option<Task<()>>,
    loading: Option<Task<()>>,
    reload: bool,
}

/// The pinned context, or the structured diff of one path.
fn context(target: &Target, id: &str, path: Option<&str>) -> Result<Value, Error> {
    let part = if path.is_some() {
        "structured"
    } else {
        "context"
    };
    read(target, part_params(id, part, path), None)
}

/// What asks for the first page of a part of a run's context.
fn part_params(id: &str, part: &str, path: Option<&str>) -> Value {
    let mut params = json!({"id":id,"part":part,"limit":262144,"offset":0});
    if let Some(path) = path {
        params["path"] = json!(path);
    }
    params
}

/// Every page of one part; `first` was asked already, with `params`.
fn read(
    target: &Target,
    mut params: Value,
    mut first: Option<Result<Value, Error>>,
) -> Result<Value, Error> {
    let mut buf = String::new();
    let mut offset = 0;
    loop {
        params["offset"] = json!(offset);
        let page: Value = match first.take() {
            Some(page) => page?,
            None => call_on(target, "runs.context", params.clone())?,
        };
        let chunk = page["text"].as_str().ok_or(Error::Invalid)?;
        buf.push_str(chunk);
        if page["next"].is_null() {
            break;
        }
        let next = page["next"].as_u64().ok_or(Error::Invalid)?;
        if next <= offset || next - offset > 262144 || next > 128 * 1024 * 1024 {
            return Err(Error::Invalid);
        }
        offset = next;
    }
    serde_json::from_str(&buf).map_err(|_| Error::Invalid)
}

fn button(
    cx: &Cx,
    id: impl Into<String>,
    label: String,
    action: impl Fn(&mut WorkflowsView, &mut Window, &mut Cx) + 'static,
) -> ActionButton {
    let id = id.into();
    ActionButton::new(SharedString::from(id.clone()))
        .copyable()
        .small()
        .debug_selector(move || id)
        .aria_label(label.clone())
        .label(label)
        .on_click(cx.listener(move |v, event: &ClickEvent, w, cx| {
            if event.click_count() <= 1
                && !v.sending
                && v.poll_error.is_none()
                && v.selected.as_ref() == Some(&v.pr.key.0)
            {
                action(v, w, cx);
                cx.notify();
            }
        }))
}
fn line(v: &Value, key: &str) -> String {
    literal(field(v, key))
}
fn place(p: &Value) -> String {
    let Some(line) = p["line"].as_u64() else {
        return String::new();
    };
    format!("{}–{line}", p["start_line"].as_u64().unwrap_or(line))
}
fn names(v: &Value) -> String {
    list(v)
        .iter()
        .filter_map(Value::as_str)
        .map(literal)
        .collect::<Vec<_>>()
        .join(", ")
}

impl Review {
    /// The comments of `s` as last read, which may be of an earlier sequence.
    pub fn comments_of(&self, s: &Snapshot) -> Option<&Value> {
        (self.key.0 == s.id && self.rows.is_array()).then_some(&self.rows)
    }

    /// Whether the comments on hand are those of `s` as it is now.
    pub fn comments_read(&self, s: &Snapshot) -> bool {
        let read = self.read.as_ref();
        read.is_some_and(|(id, seq)| *id == s.id && *seq == s.seq)
    }

    /// Read the comments again at the next draw.
    pub fn read_again(&mut self) {
        self.reload = true;
    }

    pub fn invalidate(&mut self) {
        self.payload = Value::Null;
        self.confirmed = None;
        self.task = None;
        self.error = None;
    }
    // Each read belongs to one selected snapshot. Replacing the task also cancels
    // delivery of stale debounced previews, even if the socket call has started.
    fn query(
        &mut self,
        cx: &mut Cx,
        delay: u64,
        read: impl FnOnce(Target, String) -> Result<Value, Error> + Send + 'static,
        apply: impl FnOnce(&mut WorkflowsView, Value, &mut Cx) + 'static,
    ) {
        let (id, seq) = self.key.clone();
        self.error = None;
        self.task = Some(cx.spawn(async move |this, cx| {
            if delay > 0 {
                cx.background_executor()
                    .timer(Duration::from_millis(delay))
                    .await;
            }
            let run = id.clone();
            let target = super::place::target(&this, cx);
            let result = cx
                .background_executor()
                .spawn(async move { read(target?, run) })
                .await;
            _ = this.update(cx, |v, cx| {
                if v.selected.as_ref() != Some(&id) || v.pr.key != (id, seq) {
                    return;
                }
                match result {
                    Ok(data) => apply(v, data, cx),
                    Err(e) => v.pr.error = Some(e),
                }
                cx.notify();
            });
        }));
    }
    pub fn prepare(&mut self, s: &Snapshot, w: &mut Window, cx: &mut Cx) {
        if self.key.0 != s.id {
            // A launch names its run and sequence, so it is only ever resent there.
            let lost = self.lost.take();
            *self = Self::default();
            self.lost = lost;
        }
        self.local = s.local();
        if self.reload || self.key != (s.id.clone(), s.seq) {
            self.export = None;
            self.reload = false;
            self.key = (s.id.clone(), s.seq);
            self.read = None;
            self.invalidate();
            self.preview = Value::Null;
            if s.gate("choose") && self.catalog.is_null() {
                let local = self.local;
                self.query(
                    cx,
                    0,
                    move |target, id| {
                        // A local review's context lists no files; its frozen
                        // diff does.
                        let part = if local { "structured" } else { "context" };
                        let part = part_params(&id, part, None);
                        let mut got = call_all(
                            &target,
                            &[
                                ("review.catalog", json!({"id":id})),
                                ("runs.context", part.clone()),
                                user_exclude_probe(&id),
                            ],
                        )
                        .into_iter();
                        let mut next = || got.next().unwrap_or(Err(Error::Invalid));
                        let mut catalog: Value = decode(&target, next())?;
                        let data = read(&target, part, Some(next()))?;
                        let user_exclude = takes_user_exclude(&next());
                        let files = if local { &data } else { &data["files"] };
                        let mut paths: BTreeSet<_> =
                            list(files).iter().map(|f| field(f, "path")).collect();
                        for f in list(&data["differences"]) {
                            if f["reason"] == "only GitHub" {
                                paths.remove(field(f, "path"));
                            } else {
                                paths.insert(field(f, "path"));
                            }
                        }
                        catalog["paths"] = json!(paths);
                        catalog["userExclude"] = user_exclude.into();
                        Ok(catalog)
                    },
                    |v, data, cx| {
                        let r = &mut v.pr;
                        r.exclude = list(&data["exclude"])
                            .iter()
                            .filter_map(Value::as_str)
                            .map(str::to_owned)
                            .collect();
                        r.paths = list(&data["paths"])
                            .iter()
                            .filter_map(Value::as_str)
                            .map(str::to_owned)
                            .collect();
                        r.catalog = data;
                        r.count();
                        r.named.clear();
                        r.selected.clear();
                        r.off.clear();
                        cx.notify();
                    },
                );
            } else if s.gate("choose") {
                if !self.kept.is_empty() {
                    self.selected = std::mem::take(&mut self.kept);
                }
                self.plan(cx);
                return;
            } else if drafts_shown(s) {
                self.selected.clear();
                self.query(
                    cx,
                    0,
                    |target, id| {
                        let asked = [
                            ("comments.list", json!({"id":id,"all":true})),
                            ("review.coverage", json!({"id":id})),
                        ];
                        let answers = call_all(&target, &asked).into_iter();
                        let both = answers.collect::<Result<_, _>>()?;
                        Ok(Value::Array(both))
                    },
                    |v, mut data, _| {
                        v.pr.rows = data[0].take();
                        v.pr.read = Some(v.pr.key.clone());
                        v.pr.coverage = data[1].take();
                    },
                );
            }
            // Typing during a refresh must not cancel delivery of a newer comment revision.
            self.loading = self.task.take();
        }
        if s.gate("review") {
            self.input("summary", "", w, cx);
        }
        if s.gate("choose") {
            for r in list(&self.catalog["reviewers"].clone()) {
                let k = field(r, "key");
                for name in ["model", "effort", "brief"] {
                    self.input(&format!("{k}-{name}"), field(r, name), w, cx);
                }
            }
            self.models_ready(w, cx);
            self.ask_for_names(cx);
        } else {
            self.models.leave();
        }
    }
    fn input(&mut self, name: &str, value: &str, w: &mut Window, cx: &mut Cx) {
        self.fields.entry(name.into()).or_insert_with(|| {
            let input = cx.new(|cx| {
                TextareaState::new(w, cx)
                    .auto_grow(1, 6)
                    .default_value(literal(value))
            });
            let choice = name.contains('-');
            cx.subscribe(&input, move |v, _, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    v.drop_post();
                    if choice {
                        v.pr.plan(cx);
                    }
                    cx.notify();
                }
            })
            .detach();
            input
        });
    }
    pub fn value(&self, key: &str, cx: &App) -> String {
        self.fields
            .get(key)
            .map(|f| f.read(cx).value().to_string())
            .unwrap_or_default()
    }
    fn entry(&self, key: &str, label: String) -> Div {
        v_flex()
            .min_w_0()
            .child(copy::text(format!("pr-{key}-label"), label.clone()))
            .when_some(self.fields.get(key), |d, f| {
                d.child(
                    div()
                        .id(SharedString::from(format!("pr-{key}")))
                        .debug_selector({
                            let selector = format!("pr-{key}-field");
                            move || selector
                        })
                        .aria_label(label)
                        .child(Textarea::new(f)),
                )
            })
    }
}

impl WorkflowsView {
    pub(super) fn review_card(&self, s: &Snapshot, cx: &Cx) -> Div {
        let p = &s.pull_request;
        let local = s.local();
        let mut d = v_flex()
            .gap_2()
            .min_w_0()
            .debug_selector(move || if local { "local-review" } else { "pr-header" }.into());
        if local {
            d = d.child(local::header(s, cx)).children(fix::rounds(s, cx));
        } else if p.is_null() {
            let progress = s.progress.as_deref().map(literal);
            return d
                .child(copy::text("pr-no-turn", text(cx, "workflows.noTurn")))
                .children(progress.map(|progress| copy::text("pr-progress", progress)));
        } else {
            let title = format!(
                "{} #{} · {}",
                line(p, "repo"),
                p["number"],
                line(p, "title")
            );
            let meta = format!(
                "@{} · {} {} · {} {} · +{} −{}",
                line(p, "author"),
                line(p, "state"),
                if p["draft"] == true {
                    text(cx, "workflows.prDraft")
                } else {
                    String::new()
                },
                p["files"],
                text(cx, "workflows.prFiles"),
                p["additions"],
                p["deletions"]
            );
            let whole = copy::of(format!("{title}\n{meta}"));
            let title = copy::text("pr-title", title).all(Some(whole.clone()));
            d = d
                .child(div().font_weight(FontWeight::SEMIBOLD).child(title))
                .child(copy::text("pr-meta", meta).all(Some(whole)));
            let mut row = h_flex().gap_2().flex_wrap();
            for (id, url, label) in [
                ("pr-open", field(p, "url"), "workflows.openPr"),
                (
                    "pr-result",
                    field(&s.posting["result"], "url"),
                    "workflows.openReview",
                ),
            ] {
                if safe_link(p, url) {
                    let url = url.to_owned();
                    row = row.child(button(cx, id, text(cx, label), move |_, _, cx| {
                        cx.open_url(&url)
                    }));
                }
            }
            if !list(&p["incomplete"]).is_empty() {
                row = row.child(button(
                    cx,
                    "pr-incomplete",
                    format!(
                        "{} · {}",
                        text(cx, "workflows.incomplete"),
                        list(&p["incomplete"]).len()
                    ),
                    |v, _, _| v.pr.expanded = !v.pr.expanded,
                ));
            }
            d = d.child(row);
            // A session's Run details say a starting commit that was confirmed.
            let told = self.session.is_some() && p["mergeBaseConfirmed"] == true;
            let whole = list(&p["incomplete"]).is_empty() && p["mergeBase"].is_string();
            if self.pr.expanded || whole && !told {
                let base = format!(
                    "{}: {} · {}",
                    text(cx, "workflows.baseConfirmed"),
                    text(
                        cx,
                        if p["mergeBaseConfirmed"] == true {
                            "workflows.yes"
                        } else {
                            "workflows.no"
                        }
                    ),
                    line(p, "mergeBase")
                );
                d = d
                    .child(copy::text("pr-base", base))
                    .child(copy::text("pr-cut", names(&p["incomplete"])));
            }
            if !s.posting.is_null() {
                d = d.child(self.post_status(s, cx));
            }
        }
        d = d.children(self.pr.gaps(s, cx));
        let skipped = list(&s.review["skipped"]).len();
        // A session keeps this with the run's details.
        if skipped > 0 && self.session.is_none() {
            let key = if skipped == 1 {
                "workflows.prSkippedOne"
            } else {
                "workflows.prSkipped"
            };
            let said = text(cx, key).replace("{n}", &skipped.to_string());
            d = d.child(copy::text("pr-skipped", said));
        }
        if s.gate("choose") && !self.pr.catalog.is_null() {
            d = d
                .children(self.models_failed(cx))
                .child(if self.session.is_some() {
                    self.reviewer_cards(cx)
                } else {
                    self.pr.choose(cx)
                });
        }
        if drafts_shown(s) {
            if local {
                d = d
                    .child(self.local_result(cx))
                    .children(self.fix_panel(s, cx));
            }
            d = d.child(self.pr.comments(s, self.reader(), cx));
        }
        // A review that stopped early has a report too, which says so.
        if local && !drafts_shown(s) && matches!(s.run.status.as_str(), "cancelled" | "paused") {
            d = d
                .child(
                    div()
                        .debug_selector(|| "local-unfinished".into())
                        .text_color(ui::warning())
                        .child(copy::text(
                            "local-unfinished-text",
                            text(cx, "workflows.localUnfinished"),
                        )),
                )
                .child(self.local_result(cx));
        }
        if s.gate("review") && !local {
            d = d.child(self.post_form(s, cx));
        }
        d
    }
    /// The review's buttons; what it says about them goes to `said`.
    pub(super) fn review_bar(&self, s: &Snapshot, said: &mut Vec<AnyElement>, cx: &Cx) -> Vec<Div> {
        let mut rows = vec![];
        if let Some(e) = &self.pr.error {
            let message = view::message(e, cx);
            let words = copy::text("pr-error-text", message.clone());
            let error = div().text_color(ui::danger()).child(words);
            let error = copy::hover("pr-error", error, copy::of(message), cx);
            said.push(error.into_any_element());
            if s.gate("choose") || drafts_shown(s) {
                rows.push(h_flex().child(button(
                    cx,
                    "pr-reload",
                    text(cx, "workflows.again"),
                    |v, _, _| v.pr.reload = true,
                )));
            }
        }
        if s.gate("choose") {
            rows.push(self.pr.launch(s, self.session.is_some(), cx));
        }
        if s.gate("review") {
            rows.extend(self.post_bar(s, said, cx));
        }
        rows
    }
}
