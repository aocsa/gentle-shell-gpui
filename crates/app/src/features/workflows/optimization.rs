//! Benchmark optimization: the launcher, what is read beside the snapshot, and
//! the requests a person's decisions become.
use super::diff::{Merged, Source};
use super::implementation::{commands_field, commands_missing, textarea};
use super::*;
use crate::shared::{button::ActionButton, copy, language::text, ui};
use gentle_core::workflows::{
    field, implementation::valid_feedback, list, literal, optimization::Bench,
};
use gpui_kit::component::{
    Selectable as _, h_flex,
    input::{Input, InputState, Textarea},
    v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use std::collections::{BTreeMap, BTreeSet};

mod run;

const DIFF: Source = Source {
    method: "optimization.diff",
    names_commit: false,
    slot: |view| &mut view.optimization.diff,
    ids: [
        "opt-diff",
        "opt-diff-prev",
        "opt-diff-next",
        "opt-diff-error",
        "opt-diff-retry",
    ],
};

pub(super) struct BenchForm {
    repository: Entity<InputState>,
    pub checks: Entity<TextareaState>,
    pub setup: Entity<TextareaState>,
    pub benchmark: Entity<InputState>,
    pub unit: Entity<InputState>,
    pub runs: Entity<InputState>,
    pub noise: Entity<InputState>,
    pub host: Entity<InputState>,
    pub protect: Entity<TextareaState>,
    pub same_output: Entity<InputState>,
    checks_here: bool,
    higher: bool,
    remote: bool,
}

impl BenchForm {
    fn inputs(&self) -> [&Entity<InputState>; 7] {
        [
            &self.same_output,
            &self.repository,
            &self.benchmark,
            &self.unit,
            &self.runs,
            &self.noise,
            &self.host,
        ]
    }
}

#[derive(Default)]
pub(super) struct Optimization {
    /// The built-in graph is selected in the launcher.
    pub chosen: bool,
    pub form: Option<BenchForm>,
    run: String,
    pub comment: Option<Entity<TextareaState>>,
    /// The list the choice below belongs to.
    list: String,
    pub(super) picked: BTreeSet<String>,
    confirm_none: bool,
    /// The question on screen, so that what was said to one does not answer
    /// the next.
    question: String,
    pub confirm_skip: bool,
    /// Change runs whose change their optimization recorded as not kept.
    dropped: BTreeSet<String>,
    diff: Merged,
    /// Raw runs opened: a change's ID, or the baseline.
    open: BTreeSet<String>,
    /// Runs seen building a change, with the run that owns each.
    owners: BTreeMap<String, String>,
}

fn input(value: &str, window: &mut Window, cx: &mut Context<WorkflowsView>) -> Entity<InputState> {
    let value = literal(value);
    let field = cx.new(|cx| InputState::new(window, cx).default_value(value));
    cx.subscribe(&field, |_, _, _: &InputEvent, cx| cx.notify())
        .detach();
    field
}

impl Optimization {
    /// Its optimization dropped its change: it was not cancelled by the user.
    pub fn dropped(&self, run: &str) -> bool {
        self.dropped.contains(run)
    }

    pub fn owner(&self, run: &str) -> Option<&str> {
        self.owners.get(run).map(String::as_str)
    }

    /// Follow the selected run: the choice, the comment box and the offered diff.
    pub fn prepare(&mut self, s: &Snapshot, window: &mut Window, cx: &mut Context<WorkflowsView>) {
        if self.run != s.id {
            self.run = s.id.clone();
            self.comment = None;
            self.list.clear();
            self.picked.clear();
            self.confirm_none = false;
            self.question.clear();
            self.confirm_skip = false;
            self.diff = Merged::default();
            self.open.clear();
        }
        let o = &s.optimization;
        if !o.is_object() {
            return;
        }
        for change in list(&o["changes"]).iter().chain([&o["current"]]) {
            let run = field(change, "run");
            if !run.is_empty() {
                self.owners.insert(run.into(), s.id.clone());
            }
        }
        for change in list(&o["changes"]) {
            if change["kept"] == false && !field(change, "run").is_empty() {
                self.dropped.insert(field(change, "run").into());
            }
        }
        let comment = self.comment.get_or_insert_with(|| textarea(2, window, cx));
        if let Some(question) = s.opt_question()
            && question.id != self.question
        {
            comment.update(cx, |field, cx| field.set_value("", window, cx));
            self.question = question.id;
            self.confirm_skip = false;
        }
        // Nothing chosen in one list is chosen in the next.
        if let Some(shown) = s.pick_list()
            && shown != self.list
        {
            self.list = shown.into();
            self.picked.clear();
            self.confirm_none = false;
        }
        if s.opt_offer().is_some() {
            let commit = field(&o["offer"], "commit");
            if self.diff.key.0 != s.id || self.diff.key.1 != commit {
                self.diff.load(&DIFF, (s.id.clone(), commit.into()), cx);
            }
        }
    }

    /// `answering`: the run shown has the comment box.
    pub fn typing(&self, answering: bool, window: &Window, cx: &App) -> bool {
        let areas = |f: &BenchForm| [f.checks.clone(), f.setup.clone(), f.protect.clone()];
        self.form.as_ref().is_some_and(|f| {
            f.inputs()
                .iter()
                .any(|i| i.read(cx).focus_handle(cx).is_focused(window))
                || areas(f)
                    .iter()
                    .any(|f| f.read(cx).focus_handle(cx).is_focused(window))
        }) || answering
            && self
                .comment
                .as_ref()
                .is_some_and(|c| c.read(cx).focus_handle(cx).is_focused(window))
    }

    /// Pick the ideas `ids`, and no others.
    pub(super) fn pick_only(&mut self, ids: &[String]) {
        self.picked = ids.iter().cloned().collect();
    }

    fn comment_text(&self, cx: &App) -> String {
        self.comment
            .as_ref()
            .map(|c| c.read(cx).value().to_string())
            .unwrap_or_default()
    }
}

impl WorkflowsView {
    /// The machine the service runs on: the one named, or this one as this
    /// platform calls it.
    fn here(&self, cx: &App) -> String {
        self.host.name(cx).unwrap_or_else(|| {
            text(
                cx,
                if cfg!(target_os = "macos") {
                    "workflows.optHereMac"
                } else {
                    "workflows.optHere"
                },
            )
        })
    }

    pub(super) fn bench_chosen(&self, page: &Page) -> bool {
        self.optimization.chosen && page.service.builtin_optimization(&page.catalog)
    }

    /// The launcher starts a benchmark optimization run.
    pub(super) fn optimizing(&self, page: &Page) -> bool {
        self.bench_chosen(page) || page.template.optimization == true && !self.builtin_chosen(page)
    }

    pub(super) fn optimization_option(&self, cx: &Context<Self>) -> ActionButton {
        ActionButton::new("workflow-optimization")
            .copyable()
            .small()
            .debug_selector(|| "workflow-optimization".into())
            .selected(self.optimization.chosen)
            .label(text(cx, "workflows.optName"))
            .on_click(cx.listener(|view, _, window, cx| {
                view.goal.focus_handle(cx).focus(window, cx);
                view.optimization.chosen = true;
                view.implementation.chosen = false;
                cx.notify();
            }))
    }

    pub(super) fn prepare_optimization_launcher(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.optimization.form.is_some()
            || !self.page.as_ref().is_some_and(|page| self.optimizing(page))
        {
            return;
        }
        let workspace = self.workspace.clone();
        self.optimization.form = Some(BenchForm {
            repository: input(&workspace, window, cx),
            checks: textarea(2, window, cx),
            setup: textarea(1, window, cx),
            benchmark: input("", window, cx),
            unit: input("ms", window, cx),
            runs: input("3", window, cx),
            noise: input("20", window, cx),
            host: input("", window, cx),
            protect: textarea(1, window, cx),
            same_output: input("", window, cx),
            checks_here: false,
            higher: false,
            remote: false,
        });
    }

    /// `optimization.create` as filled in, while it can be accepted.
    fn optimization_params(&self, page: &Page, cx: &App) -> Option<Value> {
        let form = self.optimization.form.as_ref()?;
        let value = |input: &Entity<InputState>| input.read(cx).value().to_string();
        let imported = (page.template.optimization == true && !self.bench_chosen(page))
            .then_some((page.revision.slug.as_str(), page.revision.version));
        let host = value(&form.host);
        // What the service does not take is not sent, whatever was typed.
        let extras = page.service.bench_extras;
        let same_output = if extras {
            value(&form.same_output)
        } else {
            String::new()
        };
        Bench {
            goal: &self.goal.read(cx).value(),
            repository: &value(&form.repository),
            checks: &form.checks.read(cx).value(),
            setup: &form.setup.read(cx).value(),
            benchmark: &value(&form.benchmark),
            unit: &value(&form.unit),
            higher: form.higher,
            runs: &value(&form.runs),
            noise: &value(&form.noise),
            host: form.remote.then_some(host.as_str()),
            template: imported,
            protect: &form.protect.read(cx).value(),
            same_output: &same_output,
            checks_here: extras && form.checks_here,
        }
        .params()
    }

    pub(super) fn optimization_launcher(
        &self,
        page: &Page,
        options: Div,
        cx: &Context<Self>,
    ) -> Div {
        let note = |selector: &'static str, key: &'static str| {
            div()
                .min_w_0()
                .debug_selector(move || selector.into())
                .child(copy::text(format!("{selector}-text"), text(cx, key)))
        };
        let card = ui::card()
            .gap_2()
            .p_3()
            .flex_none()
            .debug_selector(|| "opt-form".into())
            .child(copy::label("opt-template", text(cx, "workflows.template")))
            .child(options)
            .child(note("opt-about", "workflows.optAbout").text_color(ui::muted()))
            .child(note("opt-access", "workflows.optAccess").text_color(ui::warning()));
        let Some(form) = &self.optimization.form else {
            return card;
        };
        let labelled = |id: &'static str, key: &'static str, state: &Entity<InputState>| {
            let label = text(cx, key);
            v_flex()
                .gap_1()
                .flex_1()
                .min_w(rems(9.))
                .child(copy::label(format!("{id}-label"), label.clone()))
                .child(
                    div()
                        .id(id)
                        .aria_label(label)
                        .debug_selector(move || id.into())
                        .child(Input::new(state)),
                )
        };
        // Two exclusive options; `second` says which one `set` stands for.
        let choice = |id: &'static str,
                      label: String,
                      selected: bool,
                      set: fn(&mut BenchForm, bool),
                      second: bool| {
            ActionButton::new(id)
                .copyable()
                .small()
                .debug_selector(move || id.into())
                .selected(selected)
                .label(label)
                .on_click(cx.listener(move |view, _, _, cx| {
                    if let Some(form) = &mut view.optimization.form {
                        set(form, second);
                        cx.notify();
                    }
                }))
        };
        let extras = page.service.bench_extras;
        let checks_here: fn(&mut BenchForm, bool) = |form, on| form.checks_here = on;
        let higher: fn(&mut BenchForm, bool) = |form, on| form.higher = on;
        let remote: fn(&mut BenchForm, bool) = |form, on| form.remote = on;
        let params = self.optimization_params(page, cx);
        let filled = !self.goal.read(cx).value().trim().is_empty()
            && !form.checks.read(cx).value().trim().is_empty()
            && !form.benchmark.read(cx).value().trim().is_empty();
        let disabled = params.is_none()
            || self.poll_error.is_some()
            || self.sending
            || self.failure.is_some()
            || self.choice.as_ref() != Some(&page.revision);
        let start = ActionButton::new("workflow-start")
            .copyable()
            .primary()
            .small()
            .label(text(
                cx,
                if self.creating {
                    "workflows.creating"
                } else {
                    "workflows.start"
                },
            ))
            .disabled(disabled)
            .debug_selector(move || {
                if disabled {
                    "start-disabled"
                } else {
                    "start-ready"
                }
                .into()
            })
            .on_click(cx.listener(|view, event: &ClickEvent, window, cx| {
                if event.click_count() <= 1
                    && let Some(page) = &view.page
                    && view.optimizing(page)
                    && let Some(params) = view.optimization_params(page, cx)
                {
                    view.send(
                        Some(Request::new("optimization.create", params)),
                        window,
                        cx,
                    );
                }
            }));
        let there = self.host.remote();
        card.child(form::repository_field(&form.repository, there, cx))
            .child(copy::label("opt-goal", text(cx, "workflows.goal")))
            .child(Textarea::new(&self.goal).h(rems(5.)))
            .child(commands_field(
                "opt-checks",
                "workflows.implChecks",
                &form.checks,
                cx,
            ))
            .when(commands_missing(&form.checks, &form.setup, cx), |card| {
                card.child(div().text_color(ui::warning()).child(copy::text(
                    "opt-need-check",
                    text(cx, "workflows.implNeedCheck"),
                )))
            })
            .child(commands_field(
                "opt-setup",
                "workflows.implSetup",
                &form.setup,
                cx,
            ))
            .child(commands_field(
                "opt-protect",
                "workflows.optProtect",
                &form.protect,
                cx,
            ))
            .child(labelled("opt-bench", "workflows.optBench", &form.benchmark))
            .child(note("opt-format", "workflows.optFormat").text_color(ui::muted()))
            .child(
                note("opt-example", "workflows.optExample")
                    .font_family(ui::mono())
                    .text_color(ui::muted()),
            )
            .when(extras, |card| {
                card.child(labelled("opt-same", "workflows.optSame", &form.same_output))
            })
            .child(
                h_flex()
                    .flex_wrap()
                    .items_end()
                    .gap_2()
                    .child(labelled("opt-unit", "workflows.optUnit", &form.unit))
                    .child(
                        v_flex()
                            .gap_1()
                            .child(copy::label("opt-better", text(cx, "workflows.optBetter")))
                            .child(
                                h_flex()
                                    .gap_2()
                                    .child(choice(
                                        "opt-lower",
                                        text(cx, "workflows.optLower"),
                                        !form.higher,
                                        higher,
                                        false,
                                    ))
                                    .child(choice(
                                        "opt-higher",
                                        text(cx, "workflows.optHigher"),
                                        form.higher,
                                        higher,
                                        true,
                                    )),
                            ),
                    ),
            )
            .child(
                h_flex()
                    .flex_wrap()
                    .items_end()
                    .gap_2()
                    .child(labelled("opt-runs", "workflows.optRuns", &form.runs))
                    .child(labelled("opt-noise", "workflows.optNoise", &form.noise)),
            )
            .child(copy::label("opt-where", text(cx, "workflows.optWhere")))
            .child(
                h_flex()
                    .flex_wrap()
                    .gap_2()
                    .child(choice(
                        "opt-local",
                        self.here(cx),
                        !form.remote,
                        remote,
                        false,
                    ))
                    .child(choice(
                        "opt-remote",
                        text(cx, "workflows.optRemote"),
                        form.remote,
                        remote,
                        true,
                    )),
            )
            .when(form.remote, |card| {
                let card = card.child(labelled("opt-host", "workflows.optHost", &form.host));
                if !extras {
                    let said = match self.host.name(cx) {
                        Some(machine) => {
                            text(cx, "workflows.optRemoteNoteThere").replace("{machine}", &machine)
                        }
                        None => text(cx, "workflows.optRemoteNote"),
                    };
                    return card.child(
                        div()
                            .min_w_0()
                            .debug_selector(|| "opt-remote-note".into())
                            .text_color(ui::warning())
                            .child(copy::text("opt-remote-note-text", said)),
                    );
                }
                let note =
                    text(cx, "workflows.optRemoteNoteHost").replace("{where}", &self.here(cx));
                card.child(
                    div()
                        .min_w_0()
                        .debug_selector(|| "opt-remote-note-host".into())
                        .text_color(ui::warning())
                        .child(copy::text("opt-remote-note-host-text", note)),
                )
                .child(copy::label(
                    "opt-checks-where",
                    text(cx, "workflows.optChecksWhere"),
                ))
                .child(
                    h_flex()
                        .flex_wrap()
                        .gap_2()
                        .child(choice(
                            "opt-checks-there",
                            text(cx, "workflows.optChecksThere"),
                            !form.checks_here,
                            checks_here,
                            false,
                        ))
                        .child(choice(
                            "opt-checks-here",
                            text(cx, "workflows.optChecksHere").replace("{where}", &self.here(cx)),
                            form.checks_here,
                            checks_here,
                            true,
                        )),
                )
            })
            .when(params.is_none() && filled, |card| {
                card.child(note("opt-invalid", "workflows.optInvalid").text_color(ui::warning()))
            })
            .child(
                h_flex().flex_wrap().gap_2().child(start).child(
                    div()
                        .flex_1()
                        .min_w(rems(12.))
                        .child(copy::text("opt-pinned", text(cx, "workflows.implPinned"))),
                ),
            )
    }

    /// A decision is sent only for what the current snapshot still asks, and an
    /// approval or another round only for the offer that was shown. A
    /// transport `retry` repeats the stored request.
    pub(super) fn optimization_current(&self, request: &Request, retry: bool) -> bool {
        let Some((s, _)) = self.page.as_ref().and_then(|p| p.detail.as_ref()) else {
            return false;
        };
        let params = &request.params;
        if self.selected.as_ref() != Some(&s.id) || params["id"] != s.id {
            return false;
        }
        let o = &s.optimization;
        let listed = || s.pick_list().is_some_and(|shown| params["list"] == shown);
        let offered =
            || params["commit"] == o["offer"]["commit"] && params["checks"] == o["offer"]["checks"];
        let shown = |ticket: Option<Ticket>| ticket.is_some() && (retry || self.pending == ticket);
        match request.method.as_str() {
            "optimization.pick" => {
                listed()
                    && list(&params["proposals"])
                        .iter()
                        .all(|id| list(&o["proposals"]).iter().any(|p| p["id"] == *id))
            }
            "optimization.send_back" => listed(),
            "optimization.approve" => offered() && shown(s.opt_approvable()),
            "optimization.round" => offered() && more_rounds(o) && shown(s.opt_offer()),
            // Only objections take a comment, or can be left behind.
            "optimization.retry" => s.opt_question().is_some_and(|q| {
                params["question"] == q.id && (params["feedback"].is_null() || q.kind == "unclean")
            }),
            "optimization.skip" => s
                .opt_question()
                .is_some_and(|q| params["question"] == q.id && q.kind == "unclean"),
            _ => false,
        }
    }

    /// The request a footer button stands for, if it may be pressed.
    pub(super) fn optimization_decision(&self, method: &str, cx: &App) -> Option<Request> {
        let (s, _) = self.page.as_ref()?.detail.as_ref()?;
        let o = &s.optimization;
        let mut params = json!({"id":s.id});
        let comment = self.optimization.comment_text(cx);
        match method {
            "optimization.pick" => {
                let picked: Vec<&Value> = list(&o["proposals"])
                    .iter()
                    .map(|p| &p["id"])
                    .filter(|id| {
                        id.as_str()
                            .is_some_and(|id| self.optimization.picked.contains(id))
                    })
                    .collect();
                params["list"] = s.pick_list()?.into();
                params["proposals"] = json!(picked);
            }
            "optimization.send_back" => {
                params["list"] = s.pick_list()?.into();
                if !valid_feedback(&comment) {
                    return None;
                }
                params["feedback"] = comment.into();
            }
            "optimization.approve" => {
                if !self
                    .optimization
                    .diff
                    .has(&s.id, field(&o["offer"], "commit"))
                {
                    return None;
                }
                params["commit"] = o["offer"]["commit"].clone();
                params["checks"] = o["offer"]["checks"].clone();
            }
            "optimization.round" => {
                params["commit"] = o["offer"]["commit"].clone();
                params["checks"] = o["offer"]["checks"].clone();
                if !comment.trim().is_empty() {
                    if !valid_feedback(&comment) {
                        return None;
                    }
                    params["feedback"] = comment.into();
                }
            }
            "optimization.retry" => {
                let question = s.opt_question()?;
                if question.kind == "unclean" && !comment.trim().is_empty() {
                    if !valid_feedback(&comment) {
                        return None;
                    }
                    params["feedback"] = comment.into();
                }
                params["question"] = question.id.into();
            }
            "optimization.skip" => params["question"] = s.opt_question()?.id.into(),
            _ => return None,
        }
        let request = Request::new(method, params);
        (self.poll_error.is_none() && self.optimization_current(&request, false)).then_some(request)
    }

    /// Said on a run that builds a change: another run drives it.
    pub(super) fn child_of(&self, s: &Snapshot, cx: &Context<Self>) -> Option<Div> {
        if !s.builds_change() {
            return None;
        }
        let change = literal(field(&s.implementation["parent"], "changeId"));
        let said = if change.is_empty() {
            text(cx, "workflows.optChild")
        } else {
            text(cx, "workflows.optChildChange").replace("{id}", &change)
        };
        let block = v_flex().gap_1().min_w_0().child(
            div()
                .debug_selector(|| "opt-child-note".into())
                .text_color(ui::warning())
                .child(copy::text("opt-child-note-text", said)),
        );
        let owner = s.parent_run().or_else(|| self.optimization.owner(&s.id));
        let Some(owner) = owner.map(str::to_owned) else {
            return Some(block);
        };
        Some(
            block.child(
                h_flex().child(
                    ActionButton::new("opt-parent")
                        .copyable()
                        .small()
                        .debug_selector(|| "opt-parent".into())
                        .label(text(cx, "workflows.optParent"))
                        .on_click(cx.listener(move |view, _, _, cx| {
                            view.open_run(owner.clone(), cx);
                        })),
                ),
            ),
        )
    }
}

/// A run has a few rounds; the last one can only be approved.
fn more_rounds(o: &Value) -> bool {
    match (o["round"].as_u64(), o["maxRounds"].as_u64()) {
        (Some(round), Some(max)) => round < max,
        _ => true,
    }
}
