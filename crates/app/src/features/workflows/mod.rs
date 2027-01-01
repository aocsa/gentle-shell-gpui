//! The overlay observes an independently managed local service. Never drive a run on a poll.
use crate::platform::workflows::{
    Error, Failure, Note as Heard, Target, call_all, call_on, decode, field_probes, learn, offers,
    probes, subscribe, watching,
};
use gentle_core::workflows::{
    Event, Revision, Snapshot, Summary, Template, default_run, names_parents, order_runs,
};
use gpui_kit::component::input::{InputEvent, InputState, TextareaState};
use gpui_kit::*;
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::time::{Duration, Instant};

use gentle_core::workflows::{AfterRetry, Ticket};

mod checks;
mod diff;
pub(crate) mod drafts;
mod editor;
#[cfg(unix)]
mod engine;
mod findings;
mod form;
mod implementation;
mod optimization;
mod place;
mod planning;
mod review;
mod session;
mod sidebar;
mod standing;
mod start;
mod timing;
mod view;

pub use place::Host;
pub use session::{Next, Open, Prefill, RunChats};
pub use standing::{Happened, Standing};

/// The longest wait, in polls, between asks of a machine that does not answer.
const LONGEST_WAIT: u32 = 30;
/// A remote view nobody sees asks once in this many polls.
const UNSEEN_EVERY: u32 = 10;
/// The polls between reads of a machine that says when something changes.
const CHECK_EVERY: u32 = 20;

/// What a note asks to be read.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Noted {
    /// Activity, which only the run shown says.
    Run,
    /// Something stored changed.
    All,
}

struct Page {
    /// What "New workflow" offers, as last read: empty until then.
    catalog: Vec<Revision>,
    revision: Revision,
    template: Template,
    runs: Vec<Summary>,
    detail: Option<(Snapshot, Vec<Event>)>,
    service: implementation::Service,
}

/// What "New workflow" last offered on each machine, for the next one to open
/// at once instead of after a few round trips. It is read again behind it.
#[derive(Default)]
struct Offered(HashMap<Target, Held>);

impl Global for Offered {}

/// Read what "New workflow" offers on the machine whose key is `machine`, just
/// connected, before anybody asks.
pub fn prepare(machine: &str, cx: &mut App) {
    let Ok(target) = Host::machine(machine).target(cx) else {
        return;
    };
    #[cfg(test)]
    if !crate::platform::workflows::fake::stands_for(&target) {
        return;
    }
    let show = Show {
        choice: None,
        selected: None,
        attach_default: false,
        lists: false,
        starts: true,
    };
    let now = cx.background_executor().now();
    cx.spawn(async move |cx| {
        let read = cx.background_executor().spawn({
            let target = target.clone();
            async move { Page::load(&target, show, Held::default(), now) }
        });
        // Nobody asked: what fails now is asked again when it is.
        if let Ok(page) = read.await {
            cx.update(|cx| {
                let offered = &mut cx.default_global::<Offered>().0;
                offered.entry(target).or_insert_with(|| page.form());
            });
        }
    })
    .detach();
}

/// What one update is asked to show.
struct Show {
    choice: Option<Revision>,
    selected: Option<String>,
    /// A session never picks a run by itself.
    attach_default: bool,
    /// A list of runs is on screen.
    lists: bool,
    /// "New workflow" is on screen, or another template was picked there.
    starts: bool,
}

/// What earlier updates read that the next need not ask again.
#[derive(Clone, Default)]
struct Held {
    catalog: Vec<Revision>,
    revision: Revision,
    template: Template,
    runs: Vec<Summary>,
    /// The service is known to name a change run's parent.
    parents_named: bool,
    /// What the run shown waited for: it names runs.
    waiting: Value,
    /// The run shown, its events and where its record pages are read.
    run: String,
    events: Vec<Event>,
    records: Vec<(&'static str, String)>,
    service: implementation::Service,
}

/// Requests that need no earlier answer, sent together.
#[derive(Default)]
struct Batch(Vec<(&'static str, Value)>);

impl Batch {
    fn add(&mut self, method: &'static str, params: Value) -> usize {
        self.0.push((method, params));
        self.0.len() - 1
    }

    fn send(self, target: &Target) -> Answers<'_> {
        Answers {
            target,
            all: call_all(target, &self.0).into_iter().map(Some).collect(),
        }
    }
}

struct Answers<'a> {
    target: &'a Target,
    all: Vec<Option<Result<Value, Error>>>,
}

impl Answers<'_> {
    /// The answer as it came; each is taken once.
    fn raw(&mut self, at: usize) -> Result<Value, Error> {
        self.all
            .get_mut(at)
            .and_then(Option::take)
            .unwrap_or(Err(Error::Invalid))
    }

    fn take<T: serde::de::DeserializeOwned>(&mut self, at: usize) -> Result<T, Error> {
        let answer = self.raw(at);
        decode(self.target, answer)
    }
}

impl Page {
    /// What the next update need not ask again.
    fn held(&self) -> Held {
        let shown = self.detail.as_ref();
        Held {
            catalog: self.catalog.clone(),
            revision: self.revision.clone(),
            template: self.template.clone(),
            runs: self.runs.clone(),
            parents_named: shown.is_some_and(|(s, _)| s.parents_named),
            waiting: shown.map(|(s, _)| s.waiting.clone()).unwrap_or_default(),
            run: shown.map(|(s, _)| s.id.clone()).unwrap_or_default(),
            events: shown.map(|(_, events)| events.clone()).unwrap_or_default(),
            records: shown
                .map(|(s, _)| implementation::record_runs(s))
                .unwrap_or_default(),
            service: self.service.clone(),
        }
    }

    /// Only what "New workflow" shows, with no run.
    fn form(&self) -> Held {
        Held {
            catalog: self.catalog.clone(),
            revision: self.revision.clone(),
            template: self.template.clone(),
            service: self.service.form(),
            ..Default::default()
        }
    }

    /// Whether the run shown still has something to do.
    fn active(&self) -> bool {
        !self.runs.is_empty()
            && self.detail.as_ref().is_some_and(|(s, _)| {
                matches!(
                    s.run.status.as_str(),
                    "running" | "paused" | "waiting_approval"
                )
            })
    }

    /// What a note of activity asks for: the run shown and nothing else,
    /// unless it moved on.
    fn activity(target: &Target, held: Held) -> Result<Self, Error> {
        let id = &held.run;
        let mut snapshot: Snapshot = call_on(target, "runs.get", json!({"id":id}))?;
        if snapshot.id != *id {
            return Err(Error::Invalid);
        }
        let events = events_of(target, &snapshot, held.events, Vec::new())?;
        snapshot.parents_named = held.parents_named;
        Ok(Self {
            catalog: held.catalog,
            revision: held.revision,
            template: held.template,
            runs: held.runs,
            detail: Some((snapshot, events)),
            service: held.service,
        })
    }

    /// One update: what needs no earlier answer is asked together, and what
    /// does is asked after. A note that something stored changed is answered
    /// by this: it fetches the run and its new events, and nothing else that
    /// is already held.
    fn load(target: &Target, show: Show, held: Held, now: Instant) -> Result<Self, Error> {
        let Show {
            choice,
            selected,
            attach_default,
            lists,
            starts,
        } = show;
        let Held {
            mut catalog,
            revision: was,
            template: kept,
            mut runs,
            mut parents_named,
            waiting,
            run,
            events: mut before,
            records,
            mut service,
        } = held;
        let same = selected.as_deref() == Some(run.as_str());
        if !same {
            before.clear();
        }
        let after = last_seq(&before);

        let mut batch = Batch::default();
        let known = offers(target, now);
        let asked: Vec<usize> = match known {
            Some(_) => Vec::new(),
            None => probes().map(|(m, p)| batch.add(m, p)).into(),
        };
        // A custom revision never changes; a built-in one only with its service.
        let outdated = |r: &Revision| *r != was || r.builtin && known.is_none();
        let catalog_at = starts.then(|| batch.add("templates.catalog", json!({})));
        let template_at = choice
            .as_ref()
            .filter(|r| starts && outdated(r))
            .map(|r| batch.add("templates.get", json!(r)));
        let listed = selected
            .as_ref()
            .is_some_and(|id| runs.iter().any(|r| &r.id == id));
        let list_at =
            (lists || selected.is_some() && !listed).then(|| batch.add("runs.list", json!({})));
        let run_at = selected.as_ref().map(|id| {
            (
                batch.add("runs.get", json!({"id":id})),
                batch.add("runs.events", json!({"id":id,"after":after})),
            )
        });
        let pages: Vec<_> = records
            .into_iter()
            .filter(|_| same)
            .map(|(method, id)| {
                let at = batch.add(method, service.page_params(&run, &id));
                (id, at)
            })
            .collect();
        let mut got = batch.send(target);

        let mut probed: Vec<_> = asked.iter().map(|&at| got.raw(at)).collect();
        // What the field probes ask about depends on the kinds offered.
        let fields = match known {
            Some(_) => Vec::new(),
            None => field_probes(&probed),
        };
        // Its kind of template is read only where Implementation runs are.
        let implementation = known.map_or_else(
            || fields.iter().any(|(m, _)| *m == "implementation.create"),
            |offers| offers.implementation,
        );
        let mut revision = was.clone();
        if let Some(at) = catalog_at {
            catalog = got.take(at)?;
            revision = choice
                .clone()
                .or_else(|| {
                    // Most work starts with a plan, where there is one.
                    let mut offered = catalog.iter().rev();
                    offered.find(|r| r.slug == "planning").cloned()
                })
                .or_else(|| catalog.first().cloned())
                .ok_or(Error::Invalid)?;
            // Publishing another revision must not silently change the reviewed draft.
            if !catalog.contains(&revision) {
                catalog.push(revision.clone());
            }
        }
        let mut template: Option<Template> = template_at.map(|at| got.take(at)).transpose()?;
        let pages: BTreeMap<_, _> = pages
            .into_iter()
            .map(|(id, at)| (id, got.raw(at)))
            .collect();
        let mut shown = selected.clone();
        if let Some(at) = list_at {
            runs = got.take(at)?;
            // Chosen before reordering: the service lists the newest first.
            if shown.is_none() && attach_default {
                shown = default_run(&runs).map(|r| r.id.clone());
            }
            parents_named |= names_parents(&runs);
            order_runs(&mut runs);
        }

        let detail = match shown {
            Some(id) => {
                let (mut snapshot, fetched): (Snapshot, Vec<Event>) = match run_at {
                    Some((get, events)) => (got.take(get)?, got.take(events)?),
                    // Named by the list just read.
                    None => {
                        let mut batch = Batch::default();
                        let get = batch.add("runs.get", json!({"id":id}));
                        let events = batch.add("runs.events", json!({"id":id,"after":0}));
                        let mut got = batch.send(target);
                        (got.take(get)?, got.take(events)?)
                    }
                };
                if snapshot.id != id {
                    return Err(Error::Invalid);
                }
                let events = events_of(target, &snapshot, before, fetched)?;
                // It may name a run the list was read without.
                if list_at.is_none()
                    && !snapshot.waiting.is_null()
                    && snapshot.waiting != waiting
                    && let Ok(mut read) = call_on::<Vec<Summary>>(target, "runs.list", json!({}))
                {
                    parents_named |= names_parents(&read);
                    order_runs(&mut read);
                    runs = read;
                }
                snapshot.parents_named = parents_named;
                Some((snapshot, events))
            }
            None => None,
        };

        // A local review and a fix run offer what the catalog holds.
        let needs = detail.as_ref().is_some_and(|(s, _)| {
            // What comes next of a finished run offers it too.
            let next = s.delivered_branch().is_some() || s.finished_planning();
            s.local() || s.fix_of().is_some() || next
        });
        if !starts
            && needs
            && (catalog.is_empty() || known.is_none())
            && let Ok(read) = call_on(target, "templates.catalog", json!({}))
        {
            catalog = read;
        }
        let mut batch = Batch::default();
        let fields: Vec<_> = fields.into_iter().map(|(m, p)| batch.add(m, p)).collect();
        let template_at = (starts && template.is_none() && outdated(&revision))
            .then(|| batch.add("templates.get", json!(revision)));
        let kinds: Vec<_> = catalog
            .iter()
            .filter(|r| implementation && (starts || needs) && !r.builtin)
            .filter(|r| !service.knows(r))
            // Learned from the read just made of the chosen one.
            .filter(|r| **r != revision || template.is_none() && template_at.is_none())
            .map(|r| (r.clone(), batch.add("templates.get", json!(r))))
            .collect();
        let mut got = batch.send(target);
        probed.extend(fields.into_iter().map(|at| got.raw(at)));
        let offered = known.unwrap_or_else(|| learn(target, now, &probed));
        if let Some(at) = template_at {
            template = Some(got.take(at)?);
        }
        if implementation
            && !revision.builtin
            && let Some(template) = &template
        {
            service.learn_kind(&revision, template);
        }
        // A revision that cannot be read now is asked again at the next poll.
        for (revision, at) in kinds {
            if let Ok(template) = got.take::<Template>(at) {
                service.learn_kind(&revision, &template);
            }
        }
        service.load(target, offered, detail.as_ref().map(|(s, _)| s), pages);
        Ok(Self {
            catalog,
            revision,
            template: template.unwrap_or(kept),
            runs,
            detail,
            service,
        })
    }
}

fn last_seq(events: &[Event]) -> u64 {
    events.last().map_or(0, |e| e.seq)
}

/// The events of the run up to what `snapshot` shows, never past it: those
/// `held`, then those `fetched` after them.
fn events_of(
    target: &Target,
    snapshot: &Snapshot,
    mut events: Vec<Event>,
    fetched: Vec<Event>,
) -> Result<Vec<Event>, Error> {
    let ask = |after: u64| -> Result<Vec<Event>, Error> {
        let params = json!({"id":snapshot.id,"after":after});
        let read: Vec<Event> = call_on(target, "runs.events", params)?;
        Ok(read.into_iter().filter(|e| e.seq > after).collect())
    };
    let held = last_seq(&events);
    if snapshot.seq < held {
        // A run that went back is read from the start.
        events = ask(0)?;
    } else {
        events.extend(fetched.into_iter().filter(|e| e.seq > held));
        // Answered before the run's last change: the rest is asked.
        if last_seq(&events) < snapshot.seq {
            events.extend(ask(last_seq(&events))?);
        }
    }
    events.retain(|e| e.seq <= snapshot.seq);
    Ok(events)
}

#[derive(Clone)]
struct Request {
    method: String,
    params: Value,
}

impl Request {
    fn creates(&self) -> bool {
        matches!(
            self.method.as_str(),
            "runs.create" | "implementation.create" | "optimization.create"
        )
    }

    /// Answered only once the service has read the repository, which takes
    /// minutes.
    fn reads_repository(&self) -> bool {
        matches!(
            self.method.as_str(),
            "implementation.create" | "optimization.create"
        ) || self.creates()
            && (self.params["base"].is_string() || self.params["baseCommit"].is_string())
    }

    fn new(action: &str, mut params: Value) -> Self {
        use std::hash::{BuildHasher, RandomState};
        use std::sync::atomic::{AtomicU64, Ordering};
        static NEXT: AtomicU64 = AtomicU64::new(1);
        let nonce = RandomState::new().hash_one(std::process::id());
        params["key"] = json!(format!(
            "gpui-{nonce:x}-{}",
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        let method = if action.starts_with("runs.")
            || action.starts_with("implementation.")
            || action.starts_with("optimization.")
            || action.starts_with("review.")
            || action.starts_with("comments.")
            || action == "answers.submit"
        {
            action
        } else {
            params["decision"] = json!(action);
            "approvals.respond"
        };
        Self {
            method: method.into(),
            params,
        }
    }
}

/// A step tried again by the person's own press, and the window it was
/// pressed in.
struct Retried {
    run: String,
    node: String,
    /// The steps the run had taken by then.
    transitions: u64,
    window: AnyWindowHandle,
}

pub struct WorkflowsView {
    /// Where its service runs, for the view's whole life.
    host: Host,
    /// Polls to let pass before asking a silent machine again.
    skip: u32,
    /// What notes asked to be read and is not yet: one read answers any
    /// number of them.
    noted: Option<Noted>,
    /// Polls since the last read.
    quiet: u32,
    _notes: Task<()>,
    wait: u32,
    /// Whether it was drawn since the last poll, and for how many polls not.
    drawn: bool,
    unseen: u32,
    /// Set when this view is a workflow session's pane, not the overlay.
    session: Option<session::Session>,
    /// Used by a session's pane only.
    sidebar: sidebar::Sidebar,
    focus: FocusHandle,
    pr: review::Review,
    planning: planning::Planning,
    implementation: implementation::Implementation,
    optimization: optimization::Optimization,
    workspace: String,
    forms: std::collections::BTreeMap<(String, u64), form::Form>,
    body_scroll: ScrollHandle,
    reveal_detail: bool,
    reveal_space: Pixels,
    last_run: Option<(String, String, String)>,
    launcher_open: bool,
    details_open: bool,
    /// A pull request's description shows as the exact text, not formatted.
    exact_body: bool,
    /// The failures whose whole text was asked for, by their place.
    failures: BTreeSet<&'static str>,
    /// The step the person had tried again, until the run goes on from it.
    retried: Option<Retried>,
    /// The answer field Send goes to, until it is on screen.
    seek: Option<EntityId>,
    /// When the run shown was read, by this computer's clock.
    read_at: Option<Instant>,
    /// The run as last looked at, for what is new about it.
    moment: Option<standing::Moment>,
    /// What a new form's goal is kept under, while no run holds it.
    draft: Option<String>,
    /// The note field on screen and what it is kept as.
    note: Option<(drafts::Key, EntityId, Subscription)>,
    review: Option<Ticket>,
    checking_preview: bool,
    pending: Option<Ticket>,
    creating: bool,
    /// A run is being created that reads a repository first.
    preparing: bool,
    runs_scroll: ScrollHandle,
    /// The selected run and its row, last scrolled into view.
    runs_shown: Option<(String, usize)>,
    editor: Option<editor::TemplateEditor>,
    goal: Entity<TextareaState>,
    /// The folder a new run works in, whichever workflow is chosen.
    folder: Entity<InputState>,
    /// Its field and picker are asked for.
    folder_open: bool,
    /// How wide the Workflows screen is; a session measures its own pane.
    screen_width: Option<Pixels>,
    /// The keyboard went to the goal when the tab was opened.
    landed: bool,
    artifacts: std::collections::BTreeMap<String, Entity<TextareaState>>,
    page: Option<Page>,
    choice: Option<Revision>,
    selected: Option<String>,
    confirm: Option<(u64, String)>,
    poll_error: Option<Error>,
    /// The service of this machine, for who starts a run on it.
    #[cfg(unix)]
    engine: engine::Shown,
    failure: Option<(Request, Error)>,
    sending: bool,
    refreshing: bool,
    generation: u64,
    _poll: Task<()>,
}

pub struct Close;
impl EventEmitter<Close> for WorkflowsView {}

/// A session bound to another run: the workspace saves it.
pub struct Changed;
impl EventEmitter<Changed> for WorkflowsView {}

impl WorkflowsView {
    /// The Workflows screen, of this computer's service.
    pub fn new(workspace: String, window: &mut Window, cx: &mut Context<Self>) -> Self {
        Self::on(Host::local(), workspace, window, cx)
    }

    fn on(host: Host, workspace: String, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let goal = cx.new(|cx| TextareaState::new(window, cx).auto_grow(3, start::GOAL_ROWS));
        cx.subscribe(&goal, |view, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                view.keep_goal(cx);
                cx.notify();
            }
        })
        .detach();
        let start = gentle_core::workflows::literal(&workspace);
        let folder = cx.new(|cx| InputState::new(window, cx).default_value(start));
        cx.subscribe(&folder, |_, _, _: &InputEvent, cx| cx.notify())
            .detach();
        let poll = cx.spawn(async move |this, cx| {
            while this.update(cx, |view, cx| view.tick(cx)).is_ok() {
                cx.background_executor().timer(Duration::from_secs(1)).await;
            }
        });
        // Dropped with the view, which ends its interest in the watch.
        let notes = host.target(cx).ok().and_then(|at| subscribe(&at));
        let notes = cx.spawn(async move |this, cx| {
            let Some(notes) = notes else { return };
            while let Ok(note) = notes.recv().await {
                if this.update(cx, |view, cx| view.hear(note, cx)).is_err() {
                    break;
                }
            }
        });
        Self {
            host,
            skip: 0,
            noted: None,
            quiet: 0,
            _notes: notes,
            wait: 0,
            drawn: true,
            unseen: 0,
            session: None,
            sidebar: sidebar::Sidebar::new(cx),
            focus: cx.focus_handle(),
            pr: Default::default(),
            planning: Default::default(),
            implementation: Default::default(),
            optimization: Default::default(),
            workspace,
            forms: Default::default(),
            body_scroll: ScrollHandle::new(),
            reveal_detail: false,
            reveal_space: px(0.),
            last_run: None,
            launcher_open: false,
            details_open: false,
            exact_body: false,
            failures: BTreeSet::new(),
            seek: None,
            read_at: None,
            moment: None,
            draft: None,
            note: None,
            review: None,
            checking_preview: false,
            pending: None,
            creating: false,
            preparing: false,
            runs_scroll: ScrollHandle::new(),
            runs_shown: None,
            editor: None,
            goal,
            folder,
            folder_open: false,
            screen_width: None,
            landed: false,
            artifacts: Default::default(),
            page: None,
            choice: None,
            selected: None,
            confirm: None,
            poll_error: None,
            #[cfg(unix)]
            engine: Default::default(),
            failure: None,
            retried: None,
            sending: false,
            refreshing: false,
            generation: 0,
            _poll: poll,
        }
    }

    /// Whose drafts these are: the machine's, this computer's being unnamed.
    fn at(&self, run: &str, what: String) -> drafts::Key {
        let machine = self.host.machine_id().unwrap_or_default();
        [machine.to_owned(), run.to_owned(), what]
    }

    /// The form this pane was saved with: its goal comes back.
    pub fn set_draft(&mut self, draft: String, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(goal) = drafts::get(&self.at(&draft, "goal".into()), cx) {
            self.goal.update(cx, |s, cx| s.set_value(goal, window, cx));
        }
        self.draft = Some(draft);
    }

    /// What this pane's goal is kept under, while it has no run.
    pub fn draft(&self) -> Option<&str> {
        self.draft.as_deref().filter(|_| self.selected.is_none())
    }

    fn keep_goal(&mut self, cx: &mut Context<Self>) {
        if let Some(draft) = self.draft().map(str::to_owned) {
            let goal = self.goal.read(cx).value();
            drafts::set(self.at(&draft, "goal".into()), &goal, cx);
        }
    }

    /// Keep what is written in the note field on screen, and bring back what
    /// was written for the same question before.
    fn keep_note(&mut self, s: &Snapshot, window: &mut Window, cx: &mut Context<Self>) {
        let note = self.written_field(s);
        let Some((what, field)) = note else {
            self.note = None;
            // A paused run asks again when it goes on.
            if s.run.status == "paused" {
                return;
            }
            drafts::forget(
                self.host.machine_id().unwrap_or_default(),
                &s.id,
                |what| what.starts_with("note:"),
                cx,
            );
            return;
        };
        let key = self.at(&s.id, what.clone());
        if self
            .note
            .as_ref()
            .is_some_and(|(at, id, _)| *at == key && *id == field.entity_id())
        {
            return;
        }
        let machine = key[0].clone();
        let other = |at: &str| at.starts_with("note:") && at != what;
        drafts::forget(&machine, &s.id, other, cx);
        if field.read(cx).value().is_empty()
            && let Some(written) = drafts::get(&key, cx)
        {
            field.update(cx, |s, cx| s.set_value(written, window, cx));
        }
        let at = key.clone();
        let kept = cx.subscribe(&field, move |_, field, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                let written = field.read(cx).value();
                drafts::set(at.clone(), &written, cx);
            }
        });
        self.note = Some((key, field.entity_id(), kept));
    }

    /// The field a note is written in for what the run asks now, and what
    /// that note is about.
    fn written_field(&self, s: &Snapshot) -> Option<(String, Entity<TextareaState>)> {
        let about = |what: &str| format!("note:{}:{what}", s.run.node);
        let offered = |offer: &Value| about(offer["commit"].as_str().unwrap_or_default());
        if !s.implementation.is_null() {
            let what = match (s.question(), s.offer()) {
                (Some(question), _) => about(&question.id),
                (None, Some(_)) => offered(&s.implementation["offer"]),
                _ => return None,
            };
            return Some((what, self.implementation.comment.clone()?));
        }
        if !s.optimization.is_null() {
            let what = match (s.opt_question(), s.opt_offer(), s.pick_list()) {
                (Some(question), ..) => about(&question.id),
                (None, Some(_), _) => offered(&s.optimization["offer"]),
                (None, None, Some(list)) => about(list),
                _ => return None,
            };
            return Some((what, self.optimization.comment.clone()?));
        }
        let noted = s.run.status == "waiting_approval" && s.takes_note();
        let (field, _) = self.planning.fields.first().filter(|_| noted)?;
        Some((about("rework"), field.clone()))
    }

    /// What was just sent is no draft any more.
    fn sent_drafts(&mut self, request: &Request, cx: &mut Context<Self>) {
        let machine = self.host.machine_id().unwrap_or_default().to_owned();
        self.keep_checks(request, cx);
        if request.creates() {
            if let Some(draft) = &self.draft {
                drafts::forget(&machine, draft, |what| what == "goal", cx);
            }
            return;
        }
        let answered = request.method == "answers.submit";
        let noted = !answered && request.params["note"].is_string()
            || request.params["feedback"].is_string();
        if let Some(run) = request.params["id"].as_str() {
            let kind = match (answered, noted) {
                (true, _) => "q:",
                (false, true) => "note:",
                _ => return,
            };
            drafts::forget(&machine, run, |what| what.starts_with(kind), cx);
        }
    }

    /// A poll. A silent machine is asked less and less often, a remote view
    /// nobody sees rarely, and one that watches when it says so and now and
    /// then; a read still pending is never doubled.
    fn tick(&mut self, cx: &mut Context<Self>) {
        self.quiet = self.quiet.saturating_add(1);
        if self.host.remote() {
            self.unseen = match std::mem::take(&mut self.drawn) {
                true => 0,
                false => self.unseen.saturating_add(1),
            };
            if self.skip > 0 {
                self.skip -= 1;
                return;
            }
            if self.unseen > 1 && !self.unseen.is_multiple_of(UNSEEN_EVERY) {
                return;
            }
            // A view opened after the watch began was told nothing yet.
            let told = self.page.is_some();
            let watched = told && self.host.target(cx).is_ok_and(|at| watching(&at));
            if watched && self.poll_error.is_none() && self.quiet < CHECK_EVERY {
                match self.noted {
                    Some(what) => self.read(what, cx),
                    // Redrawn, so that it is still told whether it is on screen.
                    None => cx.notify(),
                }
                return;
            }
        }
        self.refresh(cx);
    }

    /// The machine says something changed. A view reads what its own run
    /// says, a list any run's.
    fn hear(&mut self, note: Heard, cx: &mut Context<Self>) {
        let noted = match note {
            // What was read before the watch may be behind.
            Heard::Watching => Noted::All,
            Heard::Changed { run, activity } => match (&self.selected, activity) {
                (Some(id), activity) if *id != run => {
                    let builds = self.page.as_ref().and_then(|p| p.detail.as_ref());
                    let builds = builds.is_some_and(|(s, _)| {
                        implementation::record_runs(s)
                            .iter()
                            .any(|(_, id)| *id == run)
                    });
                    if activity || !builds {
                        return;
                    }
                    Noted::All
                }
                (Some(_), true) => Noted::Run,
                // A list says nothing of activity.
                (None, true) => return,
                _ => Noted::All,
            },
            // The next poll goes back to asking.
            Heard::Ended => return,
        };
        self.noted = self.noted.max(Some(noted));
        self.follow(cx);
    }

    /// Read what notes asked for, where the view is on screen and its machine
    /// is not being left alone.
    fn follow(&mut self, cx: &mut Context<Self>) {
        if let Some(what) = self.noted
            && self.unseen <= 1
            && self.skip == 0
        {
            self.read(what, cx);
        }
    }

    fn refresh(&mut self, cx: &mut Context<Self>) {
        self.read(Noted::All, cx);
    }

    /// There is no engine on this system to speak of.
    #[cfg(not(unix))]
    fn engine_line(&self, _: &Context<Self>) -> Option<Div> {
        None
    }

    fn read(&mut self, what: Noted, cx: &mut Context<Self>) {
        #[cfg(unix)]
        self.check_engine(cx);
        if self.refreshing || self.sending {
            return;
        }
        let target = match self.host.target(cx) {
            Ok(target) => target,
            Err(error) => {
                self.missed_poll(error);
                cx.notify();
                return;
            }
        };
        self.refreshing = true;
        // What is noted from here on is for the next read.
        self.noted = None;
        let generation = self.generation;
        let held = self.page.as_ref().map(Page::held).unwrap_or_default();
        let show = self.show();
        let places = self
            .session
            .as_ref()
            .and_then(|s| s.to_sort(&show.selected));
        let now = cx.background_executor().now();
        let activity = what == Noted::Run && show.selected.as_ref() == Some(&held.run);
        let (starts, asked) = (show.starts && target != Target::Local, target.clone());
        // A run at work must not put off the check of everything else.
        if !activity {
            self.quiet = 0;
        }
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    let mut page = match activity {
                        true => Page::activity(&target, held)?,
                        false => Page::load(&target, show, held, now)?,
                    };
                    let places = places.map(|places| places.sort(&target, &mut page.runs));
                    Ok((page, places))
                })
                .await;
            let owed = this.update(cx, |view, cx| {
                view.refreshing = false;
                if generation != view.generation {
                    view.refresh(cx);
                    return None;
                }
                match result {
                    Ok((page, places)) => {
                        if let Some((session, places)) = view.session.as_mut().zip(places) {
                            session.places = places;
                        }
                        (view.skip, view.wait) = (0, 0);
                        if starts && !page.catalog.is_empty() {
                            let form = page.form();
                            cx.default_global::<Offered>().0.insert(asked, form);
                        }
                        view.accept_page(page);
                        view.read_at = Some(cx.background_executor().now());
                        view.notice(true, cx);
                        // Notes that came while reading cause one more.
                        view.follow(cx);
                    }
                    Err(error) => view.missed_poll(error),
                }
                cx.notify();
                view.owed()
            });
            if let Ok(Some((window, request))) = owed {
                _ = window.update(cx, |_, window, cx| {
                    this.update(cx, |view, cx| view.send(Some(request), window, cx))
                });
            }
        })
        .detach();
    }

    /// What the next update is for.
    fn show(&self) -> Show {
        let picked = self
            .choice
            .as_ref()
            .is_some_and(|choice| self.page.as_ref().is_none_or(|p| p.revision != *choice));
        let launcher = match &self.session {
            Some(session) => self.selected.is_none() && !session.resume,
            None => self.launcher_open || !self.page.as_ref().is_some_and(Page::active),
        };
        // A new workflow needs no run, but one that is built from a plan.
        let lists = match &self.session {
            Some(session) => {
                let plans = self.page.as_ref().is_some_and(|p| self.implementing(p));
                self.selected.is_none() && (session.resume || plans)
            }
            None => true,
        };
        Show {
            choice: self.choice.clone(),
            selected: self.selected.clone(),
            attach_default: self.session.is_none(),
            lists,
            starts: picked || launcher,
        }
    }

    /// Show another run: a row of the list, or a link between two runs.
    fn open_run(&mut self, id: String, cx: &mut Context<Self>) {
        self.queue_preview(None);
        self.reveal_detail = true;
        self.launcher_open = false;
        self.pr.invalidate();
        self.bind(id, cx);
        self.generation += 1;
        self.confirm = None;
        self.refresh(cx);
        cx.notify();
    }

    fn queue_preview(&mut self, ticket: Option<Ticket>) {
        self.review = ticket;
        self.checking_preview = false;
        self.pending = None;
        self.pr.confirmed = None;
        self.confirm = None;
    }

    fn missed_poll(&mut self, error: Error) {
        // What is found on the way back was not seen to happen, and nothing
        // goes on by itself into it.
        self.moment = None;
        self.retried = None;
        // Keep the layout and local drafts, but lose both levels of consent.
        // Only an identical fresh ticket may resume the reveal.
        self.queue_preview(self.pending.clone().or_else(|| self.review.clone()));
        self.poll_error = Some(error);
        if self.host.remote() {
            self.wait = (self.wait * 2).clamp(1, LONGEST_WAIT);
            self.skip = self.wait;
        }
    }

    fn accept_page(&mut self, page: Page) {
        if let Some(id) = &self.selected
            && page.detail.as_ref().is_none_or(|(s, _)| &s.id != id)
        {
            self.missed_poll(Error::Invalid);
            return;
        }
        if let Some((next, _)) = &page.detail {
            if let Some((old, _)) = self.page.as_ref().and_then(|p| p.detail.as_ref())
                && old.id == next.id
                && !old.accepts(next)
            {
                self.missed_poll(Error::Invalid);
                return;
            }
            self.selected = Some(next.id.clone());
        }
        let ticket = page.detail.as_ref().and_then(|(s, _)| {
            s.ticket()
                .or_else(|| s.post_ticket(&self.pr.payload, self.pr.event))
                .or_else(|| s.offer())
                .or_else(|| s.opt_offer())
        });
        if self
            .review
            .as_ref()
            .or(self.pending.as_ref())
            .is_some_and(|shown| Some(shown) != ticket.as_ref())
        {
            self.queue_preview(None);
        }
        if !page.revision.slug.is_empty() {
            self.choice = Some(page.revision.clone());
        }
        self.page = Some(page);
        self.poll_error = None;
    }

    fn confirm_publication(&self, shown: &Ticket) -> Option<Request> {
        let snapshot = &self.page.as_ref()?.detail.as_ref()?.0;
        if self.poll_error.is_some()
            || self.pending.as_ref() != Some(shown)
            || snapshot.ticket().as_ref() != Some(shown)
            || self.selected.as_ref() != Some(&shown.id)
        {
            return None;
        }
        Some(Request::new(
            "publish",
            json!({"id":shown.id,"seq":shown.seq,"hash":shown.hash}),
        ))
    }

    fn begin(&mut self, request: Option<Request>) -> Option<Request> {
        if self.sending || self.poll_error.is_some() {
            return None;
        }
        let retry = request.is_none();
        if retry && self.unsure() {
            return None;
        }
        let request = request.or_else(|| self.failure.take().map(|f| f.0))?;
        if retry && request.method.starts_with("review.") {
            return None;
        }
        if let Some(session) = &mut self.session
            && !session.may_send(&request, self.selected.is_none())
        {
            return None;
        }
        if request.method == "review.post"
            && (self.pending.as_ref() != self.pr.confirmed.as_ref()
                || self.pending.as_ref()?.hash != request.params["hash"])
        {
            return None;
        }
        if request.method.starts_with("implementation.")
            && request.method != "implementation.create"
            && !self.implementation_current(&request, retry)
        {
            return None;
        }
        if request.method.starts_with("optimization.")
            && request.method != "optimization.create"
            && !self.optimization_current(&request, retry)
        {
            return None;
        }
        self.pr.invalidate();
        // A transport retry keeps its key, but never replays a publication
        // against a different selection or a superseded gate.
        if request.params["decision"] == "publish" || request.method == "runs.publish" {
            let snapshot = &self.page.as_ref()?.detail.as_ref()?.0;
            if self.selected.as_ref() != Some(&snapshot.id)
                || request.params["id"] != snapshot.id
                || request.params["seq"] != snapshot.seq
                || (request.method == "runs.publish"
                    && !snapshot.actions().contains(&"runs.publish"))
                || (request.params["decision"] == "publish"
                    && (request.params["hash"] != snapshot.ticket()?.hash
                        // Only the stored, already approved request can reuse its key.
                        || (!retry && self.pending.as_ref() != snapshot.ticket().as_ref())))
            {
                return None;
            }
        }
        self.generation += 1;
        self.queue_preview(None);
        self.creating = request.creates();
        self.preparing = request.reads_repository();
        self.sending = true;
        self.failure = None;
        self.retried = None;
        Some(request)
    }

    /// The failed action may have been done: its run is read again, and only
    /// a new decision, or a creation under its own key, sends anything.
    fn unsure(&self) -> bool {
        self.failure
            .as_ref()
            .is_some_and(|(request, error)| error.may_be_done() && !request.creates())
    }

    fn finish(
        &mut self,
        request: Request,
        result: Result<Snapshot, Error>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.creating = false;
        self.preparing = false;
        self.sending = false;
        if request.method == "review.launch" {
            // A launch that got no answer may have been taken: it is kept, to
            // be sent again as it was. A refusal is an answer.
            let unanswered = match &result {
                Ok(_) => false,
                #[cfg(unix)]
                Err(Error::Service(_)) => false,
                Err(_) => true,
            };
            self.pr.lost = unanswered.then(|| request.clone());
        }
        match result {
            Ok(snapshot) => {
                self.sent_drafts(&request, cx);
                if request.creates()
                    && request.params["goal"] == self.goal.read(cx).value().to_string()
                {
                    self.goal.update(cx, |s, cx| s.set_value("", window, cx));
                }
                if request.method == "review.choose" {
                    self.pr.event = "";
                }
                if request.method == "review.back" {
                    self.pr.kept = self.pr.selected.clone();
                }
                if matches!(request.method.as_str(), "comments.edit" | "comments.add") {
                    self.pr.editing = None;
                }
                if matches!(
                    request.method.as_str(),
                    "implementation.send_back" | "implementation.retry"
                ) && let Some(comment) = &self.implementation.comment
                {
                    comment.update(cx, |s, cx| s.set_value("", window, cx));
                }
                if matches!(
                    request.method.as_str(),
                    "optimization.send_back" | "optimization.round" | "optimization.retry"
                ) && let Some(comment) = &self.optimization.comment
                {
                    comment.update(cx, |s, cx| s.set_value("", window, cx));
                }
                self.close_note();
                self.reveal_detail = request.creates();
                if self.reveal_detail {
                    self.launcher_open = false;
                }
                self.bind(snapshot.id.clone(), cx);
                if let Some(page) = &mut self.page
                    && page
                        .detail
                        .as_ref()
                        .is_none_or(|(old, _)| old.id != snapshot.id || old.accepts(&snapshot))
                {
                    // Its events so far stay: the next update asks for the rest.
                    let events = page
                        .detail
                        .take()
                        .filter(|(old, _)| old.id == snapshot.id)
                        .map(|(_, events)| events)
                        .unwrap_or_default();
                    page.detail = Some((snapshot, events));
                }
                self.read_at = Some(cx.background_executor().now());
                self.notice(false, cx);
            }
            Err(error)
                if request.method.starts_with("review.")
                    || request.method.starts_with("comments.") =>
            {
                self.pr.error = Some(error);
            }
            Err(error) => self.failure = Some((request, error)),
        }
    }

    /// The `runs.continue` that follows Start and the person's answer to a
    /// step: its questions, its topics, an approval or a change asked for.
    /// Once, for the run just made or still shown, and only where its new
    /// state offers it. A run another run drives, or one that builds, offers
    /// none.
    fn continuation(
        &mut self,
        sent: &Request,
        answer: &Result<Snapshot, Error>,
    ) -> Option<Request> {
        let run = answer.as_ref().ok()?;
        let shown = || {
            self.selected.as_deref() == Some(run.id.as_str())
                && sent.params["id"] == run.id.as_str()
        };
        let follows = match sent.method.as_str() {
            // Answered, the view shows the run it made.
            "runs.create" => true,
            "answers.submit" => shown(),
            "approvals.respond" => {
                let decision = sent.params["decision"].as_str();
                matches!(decision, Some("confirmed" | "approved" | "rework")) && shown()
            }
            _ => false,
        };
        let actions = run.actions();
        // Reading a pull request is no agent's turn: Start said it does.
        let reads = run.current().is_some_and(|n| n.r#type == "pull-request");
        let next = ["runs.continue", "runs.step"].into_iter().find(|next| {
            actions.contains(next) && (*next == "runs.continue" || sent.creates() && reads)
        });
        next.filter(|_| follows)
            .map(|next| Request::new(next, json!({"id":run.id,"seq":run.seq})))
    }

    /// The run and step of an accepted `runs.retry` of the run on screen.
    fn tried_again(
        &self,
        sent: &Request,
        answer: &Result<Snapshot, Error>,
    ) -> Option<(String, String, u64)> {
        let run = answer.as_ref().ok()?;
        let shown = self.selected.as_deref() == Some(run.id.as_str())
            && sent.params["id"] == run.id.as_str();
        let followed = sent.method == "runs.retry" && shown;
        followed.then(|| (run.id.clone(), run.run.node.clone(), run.run.transitions))
    }

    /// The `runs.continue` a retried step is owed, once a read shows it passed:
    /// it cannot go with the retry, whose step is still at work then.
    fn owed(&mut self) -> Option<(AnyWindowHandle, Request)> {
        let retried = self.retried.as_ref()?;
        if self.sending || self.poll_error.is_some() {
            return None;
        }
        let (s, _) = self.page.as_ref()?.detail.as_ref()?;
        let shown = self.selected.as_ref() == Some(&retried.run) && s.id == retried.run;
        // Passing the step is one more: any further and it was taken on.
        let near = s.run.transitions <= retried.transitions + 1;
        let next = match shown && near {
            true => s.after_retry(&retried.node),
            false => AfterRetry::Forget,
        };
        if next == AfterRetry::Wait {
            return None;
        }
        let params = json!({"id":s.id,"seq":s.seq});
        let window = self.retried.take()?.window;
        (next == AfterRetry::Continue).then(|| (window, Request::new("runs.continue", params)))
    }

    fn send(&mut self, request: Option<Request>, window: &mut Window, cx: &mut Context<Self>) {
        // Only what the person just pressed is followed: not a resend.
        let pressed = request.is_some();
        let target = self.host.target(cx).ok();
        let Some((target, request)) =
            target.and_then(|target| Some((target, self.begin(request)?)))
        else {
            self.refresh(cx);
            cx.notify();
            return;
        };
        cx.notify();
        // A card's next change goes on the revisions this one leaves.
        let comments = self
            .card_changes_comments()
            .then(|| json!({"id":request.params["id"],"all":true}));
        cx.spawn_in(window, async move |this, cx| {
            let (request, result, comments) = cx
                .background_executor()
                .spawn(async move {
                    let result = call_on::<Value>(&target, &request.method, request.params.clone());
                    let comments = comments
                        .filter(|_| result.is_ok())
                        .and_then(|all| call_on::<Value>(&target, "comments.list", all).ok());
                    (request, result, comments)
                })
                .await;
            _ = this.update_in(cx, |view, window, cx| {
                if request.method.starts_with("templates.") {
                    view.finish_template(request, result, window, cx);
                } else {
                    let remote = view.host.remote();
                    let snapshot = result.and_then(|value| {
                        serde_json::from_value(value).map_err(|_| match remote {
                            // Answered, so done, in words this app can't read.
                            true => Error::Remote(Failure::Invalid),
                            false => Error::Invalid,
                        })
                    });
                    let edit = view.card_answered(&snapshot, comments, cx);
                    let next = view.continuation(&request, &snapshot).or(edit);
                    let next = next.filter(|_| pressed);
                    let tried = view.tried_again(&request, &snapshot).filter(|_| pressed);
                    view.finish(request, snapshot, window, cx);
                    view.retried = tried.map(|(run, node, transitions)| Retried {
                        run,
                        node,
                        transitions,
                        window: window.window_handle(),
                    });
                    // Sending starts again at once: nothing can be pressed between.
                    if next.is_some() {
                        view.send(next, window, cx);
                        if !view.sending {
                            view.card_stopped();
                        }
                    }
                }
                view.refresh(cx);
                cx.notify();
            });
        })
        .detach();
    }
}
