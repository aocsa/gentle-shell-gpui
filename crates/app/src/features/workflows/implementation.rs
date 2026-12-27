//! Implementation runs: the launcher, what is read beside the snapshot, and
//! the requests a person's decisions become.
use super::checks::Filled;
use super::diff::{Merged, Source};
use super::*;
use crate::platform::workflows::{Offers, Target, call_all, call_on, decode};
use crate::shared::{button::ActionButton, copy, language::text, ui};
use gentle_core::workflows::{
    field, fix::with_check_host, implementation::*, list, literal, next::always_passes,
    sidebar::Kind,
};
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
    fn after(id: &str, seen: Option<&Turns>) -> Self {
        seen.filter(|t| t.id == id).cloned().unwrap_or(Turns {
            id: id.into(),
            after: 0,
            count: 0,
        })
    }

    /// What asks for its next page.
    fn params(&self) -> Value {
        json!({"id":self.id,"after":self.after,"limit":200,"kind":"turn"})
    }

    /// Count `page`, the answer to [`Self::params`], and those after it.
    fn read(
        mut self,
        target: &Target,
        method: &str,
        mut page: Result<Value, Error>,
    ) -> Result<Self, Error> {
        loop {
            let read = page?;
            for record in read["records"].as_array().ok_or(Error::Invalid)? {
                // Never count a record twice, whatever the service answers.
                let n = record["n"].as_u64().filter(|n| *n > self.after);
                self.after = n.ok_or(Error::Invalid)?;
                self.count += u64::from(record["kind"] == "turn");
            }
            if read["next"].is_null() {
                return Ok(self);
            }
            if read["next"].as_u64() != Some(self.after) {
                return Err(Error::Invalid);
            }
            page = call_on(target, method, self.params());
        }
    }
}

/// Where the records of a run's turns are: its own, and for an optimization
/// those of every run that builds a change.
pub(super) fn record_runs(s: &Snapshot) -> Vec<(&'static str, String)> {
    if s.implementation.is_object() {
        return vec![("implementation.records", s.id.clone())];
    }
    if !s.optimization.is_object() {
        return Vec::new();
    }
    let o = &s.optimization;
    let mut builds: Vec<&str> = list(&o["changes"])
        .iter()
        .chain([&o["current"]])
        .map(|change| field(change, "run"))
        .filter(|run| !run.is_empty())
        .collect();
    builds.sort_unstable();
    builds.dedup();
    std::iter::once(("optimization.records", s.id.clone()))
        .chain(
            builds
                .into_iter()
                .map(|run| ("implementation.records", run.to_owned())),
        )
        .collect()
}

/// The workflows with no built-in template: what a new service lacks.
const IMPORTS: [(Kind, &str, &str); 4] = [
    (
        Kind::Planning,
        "import-missing-planning",
        "workflows.start.plan.name",
    ),
    (
        Kind::LocalReview,
        "import-missing-local-review",
        "workflows.start.branch.name",
    ),
    (
        Kind::PullRequest,
        "import-missing-pr-review",
        "workflows.start.pull.name",
    ),
    (
        Kind::Publish,
        "import-missing-push-pr",
        "workflows.start.push.name",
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
    /// Their own names and the ids of their steps, for the cards.
    shapes: BTreeMap<(String, u64), Shape>,
}

/// A template's own name, when it has one, and the ids of its steps.
pub(super) type Shape = (Option<String>, Vec<String>);

impl Service {
    /// What it offers, without any run's turns.
    pub fn form(&self) -> Self {
        Self {
            turns: None,
            agent_turns: None,
            reads: BTreeMap::new(),
            ..self.clone()
        }
    }

    /// The cursor of `id`'s records: its own when it is the run shown, else
    /// that of a run building for the one shown.
    fn cursor(&self, shown: &str, id: &str) -> Turns {
        let own = self.turns.as_ref().filter(|_| shown == id);
        Turns::after(id, own.or_else(|| self.reads.get(id)))
    }

    /// What asks for the next records of `id`.
    pub fn page_params(&self, shown: &str, id: &str) -> Value {
        self.cursor(shown, id).params()
    }

    pub fn knows(&self, revision: &Revision) -> bool {
        self.templates
            .contains_key(&(revision.slug.clone(), revision.version))
    }

    pub fn learn_kind(&mut self, revision: &Revision, template: &Template) {
        let key = (revision.slug.clone(), revision.version);
        let shape = (template.name.clone(), template.path_ids());
        self.shapes.insert(key.clone(), shape);
        self.templates.insert(key, template.kind());
    }

    pub fn shape(&self, revision: &Revision) -> Option<&Shape> {
        self.shapes.get(&(revision.slug.clone(), revision.version))
    }

    /// Take what the service offers and count the turns of the run shown;
    /// `pages` were asked beside it.
    pub fn load(
        &mut self,
        target: &Target,
        offers: Offers,
        detail: Option<&Snapshot>,
        mut pages: BTreeMap<String, Result<Value, Error>>,
    ) {
        self.implementation = offers.implementation;
        // A fix run on screen is its own proof.
        self.fixes = detail.is_some_and(|s| s.fix_of().is_some()) || offers.fixes;
        self.check_host = offers.check_host;
        self.optimization = offers.optimization;
        self.bench_extras = offers.bench_extras;

        let reads = detail.map(record_runs).unwrap_or_default();
        let shown = detail.map_or("", |s| s.id.as_str());
        let unread: Vec<_> = reads
            .iter()
            .filter(|(_, id)| !pages.contains_key(id))
            .collect();
        let asked: Vec<_> = unread
            .iter()
            .map(|(method, id)| (*method, self.page_params(shown, id)))
            .collect();
        for ((_, id), page) in unread.into_iter().zip(call_all(target, &asked)) {
            pages.insert(id.clone(), page);
        }
        let mut read = |service: &Service, method: &str, id: &str| {
            let page = pages.remove(id).unwrap_or(Err(Error::Invalid));
            service.cursor(shown, id).read(target, method, page)
        };
        if detail.is_some_and(|s| s.implementation.is_object()) {
            self.turns = read(self, "implementation.records", shown).ok();
            self.agent_turns = None;
            return;
        }
        self.turns = None;
        self.agent_turns = None;
        if reads.is_empty() {
            return;
        }
        let mut total = 0;
        for (method, id) in &reads {
            // A count with a run missing would pass for the whole one.
            let Ok(turns) = read(self, method, id) else {
                return;
            };
            total += turns.count;
            self.reads.insert(id.clone(), turns);
        }
        self.agent_turns = Some(total);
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
    // The machine the service is on, when it isn't this computer.
    there: Option<String>,
    slot: fn(&mut WorkflowsView) -> Option<&mut CheckPlace>,
    cx: &Context<WorkflowsView>,
) -> Div {
    let choice = |part: &str, label: String, remote: bool| {
        let id = format!("{prefix}-where-{part}");
        let selector = id.clone();
        ActionButton::new(SharedString::from(id))
            .copyable()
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
    let here = there.unwrap_or_else(|| {
        text(
            cx,
            if cfg!(target_os = "macos") {
                "workflows.optHereMac"
            } else {
                "workflows.optHere"
            },
        )
    });
    let block = v_flex()
        .gap_1()
        .min_w_0()
        .child(copy::label(
            format!("{prefix}-checks-on"),
            text(cx, "workflows.checksOn"),
        ))
        .child(
            h_flex()
                .flex_wrap()
                .gap_2()
                .child(choice("here", here, false))
                .child(choice("ssh", text(cx, "workflows.optRemote"), true)),
        );
    if !place.remote {
        return block;
    }
    let label = text(cx, "workflows.optHost");
    let typed = place.host.read(cx).value();
    let invalid = !typed.trim().is_empty() && with_check_host(json!({}), Some(&typed)).is_none();
    block
        .child(copy::label(format!("{prefix}-host-label"), label.clone()))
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
                    .child(copy::text(
                        format!("{prefix}-invalid"),
                        text(cx, "workflows.checksOnInvalid"),
                    )),
            )
        })
        .child(selected("note").text_color(ui::warning()).child(copy::text(
            format!("{prefix}-note"),
            text(cx, "workflows.checksOnNote"),
        )))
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
    /// The commands the form was given, and for which folder.
    filled: Filled,
    /// The folder the plan is chosen in.
    at: Option<String>,
    /// The plan "Build this plan" chose, the goal it wrote, which names it
    /// while the list of runs has not, and, once shown, the folder it opened
    /// the form for.
    planned: Option<(String, String, Option<String>)>,
    /// The runs were asked for, to list the finished plans.
    listed: bool,
    /// The runs of the form's folder.
    asked: BTreeSet<String>,
    /// Completed runs already asked: whether each is a finished Planning run.
    plans: BTreeMap<String, bool>,
    plans_task: Option<Task<()>>,
    run: String,
    pub comment: Option<Entity<TextareaState>>,
    question: String,
    /// The goal of the Local review of a fix run's result, while confirming it.
    result: Option<Entity<gpui_kit::component::input::InputState>>,
    pub(super) diff: Merged,
    open: BTreeSet<usize>,
    /// Every note of the reviewers was asked for.
    notes: bool,
    /// The list of build files that were not merged is open.
    litter: bool,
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
    /// The finished Planning run a new one builds.
    pub(super) fn plan_with(&mut self, run: &str, goal: &str) {
        self.planning = Some(run.to_owned());
        self.planned = Some((run.to_owned(), goal.to_owned(), None));
    }

    fn prepare_launcher(
        &mut self,
        runs: &[Summary],
        repository: Entity<InputState>,
        window: &mut Window,
        cx: &mut Context<WorkflowsView>,
    ) {
        if self.form.is_none() {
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
            let target = super::place::target(&this, cx);
            let found = cx
                .background_executor()
                .spawn(async move {
                    let Ok(target) = target else {
                        return Vec::new();
                    };
                    let asked: Vec<_> = unknown
                        .iter()
                        .map(|id| ("runs.get", json!({"id":id})))
                        .collect();
                    unknown
                        .into_iter()
                        .zip(call_all(&target, &asked))
                        .filter_map(|(id, answer)| {
                            match decode::<Snapshot>(&target, answer) {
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
            (self.notes, self.litter) = (false, false);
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

    /// The offered change as it was read, without what was cut or withheld.
    pub(super) fn patch(&self) -> Option<SharedString> {
        let (said, _) = self.diff.text.as_ref()?.as_ref().ok()?;
        Some(said.clone())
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

    pub(super) fn prepare_implementation_launcher(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(page) = &self.page else {
            return;
        };
        if !self.implementing(page) {
            self.implementation.listed = false;
            return;
        }
        let folder = self.folder.clone();
        // The plans of the folder it builds in, and of no other project.
        let at = folder.read(cx).value().to_string();
        let from = self.implementation.at.replace(at.clone());
        if from.is_some_and(|from| !self.host.same_folder(&from, &at)) {
            self.implementation.planning = None;
        }
        if let Some((.., of @ None)) = &mut self.implementation.planned {
            *of = Some(at.clone());
        }
        let here = |run: &&Summary| {
            let root = run.root.as_deref();
            root.is_none_or(|root| self.host.same_folder(root, &at))
        };
        let runs: Vec<Summary> = page.runs.iter().filter(here).cloned().collect();
        self.implementation.asked = runs.iter().map(|run| run.id.clone()).collect();
        self.implementation
            .prepare_launcher(&runs, folder, window, cx);
        if let Some(form) = &self.implementation.form {
            let (checks, setup) = (form.checks.clone(), form.setup.clone());
            let mut filled = std::mem::take(&mut self.implementation.filled);
            if filled.moved(&at) {
                self.fill_checks(&at, &mut filled, &checks, &setup, window, cx);
            }
            self.implementation.filled = filled;
        }
        // However it was chosen, the runs are asked for now: the update that
        // brought this form may not have, and nothing else would.
        if !self.implementation.listed && self.selected.is_none() {
            self.implementation.listed = true;
            self.generation += 1;
            self.refresh(cx);
        }
    }

    /// `implementation.create` as filled in, while it can be accepted.
    fn implementation_params(&self, page: &Page, cx: &App) -> Option<Value> {
        let form = self.implementation.form.as_ref()?;
        // What is shown as chosen is what is sent.
        let planning = self.implementation.planning.as_deref();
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

    /// Which finished plan is built, when there is one to choose.
    fn plan_row(&self, page: &Page, cx: &Context<Self>) -> Option<Div> {
        let short = |goal: &str| {
            let goal = literal(goal);
            match goal.chars().count() > 40 {
                true => format!("{}…", goal.chars().take(40).collect::<String>()),
                false => goal,
            }
        };
        let chosen = self.implementation.planning.as_ref();
        let mut plans: Vec<(String, String)> = page
            .runs
            .iter()
            .filter(|r| {
                self.implementation.asked.contains(&r.id)
                    && self.implementation.plans.get(&r.id) == Some(&true)
            })
            .map(|r| {
                let goal = gentle_core::workflows::read::plain_title(&r.goal);
                (r.id.clone(), short(&goal))
            })
            .collect();
        let at = self.folder.read(cx).value();
        if let Some((id, goal, of)) = &self.implementation.planned
            && of.as_ref().is_none_or(|of| self.host.same_folder(of, &at))
            && !plans.iter().any(|(listed, _)| listed == id)
        {
            let said = text(cx, "workflows.next.buildGoal");
            let (before, after) = said.split_once("{title}").unwrap_or_default();
            let title = goal
                .strip_prefix(before)
                .and_then(|rest| rest.strip_suffix(after));
            plans.insert(0, (id.clone(), short(title.unwrap_or(goal))));
        }
        if plans.is_empty() {
            return None;
        }
        let option = |name: String, label: String, plan: Option<String>| {
            let selected = chosen == plan.as_ref();
            let selector = name.clone();
            let mark = name.replace("impl-plan-", "impl-plan-chosen-");
            let button = ActionButton::new(SharedString::from(name))
                .copyable()
                .small()
                .debug_selector(move || selector)
                .selected(selected)
                .label(label)
                .on_click(cx.listener(move |view, _, _, cx| {
                    view.implementation.planning = plan.clone();
                    cx.notify();
                }));
            div()
                .when(selected, |d| d.debug_selector(move || mark))
                .child(button)
        };
        let none = option(
            "impl-plan-none".into(),
            text(cx, "workflows.implNoPlanning"),
            None,
        );
        let each = plans
            .into_iter()
            .enumerate()
            .map(|(i, (id, title))| option(format!("impl-plan-{i}"), title, Some(id)));
        Some(
            v_flex()
                .gap_1()
                .min_w_0()
                .debug_selector(|| "impl-planning".into())
                .child(copy::label(
                    "impl-planning-label",
                    text(cx, "workflows.start.planToBuild"),
                ))
                .child(h_flex().flex_wrap().gap_2().child(none).children(each)),
        )
    }

    pub(super) fn implementation_launcher(
        &self,
        page: &Page,
        chooser: Div,
        cx: &Context<Self>,
    ) -> (Div, Div) {
        let shell = v_flex()
            .flex_none()
            .gap_3()
            .debug_selector(|| "impl-form".into())
            .child(chooser);
        let access = div()
            .debug_selector(|| "impl-access".into())
            .text_color(ui::warning())
            .child(copy::text(
                "impl-access-text",
                text(cx, "workflows.implAccess"),
            ));
        let Some(form) = &self.implementation.form else {
            return (shell.child(access), div());
        };
        let params = self.implementation_params(page, cx);
        let disabled = params.is_none()
            || self.poll_error.is_some()
            || self.sending
            || self.failure.is_some()
            || self.choice.as_ref() != Some(&page.revision);
        let start = self.start_button(disabled, cx).on_click(cx.listener(
            |view, event: &ClickEvent, window, cx| {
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
            },
        ));
        let need_check = commands_missing(&form.checks, &form.setup, cx);
        let details = start::details_card()
            .child(self.goal_field("workflows.goal", 5., cx))
            .child(self.folder_row(cx))
            // It decides what is built, so it comes before how it is checked.
            .children(self.plan_row(page, cx))
            .child(access)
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
                        .child(copy::text(
                            "impl-need-check-text",
                            text(cx, "workflows.implNeedCheck"),
                        )),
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
                    self.host.name(cx),
                    |v| v.implementation.form.as_mut().map(|f| &mut f.place),
                    cx,
                ))
            });
        let start = start::start_row(
            start,
            ("note-agents", "workflows.start.note.agents"),
            None,
            &[
                ("note-private", "workflows.implAbout"),
                ("note-committedWork", "workflows.implPinned"),
            ],
            cx,
        );
        (shell.child(details), start)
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
    pub(super) fn decision(&self, method: &str, cx: &App) -> Option<Request> {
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
        .child(copy::label(format!("{id}-label"), label.clone()))
        .child(
            div()
                .id(id)
                .aria_label(label)
                .debug_selector(move || id.into())
                .font_family(ui::mono())
                .child(Textarea::new(state).w_full()),
        )
        // A check that cannot fail is warned about; it may still be run.
        .children(
            (id.ends_with("-checks")
                && commands(&state.read(cx).value())
                    .iter()
                    .filter_map(|command| command["command"].as_str())
                    .any(always_passes))
            .then(|| {
                div()
                    .debug_selector(move || format!("{id}-passes"))
                    .text_color(ui::warning())
                    .child(copy::text(
                        format!("{id}-passes-text"),
                        text(cx, "workflows.alwaysPasses"),
                    ))
            }),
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
