//! Implementation runs: the launcher, what is read beside the snapshot, and
//! the requests a person's decisions become.
use super::diff::{Merged, Source};
use super::*;
use crate::platform::workflows::{
    offers_bench_extras, offers_check_host, offers_fixes, offers_implementation,
    offers_optimization,
};
use crate::shared::{button::ActionButton, language::text, ui};
use gentle_core::workflows::{field, fix::with_check_host, implementation::*, list, literal};
use gpui_kit::component::input::{Input, InputState, Textarea};
use gpui_kit::component::{Selectable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use std::collections::{BTreeMap, BTreeSet};

mod run;

/// Turn records counted so far; `after` is the last one seen.
#[derive(Clone)]
pub(super) struct Turns {
    pub id: String,
    pub after: u64,
    pub count: u64,
}

impl Turns {
    fn read(method: &str, id: &str, seen: Option<Turns>) -> Result<Self, Error> {
        let mut turns = seen.filter(|t| t.id == id).unwrap_or(Turns {
            id: id.into(),
            after: 0,
            count: 0,
        });
        loop {
            let page: Value = call(
                method,
                json!({"id":id,"after":turns.after,"limit":200,"kind":"turn"}),
            )?;
            for record in page["records"].as_array().ok_or(Error::Invalid)? {
                // Never count a record twice, whatever the service answers.
                let n = record["n"].as_u64().filter(|n| *n > turns.after);
                turns.after = n.ok_or(Error::Invalid)?;
                turns.count += u64::from(record["kind"] == "turn");
            }
            if page["next"].is_null() {
                return Ok(turns);
            }
            if page["next"].as_u64() != Some(turns.after) {
                return Err(Error::Invalid);
            }
        }
    }
}

/// The analysts' turns, and those of every run that builds a change.
fn optimization_turns(s: &Snapshot, reads: &mut BTreeMap<String, Turns>) -> Result<u64, Error> {
    let o = &s.optimization;
    let mut builds: Vec<&str> = list(&o["changes"])
        .iter()
        .chain([&o["current"]])
        .map(|change| field(change, "run"))
        .filter(|run| !run.is_empty())
        .collect();
    builds.sort_unstable();
    builds.dedup();
    let runs = std::iter::once(("optimization.records", s.id.as_str())).chain(
        builds
            .into_iter()
            .map(|run| ("implementation.records", run)),
    );
    let mut total = 0;
    for (method, run) in runs {
        let turns = Turns::read(method, run, reads.get(run).cloned())?;
        total += turns.count;
        reads.insert(run.to_owned(), turns);
    }
    Ok(total)
}

/// What a custom template revision is for.
#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Implementation,
    LocalReview,
    Optimization,
    Planning,
    PullRequest,
    Publish,
    Other,
}

/// The workflows with no built-in template: what a new service lacks.
const IMPORTS: [(Kind, &str, &str); 4] = [
    (
        Kind::Planning,
        "import-missing-planning",
        "workflows.importPlanning",
    ),
    (
        Kind::LocalReview,
        "import-missing-local-review",
        "workflows.importLocal",
    ),
    (
        Kind::PullRequest,
        "import-missing-pr-review",
        "workflows.importPr",
    ),
    (
        Kind::Publish,
        "import-missing-push-pr",
        "workflows.importPush",
    ),
];

/// What a page needs from the service beyond the snapshot.
#[derive(Clone, Default)]
pub(super) struct Service {
    pub implementation: bool,
    /// Fix rounds, review branches and base commits.
    pub fixes: bool,
    /// Setup and checks on an ssh host.
    pub check_host: bool,
    /// Benchmark optimization runs.
    pub optimization: bool,
    /// Their same-output command and checks kept on this machine.
    pub bench_extras: bool,
    pub turns: Option<Turns>,
    /// Turns of a benchmark optimization run and the runs building for it.
    pub agent_turns: Option<u64>,
    /// Cursors behind `agent_turns`, one per run.
    reads: BTreeMap<String, Turns>,
    /// Custom revisions already read, which never change.
    templates: BTreeMap<(String, u64), Kind>,
}

impl Service {
    pub fn load(
        catalog: &[Revision],
        template: &Template,
        detail: Option<&Snapshot>,
        seen: Service,
    ) -> Self {
        let implementation = offers_implementation();
        let mut templates = seen.templates;
        for revision in catalog.iter().filter(|r| implementation && !r.builtin) {
            let key = (revision.slug.clone(), revision.version);
            // A revision that cannot be read now is asked again at the next poll.
            if !templates.contains_key(&key)
                && let Ok(template) = call::<Template>("templates.get", json!(revision))
            {
                let kind = if template.implementation == true {
                    Kind::Implementation
                } else if template.local_review() {
                    Kind::LocalReview
                } else if template.optimization == true {
                    Kind::Optimization
                } else if template.planning {
                    Kind::Planning
                } else if template.repository == "pull-request" {
                    Kind::PullRequest
                } else if template.nodes.iter().any(|n| n.r#type == "publish") {
                    Kind::Publish
                } else {
                    Kind::Other
                };
                templates.insert(key, kind);
            }
        }
        // Asked only where it matters; a fix run on screen is its own proof.
        let fixes = detail.is_some_and(|s| s.fix_of().is_some())
            || implementation
                && (template.local_review() || detail.is_some_and(Snapshot::local))
                && offers_fixes();
        let mut reads = seen.reads;
        let agent_turns = detail
            .filter(|s| s.optimization.is_object())
            .and_then(|s| optimization_turns(s, &mut reads).ok());
        let optimization = offers_optimization();
        Self {
            implementation,
            fixes,
            check_host: implementation && offers_check_host(),
            optimization,
            bench_extras: optimization && offers_bench_extras(),
            turns: detail
                .filter(|s| s.implementation.is_object())
                .and_then(|s| Turns::read("implementation.records", &s.id, seen.turns).ok()),
            agent_turns,
            reads,
            templates,
        }
    }

    fn of_kind<'a>(
        &'a self,
        catalog: &'a [Revision],
        kind: Kind,
    ) -> impl Iterator<Item = &'a Revision> {
        catalog
            .iter()
            .filter(move |r| self.templates.get(&(r.slug.clone(), r.version)) == Some(&kind))
    }

    /// The imported Implementation template, which stands for the built-in one.
    pub fn imported<'a>(&'a self, catalog: &'a [Revision]) -> Option<&'a Revision> {
        self.of_kind(catalog, Kind::Implementation).next()
    }

    /// The imported benchmark optimization template, which stands for the
    /// built-in graph.
    pub fn imported_optimization<'a>(&'a self, catalog: &'a [Revision]) -> Option<&'a Revision> {
        self.of_kind(catalog, Kind::Optimization).next()
    }

    pub fn builtin_optimization(&self, catalog: &[Revision]) -> bool {
        self.optimization && self.imported_optimization(catalog).is_none()
    }

    /// The Local review template, the one under its own name first.
    pub fn local_review<'a>(&'a self, catalog: &'a [Revision]) -> Option<&'a Revision> {
        let mut found = self.of_kind(catalog, Kind::LocalReview);
        self.of_kind(catalog, Kind::LocalReview)
            .find(|r| r.slug == "local-review")
            .or_else(|| found.next())
    }

    /// The workflows still to be imported, as (test id, name). Empty while
    /// some revision has not been read, so nothing is called missing by guess.
    pub fn missing_imports(&self, catalog: &[Revision]) -> Vec<(&'static str, &'static str)> {
        let read =
            |r: &Revision| r.builtin || self.templates.contains_key(&(r.slug.clone(), r.version));
        if !self.implementation || !catalog.iter().all(read) {
            return Vec::new();
        }
        IMPORTS
            .iter()
            .filter(|(kind, ..)| self.of_kind(catalog, *kind).next().is_none())
            .map(|(_, id, name)| (*id, *name))
            .collect()
    }

    /// The built-in graph is offered while no imported template stands for it.
    pub fn builtin(&self, catalog: &[Revision]) -> bool {
        self.implementation && self.imported(catalog).is_none()
    }
}

/// Where setup and checks run: here, or on an ssh host.
pub(super) struct CheckPlace {
    remote: bool,
    pub host: Entity<InputState>,
}

impl CheckPlace {
    pub fn new(window: &mut Window, cx: &mut Context<WorkflowsView>) -> Self {
        let host = cx.new(|cx| InputState::new(window, cx));
        cx.subscribe(&host, |_, _, _: &InputEvent, cx| cx.notify())
            .detach();
        Self {
            remote: false,
            host,
        }
    }

    /// The host to send: `None` for this computer, or for a service that
    /// takes none, whatever was chosen before.
    pub fn chosen(&self, offered: bool, cx: &App) -> Option<String> {
        (offered && self.remote).then(|| self.host.read(cx).value().to_string())
    }
}

/// "Run checks on": this computer, or an ssh host.
pub(super) fn check_place_field(
    prefix: &'static str,
    place: &CheckPlace,
    slot: fn(&mut WorkflowsView) -> Option<&mut CheckPlace>,
    cx: &Context<WorkflowsView>,
) -> Div {
    let choice = |part: &str, label: String, remote: bool| {
        let id = format!("{prefix}-where-{part}");
        let selector = id.clone();
        ActionButton::new(SharedString::from(id))
            .small()
            .debug_selector(move || selector.clone())
            .selected(place.remote == remote)
            .label(label)
            .on_click(cx.listener(move |view, _, _, cx| {
                if let Some(place) = slot(view) {
                    place.remote = remote;
                    cx.notify();
                }
            }))
    };
    let selected = |part: &str| {
        let selector = format!("{prefix}-where-{part}");
        div().min_w_0().debug_selector(move || selector.clone())
    };
    let here = if cfg!(target_os = "macos") {
        "workflows.optHereMac"
    } else {
        "workflows.optHere"
    };
    let block = v_flex()
        .gap_1()
        .min_w_0()
        .child(ui::section_label(text(cx, "workflows.checksOn")))
        .child(
            h_flex()
                .flex_wrap()
                .gap_2()
                .child(choice("here", text(cx, here), false))
                .child(choice("ssh", text(cx, "workflows.optRemote"), true)),
        );
    if !place.remote {
        return block;
    }
    let label = text(cx, "workflows.optHost");
    let typed = place.host.read(cx).value();
    let invalid = !typed.trim().is_empty() && with_check_host(json!({}), Some(&typed)).is_none();
    block
        .child(ui::section_label(label.clone()))
        .child(
            selected("host")
                .id(SharedString::from(format!("{prefix}-where-host")))
                .aria_label(label)
                .child(Input::new(&place.host)),
        )
        .when(invalid, |block| {
            block.child(
                selected("invalid")
                    .text_color(ui::warning())
                    .child(text(cx, "workflows.checksOnInvalid")),
            )
        })
        .child(
            selected("note")
                .text_color(ui::warning())
                .child(text(cx, "workflows.checksOnNote")),
        )
}

pub(super) struct LaunchForm {
    pub place: CheckPlace,
    pub repository: Entity<gpui_kit::component::input::InputState>,
    pub checks: Entity<TextareaState>,
    pub setup: Entity<TextareaState>,
}

const DIFF: Source = Source {
    method: "implementation.diff",
    names_commit: true,
    slot: |view| &mut view.implementation.diff,
    ids: [
        "impl-diff",
        "impl-diff-prev",
        "impl-diff-next",
        "impl-diff-error",
        "impl-diff-retry",
    ],
};

#[derive(Default)]
pub(super) struct Implementation {
    /// The built-in graph is selected in the launcher.
    pub chosen: bool,
    pub form: Option<LaunchForm>,
    planning: Option<String>,
    /// Completed runs already asked: whether each is a finished Planning run.
    plans: BTreeMap<String, bool>,
    plans_task: Option<Task<()>>,
    run: String,
    pub comment: Option<Entity<TextareaState>>,
    question: String,
    /// The goal of the Local review of a fix run's result, while confirming it.
    result: Option<Entity<gpui_kit::component::input::InputState>>,
    diff: Merged,
    open: BTreeSet<usize>,
}

pub(super) fn textarea(
    rows: usize,
    window: &mut Window,
    cx: &mut Context<WorkflowsView>,
) -> Entity<TextareaState> {
    let field = cx.new(|cx| TextareaState::new(window, cx).auto_grow(rows, 8));
    cx.subscribe(&field, |_, _, event: &InputEvent, cx| {
        if matches!(event, InputEvent::Change) {
            cx.notify();
        }
    })
    .detach();
    field
}

impl Implementation {
    fn prepare_launcher(
        &mut self,
        runs: &[Summary],
        workspace: &str,
        window: &mut Window,
        cx: &mut Context<WorkflowsView>,
    ) {
        if self.form.is_none() {
            let repository =
                cx.new(|cx| InputState::new(window, cx).default_value(literal(workspace)));
            cx.subscribe(&repository, |_, _, _: &InputEvent, cx| cx.notify())
                .detach();
            self.form = Some(LaunchForm {
                repository,
                checks: textarea(2, window, cx),
                setup: textarea(1, window, cx),
                place: CheckPlace::new(window, cx),
            });
        }
        let unknown: Vec<String> = runs
            .iter()
            .filter(|r| r.status == "completed" && !self.plans.contains_key(&r.id))
            .map(|r| r.id.clone())
            .collect();
        if self.plans_task.is_some() || unknown.is_empty() {
            return;
        }
        self.plans_task = Some(cx.spawn(async move |this, cx| {
            let found = cx
                .background_executor()
                .spawn(async move {
                    unknown
                        .into_iter()
                        .filter_map(|id| {
                            match call::<Snapshot>("runs.get", json!({"id":id})) {
                                Ok(run) => Some((run.id == id && run.finished_planning(), id)),
                                // A run this app cannot read is not offered.
                                Err(Error::Invalid) => Some((false, id)),
                                Err(_) => None,
                            }
                        })
                        .map(|(planning, id)| (id, planning))
                        .collect::<Vec<_>>()
                })
                .await;
            _ = this.update(cx, |view, cx| {
                view.implementation.plans_task = None;
                // Only news redraws, so a failing service is asked again at the next poll.
                if !found.is_empty() {
                    view.implementation.plans.extend(found);
                    cx.notify();
                }
            });
        }));
    }

    /// Follow the selected run: its comment box and the offered diff.
    pub fn prepare(&mut self, s: &Snapshot, window: &mut Window, cx: &mut Context<WorkflowsView>) {
        if self.run != s.id {
            self.run = s.id.clone();
            self.comment = None;
            self.question.clear();
            self.diff = Merged::default();
            self.open.clear();
            self.result = None;
        }
        if !s.implementation.is_object() {
            return;
        }
        let comment = self.comment.get_or_insert_with(|| textarea(2, window, cx));
        // What was written for one question does not answer the next.
        if let Some(question) = s.question()
            && question.id != self.question
        {
            if !self.question.is_empty() {
                comment.update(cx, |field, cx| field.set_value("", window, cx));
            }
            self.question = question.id;
        }
        if s.offer().is_some() && !s.builds_change() {
            let commit = field(&s.implementation["offer"], "commit");
            if self.diff.key.0 != s.id || self.diff.key.1 != commit {
                self.diff.load(&DIFF, (s.id.clone(), commit.into()), cx);
            }
        }
    }

    /// The offered commit's diff has been read and is on screen.
    fn diff_read(&self, s: &Snapshot) -> bool {
        self.diff
            .has(&s.id, field(&s.implementation["offer"], "commit"))
    }

    /// `answering`: the run shown has the comment box.
    pub fn typing(&self, answering: bool, window: &Window, cx: &App) -> bool {
        self.form.as_ref().is_some_and(|f| {
            f.repository.read(cx).focus_handle(cx).is_focused(window)
                || [&f.checks, &f.setup]
                    .iter()
                    .any(|f| f.read(cx).focus_handle(cx).is_focused(window))
                || f.place.host.read(cx).focus_handle(cx).is_focused(window)
        }) || self
            .result
            .as_ref()
            .is_some_and(|goal| goal.read(cx).focus_handle(cx).is_focused(window))
            || answering
                && self
                    .comment
                    .as_ref()
                    .is_some_and(|c| c.read(cx).focus_handle(cx).is_focused(window))
    }

    fn comment_text(&self, cx: &App) -> String {
        self.comment
            .as_ref()
            .map(|c| c.read(cx).value().to_string())
            .unwrap_or_default()
    }
}

impl WorkflowsView {
    pub(super) fn builtin_chosen(&self, page: &Page) -> bool {
        self.implementation.chosen && page.service.builtin(&page.catalog)
    }

    /// The launcher starts an Implementation run.
    pub(super) fn implementing(&self, page: &Page) -> bool {
        self.builtin_chosen(page)
            || page.template.implementation == true && !self.bench_chosen(page)
    }

    pub(super) fn implementation_option(&self, cx: &Context<Self>) -> ActionButton {
        ActionButton::new("workflow-implementation")
            .small()
            .debug_selector(|| "workflow-implementation".into())
            .selected(self.implementation.chosen)
            .label(text(cx, "workflows.implName"))
            .on_click(cx.listener(|view, _, _, cx| {
                view.implementation.chosen = true;
                view.optimization.chosen = false;
                cx.notify();
            }))
    }

    pub(super) fn prepare_implementation_launcher(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(page) = &self.page
            && self.implementing(page)
        {
            self.implementation
                .prepare_launcher(&page.runs, &self.workspace, window, cx);
        }
    }

    /// `implementation.create` as filled in, while it can be accepted.
    fn implementation_params(&self, page: &Page, cx: &App) -> Option<Value> {
        let form = self.implementation.form.as_ref()?;
        let planning = self
            .implementation
            .planning
            .as_deref()
            .filter(|id| page.runs.iter().any(|r| r.id == *id));
        let imported = (page.template.implementation == true && !self.builtin_chosen(page))
            .then_some((page.revision.slug.as_str(), page.revision.version));
        let params = create_params(
            &self.goal.read(cx).value(),
            &form.repository.read(cx).value(),
            &form.checks.read(cx).value(),
            &form.setup.read(cx).value(),
            planning,
            imported,
        )?;
        let host = form.place.chosen(page.service.check_host, cx);
        with_check_host(params, host.as_deref())
    }

    pub(super) fn implementation_launcher(
        &self,
        page: &Page,
        options: Div,
        cx: &Context<Self>,
    ) -> Div {
        let card = ui::card()
            .gap_2()
            .p_3()
            .flex_none()
            .debug_selector(|| "impl-form".into())
            .child(ui::section_label(text(cx, "workflows.template")))
            .child(options)
            .child(
                div()
                    .text_color(ui::muted())
                    .child(text(cx, "workflows.implAbout")),
            )
            .child(
                div()
                    .debug_selector(|| "impl-access".into())
                    .text_color(ui::warning())
                    .child(text(cx, "workflows.implAccess")),
            );
        let Some(form) = &self.implementation.form else {
            return card;
        };
        let mut plans = h_flex().flex_wrap().gap_2().child(
            ActionButton::new("impl-plan-none")
                .small()
                .debug_selector(|| "impl-plan-none".into())
                .selected(self.implementation.planning.is_none())
                .label(text(cx, "workflows.implNoPlanning"))
                .on_click(cx.listener(|view, _, _, cx| {
                    view.implementation.planning = None;
                    cx.notify();
                })),
        );
        let finished = page
            .runs
            .iter()
            .filter(|r| self.implementation.plans.get(&r.id) == Some(&true));
        for (i, run) in finished.enumerate() {
            let id = run.id.clone();
            let goal = literal(run.goal.lines().next().unwrap_or_default());
            let label = if goal.chars().count() > 40 {
                format!("{}…", goal.chars().take(40).collect::<String>())
            } else {
                goal
            };
            plans = plans.child(
                ActionButton::new(("impl-plan", i))
                    .small()
                    .debug_selector(move || format!("impl-plan-{i}"))
                    .selected(self.implementation.planning.as_ref() == Some(&id))
                    .label(label)
                    .on_click(cx.listener(move |view, _, _, cx| {
                        view.implementation.planning = Some(id.clone());
                        cx.notify();
                    })),
            );
        }
        let params = self.implementation_params(page, cx);
        let disabled = params.is_none()
            || self.poll_error.is_some()
            || self.sending
            || self.failure.is_some()
            || self.choice.as_ref() != Some(&page.revision);
        let start = ActionButton::new("workflow-start")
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
                    && view.implementing(page)
                    && let Some(params) = view.implementation_params(page, cx)
                {
                    view.send(
                        Some(Request::new("implementation.create", params)),
                        window,
                        cx,
                    );
                }
            }));
        let need_check = commands_missing(&form.checks, &form.setup, cx);
        card.child(form::repository_field(&form.repository, cx))
            .child(ui::section_label(text(cx, "workflows.goal")))
            .child(Textarea::new(&self.goal).h(rems(6.)))
            .child(commands_field(
                "impl-checks",
                "workflows.implChecks",
                &form.checks,
                cx,
            ))
            .when(need_check, |card| {
                card.child(
                    div()
                        .debug_selector(|| "impl-need-check".into())
                        .text_color(ui::warning())
                        .child(text(cx, "workflows.implNeedCheck")),
                )
            })
            .child(commands_field(
                "impl-setup",
                "workflows.implSetup",
                &form.setup,
                cx,
            ))
            .when(page.service.check_host, |card| {
                card.child(check_place_field(
                    "impl",
                    &form.place,
                    |v| v.implementation.form.as_mut().map(|f| &mut f.place),
                    cx,
                ))
            })
            .child(ui::section_label(text(cx, "workflows.implPlanning")))
            .child(plans)
            .child(
                h_flex().flex_wrap().gap_2().child(start).child(
                    div()
                        .flex_1()
                        .min_w(rems(12.))
                        .child(text(cx, "workflows.implPinned")),
                ),
            )
    }

    /// A decision is sent only for what the current snapshot still asks, and an
    /// approval or a send-back only for the offer that was shown. A transport
    /// `retry` repeats the stored request, which was already decided.
    pub(super) fn implementation_current(&self, request: &Request, retry: bool) -> bool {
        let Some((s, _)) = self.page.as_ref().and_then(|p| p.detail.as_ref()) else {
            return false;
        };
        let params = &request.params;
        if self.selected.as_ref() != Some(&s.id) || params["id"] != s.id {
            return false;
        }
        let offer = &s.implementation["offer"];
        let same = params["commit"] == offer["commit"] && params["checks"] == offer["checks"];
        let shown = |ticket: Option<Ticket>| retry || ticket.is_some() && self.pending == ticket;
        match request.method.as_str() {
            "implementation.approve" => same && s.approvable().is_some() && shown(s.approvable()),
            "implementation.send_back" => same && s.offer().is_some() && shown(s.offer()),
            "implementation.retry" => s.question().is_some_and(|q| params["question"] == q.id),
            _ => false,
        }
    }

    /// The request a footer button stands for, if it may be pressed.
    fn decision(&self, method: &str, cx: &App) -> Option<Request> {
        let (s, _) = self.page.as_ref()?.detail.as_ref()?;
        let offer = &s.implementation["offer"];
        let mut params = json!({"id":s.id});
        match method {
            "implementation.approve" => {
                if !self.implementation.diff_read(s) {
                    return None;
                }
                params["commit"] = offer["commit"].clone();
                params["checks"] = offer["checks"].clone();
            }
            "implementation.send_back" => {
                let feedback = self.implementation.comment_text(cx);
                if !valid_feedback(&feedback) {
                    return None;
                }
                params["commit"] = offer["commit"].clone();
                params["checks"] = offer["checks"].clone();
                params["feedback"] = feedback.into();
            }
            "implementation.retry" => {
                let question = s.question()?;
                let feedback = self.implementation.comment_text(cx);
                // A service failure takes no comment.
                if question.kind != "service" && !feedback.trim().is_empty() {
                    if !valid_feedback(&feedback) {
                        return None;
                    }
                    params["feedback"] = feedback.into();
                }
                params["question"] = question.id.into();
            }
            _ => return None,
        }
        let request = Request::new(method, params);
        (self.poll_error.is_none() && self.implementation_current(&request, false))
            .then_some(request)
    }
}

/// Command lines, one per row.
pub(super) fn commands_field(
    id: &'static str,
    key: &'static str,
    state: &Entity<TextareaState>,
    cx: &App,
) -> Div {
    let label = text(cx, key);
    v_flex()
        .gap_1()
        .min_w_0()
        .child(ui::section_label(label.clone()))
        .child(
            div()
                .id(id)
                .aria_label(label)
                .debug_selector(move || id.into())
                .font_family(ui::mono())
                .child(Textarea::new(state).w_full()),
        )
}

pub(super) fn commands_missing(
    checks: &Entity<TextareaState>,
    setup: &Entity<TextareaState>,
    cx: &App,
) -> bool {
    let checks = commands(&checks.read(cx).value()).len();
    checks == 0 || checks + commands(&setup.read(cx).value()).len() > 32
}
