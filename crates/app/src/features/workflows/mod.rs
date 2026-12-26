//! The overlay observes an independently managed local service. Never drive a run on a poll.
use crate::platform::workflows::{Error, Failure, Target, call_on};
use gentle_core::workflows::{
    Event, Revision, Snapshot, Summary, Template, default_run, names_parents, order_runs,
};
use gpui_kit::component::input::{InputEvent, TextareaState};
use gpui_kit::*;
use serde_json::{Value, json};
use std::time::Duration;

use gentle_core::workflows::Ticket;

mod diff;
mod editor;
mod form;
mod implementation;
mod optimization;
mod place;
mod planning;
mod review;
mod session;
mod sidebar;
mod view;

pub use place::Host;

/// The longest wait, in polls, between asks of a machine that does not answer.
const LONGEST_WAIT: u32 = 30;
/// A remote view nobody sees asks once in this many polls.
const UNSEEN_EVERY: u32 = 10;

struct Page {
    catalog: Vec<Revision>,
    revision: Revision,
    template: Template,
    runs: Vec<Summary>,
    detail: Option<(Snapshot, Vec<Event>)>,
    service: implementation::Service,
}

impl Page {
    fn load(
        target: &Target,
        choice: Option<Revision>,
        selected: Option<String>,
        // A session never picks a run by itself.
        attach_default: bool,
        seen: implementation::Service,
    ) -> Result<Self, Error> {
        let mut catalog: Vec<Revision> = call_on(target, "templates.catalog", json!({}))?;
        let revision = choice
            .or_else(|| catalog.first().cloned())
            .ok_or(Error::Invalid)?;
        let template = call_on(target, "templates.get", json!(revision))?;
        // Publishing another revision must not silently change the reviewed draft.
        if !catalog.contains(&revision) {
            catalog.push(revision.clone());
        }
        let mut runs: Vec<Summary> = call_on(target, "runs.list", json!({}))?;
        // Chosen before reordering: the service lists the newest first.
        let shown = selected.or_else(|| {
            default_run(&runs)
                .filter(|_| attach_default)
                .map(|r| r.id.clone())
        });
        order_runs(&mut runs);
        let detail = if let Some(id) = shown {
            let mut snapshot: Snapshot = call_on(target, "runs.get", json!({"id":id}))?;
            if snapshot.id != id {
                return Err(Error::Invalid);
            }
            snapshot.parents_named = names_parents(&runs);
            let mut events: Vec<Event> =
                call_on(target, "runs.events", json!({"id":id,"after":0}))?;
            events.retain(|e| e.seq <= snapshot.seq);
            Some((snapshot, events))
        } else {
            None
        };
        let service = implementation::Service::load(
            target,
            &catalog,
            &template,
            detail.as_ref().map(|(s, _)| s),
            seen,
        );
        Ok(Self {
            catalog,
            revision,
            template,
            runs,
            detail,
            service,
        })
    }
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

pub struct WorkflowsView {
    /// Where its service runs, for the view's whole life.
    host: Host,
    /// Polls to let pass before asking a silent machine again.
    skip: u32,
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
    artifacts: std::collections::BTreeMap<String, Entity<TextareaState>>,
    page: Option<Page>,
    choice: Option<Revision>,
    selected: Option<String>,
    confirm: Option<(u64, String)>,
    poll_error: Option<Error>,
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
        let goal = cx.new(|cx| TextareaState::new(window, cx).auto_grow(3, 6));
        cx.subscribe(&goal, |_, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                cx.notify();
            }
        })
        .detach();
        let poll = cx.spawn(async move |this, cx| {
            while this.update(cx, |view, cx| view.tick(cx)).is_ok() {
                cx.background_executor().timer(Duration::from_secs(1)).await;
            }
        });
        Self {
            host,
            skip: 0,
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
            review: None,
            checking_preview: false,
            pending: None,
            creating: false,
            preparing: false,
            runs_scroll: ScrollHandle::new(),
            runs_shown: None,
            editor: None,
            goal,
            artifacts: Default::default(),
            page: None,
            choice: None,
            selected: None,
            confirm: None,
            poll_error: None,
            failure: None,
            sending: false,
            refreshing: false,
            generation: 0,
            _poll: poll,
        }
    }

    /// A poll. A silent machine is asked less and less often, and a remote
    /// view nobody sees rarely; a read still pending is never doubled.
    fn tick(&mut self, cx: &mut Context<Self>) {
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
        }
        self.refresh(cx);
    }

    fn refresh(&mut self, cx: &mut Context<Self>) {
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
        let generation = self.generation;
        let choice = self.choice.clone();
        let selected = self.selected.clone();
        let seen = self
            .page
            .as_ref()
            .map(|p| p.service.clone())
            .unwrap_or_default();
        let attach_default = self.session.is_none();
        let places = self.session.as_ref().and_then(|s| s.to_sort(&selected));
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    let mut page = Page::load(&target, choice, selected, attach_default, seen)?;
                    let places = places.map(|places| places.sort(&target, &mut page.runs));
                    Ok((page, places))
                })
                .await;
            _ = this.update(cx, |view, cx| {
                view.refreshing = false;
                if generation != view.generation {
                    view.refresh(cx);
                    return;
                }
                match result {
                    Ok((page, places)) => {
                        if let Some((session, places)) = view.session.as_mut().zip(places) {
                            session.places = places;
                        }
                        (view.skip, view.wait) = (0, 0);
                        view.accept_page(page)
                    }
                    Err(error) => view.missed_poll(error),
                }
                cx.notify();
            });
        })
        .detach();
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
        self.choice = Some(page.revision.clone());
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
                if request.creates()
                    && request.params["goal"] == self.goal.read(cx).value().to_string()
                {
                    self.goal.update(cx, |s, cx| s.set_value("", window, cx));
                }
                if request.method == "review.choose" {
                    self.pr.event = "";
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
                    page.detail = Some((snapshot, Vec::new()));
                }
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

    /// The `runs.continue` that follows the person's answers to an agent's
    /// questions, or their confirmation of its topics: once, for the run still
    /// shown, and only where its new state offers it.
    fn continuation(&self, sent: &Request, answer: &Result<Snapshot, Error>) -> Option<Request> {
        let answered = sent.method == "answers.submit"
            || sent.method == "approvals.respond" && sent.params["decision"] == "confirmed";
        let run = answer.as_ref().ok().filter(|_| answered)?;
        let same = self.selected.as_deref() == Some(run.id.as_str())
            && sent.params["id"] == run.id.as_str();
        (same && run.actions().contains(&"runs.continue"))
            .then(|| Request::new("runs.continue", json!({"id":run.id,"seq":run.seq})))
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
        cx.spawn_in(window, async move |this, cx| {
            let (request, result) = cx
                .background_executor()
                .spawn(async move {
                    let result = call_on::<Value>(&target, &request.method, request.params.clone());
                    (request, result)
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
                    let next = view.continuation(&request, &snapshot).filter(|_| pressed);
                    view.finish(request, snapshot, window, cx);
                    // Sending starts again at once: nothing can be pressed between.
                    if next.is_some() {
                        view.send(next, window, cx);
                    }
                }
                view.refresh(cx);
                cx.notify();
            });
        })
        .detach();
    }
}
