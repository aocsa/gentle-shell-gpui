//! A workflow session: the pane of a workspace that drives one run as a
//! guided thread. It never attaches, replaces or closes a run by itself.
use super::view::fill;
use super::*;
mod about;
mod dock;
mod document;
mod header;
mod next;
mod option;
mod propose;
mod side;
mod thread;
use crate::features::workspaces::root_key;
use crate::platform::workflows::{Target as Service, call_all};
use crate::shared::{button::ActionButton, copy, language::text, ui};
pub(super) use about::copy_button;
pub(super) use dock::Note;
pub(super) use document::{Look, Reader};
use gentle_core::paths::folder_name;
use gentle_core::transcript::NoticeLevel;
use gentle_core::workflows::bridge::same_remote_folder;
use gentle_core::workflows::read::{is_pr_store, plain_title};
use gentle_core::workflows::{RAIL_REMS, Summary, literal, rail_fits};
use gpui_kit::base::ElementExt as _;
use gpui_kit::component::{Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
pub use next::{Next, Open, Prefill, RunChats};
pub(super) use option::{Choice, choice_card, choose_all, code, dragged, frame, tick};
use std::collections::BTreeMap;
use std::path::PathBuf;
pub(super) use thread::Target;
pub(super) use thread::baselined;

/// Where a listed run works, as far as its pinned repository says.
#[derive(Clone, PartialEq)]
enum Place {
    Here,
    /// The run names no folder.
    Unknown,
    /// The folder it works in.
    Elsewhere(String),
}

#[derive(Clone)]
pub(super) struct Places {
    root: String,
    /// On another machine, folders compare as it spells them, and runs of
    /// other ones are kept, to be shown on request.
    remote: bool,
    /// A run's repository is pinned when it is created, so it is read once.
    known: BTreeMap<String, Place>,
}

impl Places {
    /// Keep the runs this session may resume. A run that cannot be read now
    /// is not offered, and is asked again at the next poll.
    pub(super) fn sort(mut self, target: &Service, runs: &mut Vec<Summary>) -> Self {
        // The list may name each folder itself.
        for run in runs.iter() {
            if let Some(root) = &run.root {
                let place = self.place(root);
                self.known.insert(run.id.clone(), place);
            }
        }
        let unknown: Vec<_> = runs
            .iter()
            .map(|run| &run.id)
            .filter(|id| !self.known.contains_key(*id))
            .cloned()
            .collect();
        let asked: Vec<_> = unknown
            .iter()
            .map(|id| ("runs.get", json!({"id":id})))
            .collect();
        for (id, answer) in unknown.into_iter().zip(call_all(target, &asked)) {
            if let Ok(snapshot) = answer
                && snapshot["id"] == id.as_str()
            {
                let place = match snapshot["run"]["repository"]["root"].as_str() {
                    None => Place::Unknown,
                    Some(root) => self.place(root),
                };
                self.known.insert(id, place);
            }
        }
        runs.retain(|run| {
            self.known
                .get(&run.id)
                .is_some_and(|place| self.remote || !matches!(place, Place::Elsewhere(_)))
        });
        self
    }

    /// Where a run of the folder `root` is, from here.
    fn place(&self, root: &str) -> Place {
        match self.same(root, &self.root) {
            true => Place::Here,
            false => Place::Elsewhere(literal(root)),
        }
    }

    fn same(&self, a: &str, b: &str) -> bool {
        match self.remote {
            true => same_remote_folder(a, b),
            false => root_key(PathBuf::from(a)) == root_key(PathBuf::from(b)),
        }
    }
}

/// How much sooner than the thread the parts around it shrink.
const GIVES_WAY: f32 = 1000.;

pub(super) struct Session {
    pub places: Places,
    /// An unbound session lists runs to resume instead of starting one.
    pub(super) resume: bool,
    show_unknown: bool,
    show_elsewhere: bool,
    /// A start was refused: it named a folder outside the workspace.
    elsewhere: bool,
    /// The pane's own width, once drawn.
    pub(super) width: Option<Pixels>,
    /// The title it was saved with, shown until its run is read.
    saved_title: Option<String>,
    /// What the person opened in the thread.
    thread: thread::Thread,
    /// The run and the step or gate last shown.
    at: Option<(String, String)>,
    /// The room left under the current step, so that it can start at the top
    /// of the thread; `None` until the run moves on.
    room: Option<Pixels>,
    /// The agents' prose, as rendered.
    reader: document::Reader,
    /// The gate whose note field is open in the dock.
    noting: Option<String>,
    /// The gate whose words the dock scrolls, whether its note is open, and
    /// where they are scrolled to.
    docked: ((String, bool), gpui_kit::ScrollHandle),
    /// The heights of the dock's question, buttons and side line, once drawn: it never
    /// shrinks into them.
    fixed: [Pixels; 3],
    /// "Ask on the side": apart from everything that decides.
    side: side::Side,
    /// The run's chat beside it, and what comes next.
    next: next::Handoff,
}

impl Session {
    /// Whether the run went on to another step or gate since last shown.
    pub(super) fn moved(&mut self, s: &Snapshot) -> bool {
        let at = (s.id.clone(), dock::gate(s));
        let moved = self
            .at
            .as_ref()
            .is_some_and(|(run, was)| *run == at.0 && *was != at.1);
        self.at = Some(at);
        moved
    }

    /// The room left under the current step.
    pub(super) fn room(&self) -> Pixels {
        self.room.unwrap_or_default()
    }

    /// What a poll must sort by folder: the list of an unbound session.
    pub(super) fn to_sort(&self, selected: &Option<String>) -> Option<Places> {
        selected.is_none().then(|| self.places.clone())
    }

    /// Whether `folder` is the one folder this session starts workflows in.
    pub(super) fn only_in(&self, folder: &str) -> bool {
        !self.places.root.is_empty() && self.places.same(folder, &self.places.root)
    }

    /// An unbound session starts workflows only in its workspace. One of
    /// another machine opened with no folder picked takes the one typed.
    pub(super) fn may_send(&mut self, request: &Request, unbound: bool) -> bool {
        self.elsewhere = unbound
            && !self.places.root.is_empty()
            && request.creates()
            && request.params["repository"]
                .as_str()
                .is_some_and(|folder| !self.places.same(folder, &self.places.root));
        !self.elsewhere
    }
}

impl Focusable for WorkflowsView {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl WorkflowsView {
    /// The session of the folder `root` of `host`, bound to `run` when it was
    /// saved with one.
    pub fn session(
        host: Host,
        root: String,
        run: Option<String>,
        resume: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let remote = host.remote();
        let mut view = Self::on(host, root.clone(), window, cx);
        // A new form is told apart from every other, so that none starts
        // with another's goal.
        if run.is_none() {
            view.draft = Some(
                Request::new("runs.create", json!({})).params["key"]
                    .as_str()
                    .unwrap_or_default()
                    .to_owned(),
            );
        }
        view.selected = run;
        view.session = Some(Session {
            places: Places {
                root,
                remote,
                known: BTreeMap::new(),
            },
            resume,
            show_unknown: false,
            show_elsewhere: false,
            elsewhere: false,
            width: None,
            saved_title: None,
            thread: Default::default(),
            at: None,
            room: None,
            reader: Default::default(),
            noting: None,
            docked: Default::default(),
            fixed: Default::default(),
            side: Default::default(),
            next: Default::default(),
        });
        view.open_offered(cx);
        view
    }

    /// Show what its machine offered last at once, and read it again now.
    fn open_offered(&mut self, cx: &mut Context<Self>) {
        let resume = self.session.as_ref().is_some_and(|s| s.resume);
        if self.selected.is_some() || resume {
            return;
        }
        let Ok(target) = self.host.target(cx) else {
            return;
        };
        let held = cx.try_global::<Offered>().and_then(|o| o.0.get(&target));
        if let Some(held) = held.cloned() {
            self.accept_page(Page {
                catalog: held.catalog,
                revision: held.revision,
                template: held.template,
                runs: Vec::new(),
                detail: None,
                service: held.service,
            });
            self.refresh(cx);
        }
    }

    /// Bind to a run the person opened or created.
    pub(super) fn bind(&mut self, id: String, cx: &mut Context<Self>) {
        if self.selected.as_ref() != Some(&id) {
            // Another run's events are read from the start.
            if let Some((_, events)) = self.page.as_mut().and_then(|p| p.detail.as_mut()) {
                events.clear();
            }
            self.selected = Some(id);
            self.retried = None;
            if let Some(session) = &mut self.session {
                session.thread = Default::default();
                (session.at, session.room) = (None, None);
                session.reader = Default::default();
                session.noting = None;
                session.side = Default::default();
                session.next.leave();
            }
            // The saved title named the run it was bound to before.
            self.set_saved_title(None);
            cx.emit(Changed);
        }
    }

    pub fn bound_run(&self) -> Option<&str> {
        self.selected.as_deref()
    }

    /// The machine its service runs on; `None`: this computer.
    pub fn machine(&self) -> Option<&str> {
        self.host.machine_id()
    }

    /// The repository on that machine, as it spells it: of the run shown,
    /// else of the folder it was opened for. `None` on this computer, where
    /// the pane's folder says it.
    pub fn repository(&self) -> Option<String> {
        self.host.machine_id()?;
        let run = self.shown_run().and_then(|s| s.run.repository.as_ref());
        // The engine's copy of a pull request is no project's folder: its
        // review stays with the one it was opened for.
        match run.filter(|repo| !is_pr_store(&repo.root)) {
            Some(repository) => Some(repository.root.clone()),
            None => self.session.as_ref().map(|s| s.places.root.clone()),
        }
    }

    /// The pull request's repository, of the run shown that reviews one: what
    /// its workspace calls the engine's copy it works in.
    pub fn pull_repository(&self) -> Option<String> {
        self.shown_run()?.pull_repository()
    }

    pub fn set_saved_title(&mut self, title: Option<String>) {
        if let Some(session) = &mut self.session {
            session.saved_title = title;
        }
    }

    pub(super) fn shown_run(&self) -> Option<&Snapshot> {
        let (snapshot, _) = self.page.as_ref()?.detail.as_ref()?;
        (self.selected.as_ref() == Some(&snapshot.id)).then_some(snapshot)
    }

    /// The name of its run, as read or else as saved.
    pub fn run_title(&self) -> Option<String> {
        if let Some(run) = self.shown_run() {
            let pull = run.pull_title();
            return Some(pull.unwrap_or_else(|| literal(&plain_title(&run.run.goal))));
        }
        self.session.as_ref()?.saved_title.clone()
    }

    /// What the pane and its tab are called.
    pub fn session_title(&self, cx: &App) -> String {
        if let Some(title) = self.run_title() {
            return title;
        }
        let session = self.session.as_ref();
        text(
            cx,
            match session {
                _ if self.selected.is_some() => "workflows.session.title",
                Some(s) if s.resume => "workflows.session.resume",
                _ => "workflows.session.new",
            },
        )
    }

    /// Whether the run is working, and whether it waits for the person.
    pub fn session_state(&self) -> (bool, bool) {
        self.shown_run().map_or((false, false), |s| {
            (
                s.run.status == "running"
                    && (s.attempt.is_some() || s.automatic || s.running_agents() > 0),
                s.run.status == "waiting_approval" && !s.builds_change(),
            )
        })
    }

    pub(super) fn render_session(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        self.prepare_launchers(window, cx);
        self.prepare_side(window, cx);
        let reveal_now = self.prepare_detail(window, cx);
        // After it: the run's chat is told of what that read.
        self.prepare_next(window, cx);
        // A run that goes on, waits, stops or ends shows its current step.
        if reveal_now == Some(true)
            && let Some(session) = &mut self.session
        {
            session.thread.show_current();
        }
        self.land(window, cx);
        let width = self.session.as_ref().and_then(|s| s.width);
        let wide = width.is_some_and(|w| rail_fits(f32::from(w), f32::from(window.rem_size())));
        let weak = cx.entity().downgrade();
        let measure = canvas(
            move |bounds, window, cx| {
                _ = weak.update(cx, |view, cx| {
                    if let Some(session) = &mut view.session
                        && (session.side.fit(bounds.size.height, window.rem_size())
                            | (session.width != Some(bounds.size.width)))
                    {
                        session.width = Some(bounds.size.width);
                        cx.notify();
                        window.on_next_frame(|window, _| window.refresh());
                    }
                });
            },
            |_, _, _, _| {},
        )
        .absolute()
        .inset_0();
        let root = v_flex()
            .size_full()
            .min_w_0()
            .relative()
            .track_focus(&self.focus)
            .debug_selector(|| "session-root".into())
            .child(measure);
        let run = self
            .page
            .as_ref()
            .and_then(|p| p.detail.as_ref())
            .filter(|_| reveal_now.is_some());
        let shown = run.is_some() && self.sidebar.follow(wide, window, cx);
        if let (Some((s, _)), Some(session)) = (run, &mut self.session) {
            session.follow_gate(s);
        }
        let header = self.header(run.map(|(s, _)| s), shown, cx);
        let conversation = match run {
            Some((s, events)) => self.conversation(s, events, cx),
            None => self.unbound(cx),
        };
        // Start stays in sight under its form, however long that is.
        let start = self
            .page
            .as_ref()
            .filter(|page| {
                let new = self.session.as_ref().is_some_and(|s| !s.resume);
                run.is_none() && self.selected.is_none() && new && !page.revision.slug.is_empty()
            })
            .map(|page| {
                let (_, start) = self.launcher(page, cx);
                div()
                    .flex_none()
                    .min_w_0()
                    .px_4()
                    .pt_2()
                    .pb_3()
                    .text_sm()
                    .text_color(ui::fg())
                    .child(start)
            });
        let column = v_flex()
            .flex_1()
            .min_w_0()
            .h_full()
            .children(self.preparing_bar(cx))
            .children(run.filter(|_| !wide && shown).map(|(s, events)| {
                let mut sidebar = self
                    .sidebar(s, events, cx)
                    .min_h_0()
                    // The conversation keeps the other half.
                    .max_h(relative(0.5))
                    .w_full();
                sidebar.style().flex_shrink = Some(GIVES_WAY);
                // A selection stays in the part it starts in.
                sidebar.contain_text_selection("session-rail-selection")
            }))
            // The thread keeps some lines, until the pane is very short.
            .child(
                self.scroller(vec![conversation])
                    .flex_basis(rems(5.))
                    // Start follows a short form, and a long one scrolls.
                    .when(start.is_some(), |form| form.flex_initial())
                    .contain_text_selection("session-thread-selection"),
            )
            .children(run.map(|(s, events)| {
                self.dock(s, events, window.rem_size(), cx)
                    .contain_text_selection("session-dock-selection")
            }))
            .children(start);
        // Reversed: the sidebar is drawn on the right, and Tab reaches it
        // straight from its toggle, as in a narrow pane.
        root.child(header).child(
            h_flex()
                .flex_row_reverse()
                .flex_1()
                .min_h_0()
                .items_stretch()
                .children(run.filter(|_| wide && shown).map(|(s, events)| {
                    div()
                        .flex_none()
                        .w(rems(RAIL_REMS))
                        .h_full()
                        .flex()
                        .flex_col()
                        .child(
                            self.sidebar(s, events, cx)
                                .flex_1()
                                .min_h_0()
                                .contain_text_selection("session-rail-selection"),
                        )
                }))
                .child(column),
        )
    }

    /// A new workflow's tab opens with the keyboard in the goal.
    fn land(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let new = self.session.as_ref().is_some_and(|s| !s.resume);
        if !self.landed
            && new
            && self.selected.is_none()
            && self.page.is_some()
            && self.focus.is_focused(window)
        {
            self.landed = true;
            self.goal.focus_handle(cx).focus(window, cx);
        }
    }

    /// Before a run is bound: start one, or choose one to resume.
    fn unbound(&self, cx: &Context<Self>) -> Div {
        let body = v_flex()
            .flex_none()
            .min_w_0()
            .gap_3()
            .p_4()
            .text_sm()
            .text_color(ui::fg());
        let Some(session) = &self.session else {
            return body;
        };
        // Bound, but not read: only that run may show here.
        if let Some(id) = &self.selected {
            let which = fill(cx, "workflows.session.run", &[("{id}", literal(id))]);
            let which = copy::text("session-run", which).all(Some(copy::of(literal(id))));
            return body
                .child(div().text_color(ui::muted()).child(which))
                .children(self.trouble(cx))
                .when(self.poll_error.is_none(), |b| b.child(self.loading(cx)));
        }
        let weak = cx.entity().downgrade();
        let mode = ui::segmented_keys(
            "session-mode",
            text(cx, "workflows.session.mode"),
            &[
                text(cx, "workflows.session.new"),
                text(cx, "workflows.session.resume"),
            ],
            Some(usize::from(session.resume)),
            move |selected, _, cx| {
                let resume = *selected == 1;
                _ = weak.update(cx, |view, cx| {
                    // A start still in flight binds this session when it lands.
                    if let Some(session) = &mut view.session
                        && !view.sending
                    {
                        session.resume = resume;
                        cx.emit(Changed);
                        // The launcher reads what it offers.
                        view.generation += 1;
                        view.refresh(cx);
                        cx.notify();
                    }
                });
            },
        );
        let mut body = body
            .child(h_flex().flex_wrap().child(mode))
            .children(self.trouble(cx))
            .children(self.engine_line(cx))
            .when(session.elsewhere, |b| {
                let said = text(
                    cx,
                    match self.host.remote() {
                        true => "workflows.session.elsewhereThere",
                        false => "workflows.session.elsewhere",
                    },
                );
                b.child(
                    copy::notice("session-elsewhere", NoticeLevel::Warning, &said, cx)
                        .debug_selector(|| "session-elsewhere".into()),
                )
            });
        let Some(page) = &self.page else {
            return body.when(self.poll_error.is_none(), |b| b.child(self.loading(cx)));
        };
        if !session.resume {
            // Switched to just now: what it offers is being read.
            if page.revision.slug.is_empty() {
                return body.child(self.loading(cx));
            }
            let (form, _) = self.launcher(page, cx);
            return body.child(form.min_w_0());
        }
        let runs = |keep: fn(&Place) -> bool| {
            page.runs
                .iter()
                .enumerate()
                .filter(move |(_, run)| session.places.known.get(&run.id).is_some_and(keep))
        };
        let here: fn(&Place) -> bool = |place| *place == Place::Here;
        let unplaced: fn(&Place) -> bool = |place| *place == Place::Unknown;
        let (heading, none) = match self.host.name(cx) {
            Some(machine) => {
                let of = [
                    ("{folder}", literal(folder_name(&session.places.root))),
                    ("{machine}", machine),
                ];
                (
                    fill(cx, "workflows.session.runsThere", &of),
                    fill(cx, "workflows.session.noRunsThere", &of),
                )
            }
            None => (
                text(cx, "workflows.session.runs"),
                text(cx, "workflows.session.noRuns"),
            ),
        };
        body = body.child(copy::label("session-runs", heading));
        if runs(here).next().is_none() {
            body = body.child(copy::text("session-no-runs", none));
        }
        body = body
            .child(v_flex().children(runs(here).map(|(i, run)| self.run_row(page, i, run, cx))));
        let unknown = runs(unplaced).count();
        if unknown > 0 {
            let show = self.more_runs(
                "session-unplaced",
                "workflows.session.unplaced",
                unknown,
                |session| &mut session.show_unknown,
                cx,
            );
            body =
                body.child(h_flex().child(show))
                    .when(session.show_unknown, |b| {
                        b.child(v_flex().children(
                            runs(unplaced).map(|(i, run)| self.run_row(page, i, run, cx)),
                        ))
                    });
        }
        // Kept only for another machine, where the folder was picked.
        let other: fn(&Place) -> bool = |place| matches!(place, Place::Elsewhere(_));
        let others = runs(other).count();
        if others == 0 {
            return body;
        }
        let show = self.more_runs(
            "session-other-folders",
            "workflows.session.otherFolders",
            others,
            |session| &mut session.show_elsewhere,
            cx,
        );
        body.child(h_flex().child(show))
            .when(session.show_elsewhere, |b| {
                b.child(v_flex().children(runs(other).map(|(i, run)| {
                    let folder = match session.places.known.get(&run.id) {
                        Some(Place::Elsewhere(folder)) => folder.clone(),
                        _ => String::new(),
                    };
                    let id = format!("run-folder-{}", run.id);
                    v_flex().child(self.run_row(page, i, run, cx)).child(
                        div()
                            .px_2()
                            .min_w_0()
                            .truncate()
                            .text_xs()
                            .text_color(ui::muted())
                            .child(copy::text(id, folder)),
                    )
                })))
            })
    }

    /// A button that shows or folds runs the list leaves out.
    fn more_runs(
        &self,
        id: &'static str,
        label: &'static str,
        count: usize,
        shown: fn(&mut Session) -> &mut bool,
        cx: &Context<Self>,
    ) -> ActionButton {
        ActionButton::new(id)
            .copyable()
            .small()
            .ghost()
            .debug_selector(move || id.into())
            .label(fill(cx, label, &[("{n}", count.to_string())]))
            .on_click(cx.listener(move |view, _, _, cx| {
                if let Some(session) = &mut view.session {
                    let open = shown(session);
                    *open = !*open;
                    cx.notify();
                }
            }))
    }

    /// The run, or the runs, are still being read.
    fn loading(&self, cx: &App) -> Div {
        let said = match self.host.name(cx) {
            Some(machine) => fill(cx, "workflows.connecting", &[("{machine}", machine)]),
            None => text(cx, "workflows.loading"),
        };
        self.waiting("loading", said)
    }

    /// Something is still being read: a spinner and what it is.
    pub(super) fn waiting(&self, id: &'static str, said: String) -> Div {
        h_flex()
            .gap_2()
            .child(ui::spinner(gpui_kit::component::Size::Small, ui::muted()))
            .child(copy::text(id, said))
    }
}

#[cfg(test)]
#[path = "session/guided_tests.rs"]
mod guided_tests;
