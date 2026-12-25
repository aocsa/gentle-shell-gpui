//! A workflow session: the pane of a workspace that drives one run as a
//! conversation. It never attaches, replaces or closes a run by itself.
use super::view::fill;
use super::*;
use crate::features::workspaces::root_key;
use crate::platform::workflows::call;
use crate::shared::{button::ActionButton, language::text, ui};
use gentle_core::workflows::{RAIL_REMS, Summary, field, literal, rail_fits};
use gpui_kit::assets::IconName;
use gpui_kit::component::{Icon, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use std::collections::BTreeMap;
use std::path::PathBuf;

/// Where a listed run works, as far as its pinned repository says.
#[derive(Clone, Copy, PartialEq)]
enum Place {
    Here,
    /// The run names no folder.
    Unknown,
    Elsewhere,
}

#[derive(Clone)]
pub(super) struct Places {
    root: String,
    /// A run's repository is pinned when it is created, so it is read once.
    known: BTreeMap<String, Place>,
}

impl Places {
    /// Keep the runs this workspace may resume. A run that cannot be read now
    /// is not offered, and is asked again at the next poll.
    pub(super) fn sort(mut self, runs: &mut Vec<Summary>) -> Self {
        runs.retain(|run| {
            if !self.known.contains_key(&run.id)
                && let Ok(snapshot) = call::<Value>("runs.get", json!({"id":run.id}))
                && snapshot["id"] == run.id.as_str()
            {
                let place = match snapshot["run"]["repository"]["root"].as_str() {
                    None => Place::Unknown,
                    Some(root) if same_folder(root, &self.root) => Place::Here,
                    Some(_) => Place::Elsewhere,
                };
                self.known.insert(run.id.clone(), place);
            }
            self.known
                .get(&run.id)
                .is_some_and(|place| *place != Place::Elsewhere)
        });
        self
    }
}

fn same_folder(a: &str, b: &str) -> bool {
    root_key(PathBuf::from(a)) == root_key(PathBuf::from(b))
}

pub(super) struct Session {
    pub places: Places,
    /// An unbound session lists runs to resume instead of starting one.
    resume: bool,
    show_unknown: bool,
    /// A start was refused: it named a folder outside the workspace.
    elsewhere: bool,
    /// The pane's own width, once drawn.
    width: Option<Pixels>,
    /// The title it was saved with, shown until its run is read.
    saved_title: Option<String>,
}

impl Session {
    /// What a poll must sort by folder: the list of an unbound session.
    pub(super) fn to_sort(&self, selected: &Option<String>) -> Option<Places> {
        selected.is_none().then(|| self.places.clone())
    }

    /// An unbound session starts workflows only in its workspace.
    pub(super) fn may_send(&mut self, request: &Request, unbound: bool) -> bool {
        self.elsewhere = unbound
            && request.creates()
            && request.params["repository"]
                .as_str()
                .is_some_and(|folder| !same_folder(folder, &self.places.root));
        !self.elsewhere
    }
}

impl Focusable for WorkflowsView {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl WorkflowsView {
    /// The session of the workspace folder `root`, bound to `run` when it was
    /// saved with one.
    pub fn session(
        root: String,
        run: Option<String>,
        resume: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let mut view = Self::new(root.clone(), window, cx);
        view.selected = run;
        view.session = Some(Session {
            places: Places {
                root,
                known: BTreeMap::new(),
            },
            resume,
            show_unknown: false,
            elsewhere: false,
            width: None,
            saved_title: None,
        });
        view
    }

    /// Bind to a run the person opened or created.
    pub(super) fn bind(&mut self, id: String, cx: &mut Context<Self>) {
        if self.selected.as_ref() != Some(&id) {
            self.selected = Some(id);
            // The saved title named the run it was bound to before.
            self.set_saved_title(None);
            cx.emit(Changed);
        }
    }

    pub fn bound_run(&self) -> Option<&str> {
        self.selected.as_deref()
    }

    pub fn set_saved_title(&mut self, title: Option<String>) {
        if let Some(session) = &mut self.session {
            session.saved_title = title;
        }
    }

    fn shown_run(&self) -> Option<&Snapshot> {
        let (snapshot, _) = self.page.as_ref()?.detail.as_ref()?;
        (self.selected.as_ref() == Some(&snapshot.id)).then_some(snapshot)
    }

    /// The name of its run, as read or else as saved.
    pub fn run_title(&self) -> Option<String> {
        if let Some(run) = self.shown_run() {
            return Some(literal(run.run.goal.lines().next().unwrap_or_default()));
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
        let reveal_now = self.prepare_detail(window, cx);
        let width = self.session.as_ref().and_then(|s| s.width);
        let wide = width.is_some_and(|w| rail_fits(f32::from(w), f32::from(window.rem_size())));
        let weak = cx.entity().downgrade();
        let measure = canvas(
            move |bounds, window, cx| {
                _ = weak.update(cx, |view, cx| {
                    if let Some(session) = &mut view.session
                        && session.width != Some(bounds.size.width)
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
        let title = self.session_title(cx);
        let shown = run.is_some() && self.sidebar.follow(wide, window, cx);
        // In a narrow pane the state and Progress take another row.
        let header = ui::screen_header()
            .flex_wrap()
            .child(
                Icon::new(IconName::Workflow)
                    .small()
                    .text_color(ui::muted()),
            )
            .child(
                div()
                    .debug_selector(|| "session-title".into())
                    .flex_1()
                    .min_w(rems(8.))
                    .truncate()
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(ui::fg())
                    .child(title),
            )
            .children(run.map(|(s, _)| self.run_chip(s, cx).flex_none()))
            .children(run.map(|_| self.sidebar_toggle(shown, cx)));
        let conversation = match (run, reveal_now) {
            (Some((s, events)), Some(reveal_now)) => self.conversation(s, events, reveal_now, cx),
            _ => self.unbound(cx),
        };
        // A side prompt belongs under these actions, and must never feed them.
        let actions = run.map(|(s, _)| self.footer(s, cx));
        let column = v_flex()
            .flex_1()
            .min_w_0()
            .h_full()
            .children(self.preparing_bar(cx))
            .children(run.filter(|_| !wide && shown).map(|(s, events)| {
                self.sidebar(s, events, cx)
                    .flex_none()
                    // The conversation keeps the other half.
                    .max_h(relative(0.5))
                    .w_full()
            }))
            .child(self.scroller(vec![conversation]))
            .children(actions);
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
                        .child(self.sidebar(s, events, cx).flex_1().min_h_0())
                }))
                .child(column),
        )
    }

    /// The run's inputs, outputs and open questions, oldest first.
    fn conversation(
        &self,
        s: &Snapshot,
        events: &[Event],
        reveal_now: bool,
        cx: &Context<Self>,
    ) -> Div {
        let said = |selector: &'static str, body: &str| {
            v_flex()
                .debug_selector(move || selector.into())
                .min_w_0()
                .p_3()
                .gap_1()
                .rounded_lg()
                .bg(ui::raised())
                .child(ui::section_label(text(cx, "workflows.session.you")))
                .child(div().min_w_0().child(literal(body)))
        };
        let history = s.history.iter().flat_map(|pair| {
            [
                div()
                    .min_w_0()
                    .text_color(ui::muted())
                    .child(literal(field(pair, "question"))),
                said("session-answer", field(pair, "answer")),
            ]
        });
        let notes = s
            .notes
            .iter()
            .map(|note| said("session-note", field(note, "note")));
        v_flex()
            .flex_none()
            .min_w_0()
            .relative()
            .gap_3()
            .p_4()
            .text_sm()
            .text_color(ui::fg())
            .when(self.reveal_detail, |c| c.child(self.reveal(None, cx)))
            .child(said("session-input", &s.run.goal))
            .children(history)
            .children(notes)
            .child(self.results(s, cx))
            .children(self.trouble(cx))
            .child(self.now_card(s, reveal_now, cx))
            .children(self.details_block(s, events, cx))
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
            return body
                .child(div().text_color(ui::muted()).child(which))
                .children(self.trouble(cx))
                .when(self.poll_error.is_none(), |b| {
                    b.child(text(cx, "workflows.loading"))
                });
        }
        let weak = cx.entity().downgrade();
        let mode = ui::segmented(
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
                        cx.notify();
                    }
                });
            },
        );
        let mut body = body
            .child(h_flex().flex_wrap().child(mode))
            .children(self.trouble(cx))
            .when(session.elsewhere, |b| {
                b.child(
                    div()
                        .debug_selector(|| "session-elsewhere".into())
                        .text_color(ui::warning())
                        .child(text(cx, "workflows.session.elsewhere")),
                )
            });
        let Some(page) = &self.page else {
            return body.when(self.poll_error.is_none(), |b| {
                b.child(text(cx, "workflows.loading"))
            });
        };
        if !session.resume {
            return body.child(self.launcher(page, cx).min_w_0());
        }
        let runs = |place: Place| {
            page.runs
                .iter()
                .enumerate()
                .filter(move |(_, run)| session.places.known.get(&run.id) == Some(&place))
        };
        body = body.child(ui::section_label(text(cx, "workflows.session.runs")));
        if runs(Place::Here).next().is_none() {
            body = body.child(text(cx, "workflows.session.noRuns"));
        }
        body = body.child(
            v_flex().children(runs(Place::Here).map(|(i, run)| self.run_row(page, i, run, cx))),
        );
        let unknown = runs(Place::Unknown).count();
        if unknown == 0 {
            return body;
        }
        let show = ActionButton::new("session-unplaced")
            .small()
            .ghost()
            .debug_selector(|| "session-unplaced".into())
            .label(fill(
                cx,
                "workflows.session.unplaced",
                &[("{n}", unknown.to_string())],
            ))
            .on_click(cx.listener(|view, _, _, cx| {
                if let Some(session) = &mut view.session {
                    session.show_unknown = !session.show_unknown;
                    cx.notify();
                }
            }));
        body.child(h_flex().child(show))
            .when(session.show_unknown, |b| {
                b.child(
                    v_flex().children(
                        runs(Place::Unknown).map(|(i, run)| self.run_row(page, i, run, cx)),
                    ),
                )
            })
    }
}
