use super::*;
use crate::platform::workflows::{Failure, NoTarget};
mod proposal;
mod publication;
mod run;
use super::session::Note;
use crate::shared::{button::ActionButton, copy, language::text, ui};
use gentle_core::workflows::{literal, optimization::leftovers};
use gpui_kit::assets::IconName;
use gpui_kit::base::ElementExt as _;
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::{Icon, Selectable as _, Sizable as _, h_flex, input::Textarea, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
pub(super) use proposal::{activity_line, job_title};
pub(super) use run::drives_itself;

/// An action as one button showed it: nothing else is ever sent for it.
pub(super) struct Shown {
    id: String,
    seq: u64,
    action: String,
    params: Option<Value>,
    ticket: Option<Ticket>,
    /// The publication preview was read: this press confirms.
    publishing: bool,
    /// The press that confirms a cancel.
    confirming: bool,
}

impl Shown {
    /// Whether everything it needs is there.
    pub(super) fn ready(&self) -> bool {
        self.params.is_some()
    }
}

impl Shown {
    /// From a menu a cancel is only asked, never confirmed.
    pub(super) fn ask_first(&mut self) {
        self.confirming = false;
    }
}

pub(super) fn message(error: &Error, cx: &App) -> String {
    message_at(error, None, cx)
}

/// `message`, naming the machine the request was for.
fn message_at(error: &Error, machine: Option<String>, cx: &App) -> String {
    let there = |line: &'static str, why: &str| {
        let machine = machine
            .clone()
            .unwrap_or_else(|| text(cx, "workflows.thatMachine"));
        let said = fill(cx, line, &[("{machine}", machine), ("{why}", literal(why))]);
        said.trim_end().to_owned()
    };
    match error {
        Error::Remote(failure) => match failure {
            Failure::Unreachable(why) => there("workflows.remote.unreachable", why),
            Failure::NotInstalled => there("workflows.remote.notInstalled", ""),
            Failure::NotRunning(why) => there("workflows.remote.notRunning", why),
            Failure::Incompatible(_) => there("workflows.remote.incompatible", ""),
            Failure::Lost => there("workflows.remote.lost", ""),
            Failure::Invalid => there("workflows.remote.invalid", ""),
            Failure::TooLarge => there("workflows.remote.tooLarge", ""),
            Failure::Busy => there("workflows.remote.busy", ""),
            Failure::NoServer => there("workflows.remote.notSsh", ""),
            Failure::Service(message) => literal(message),
        },
        Error::Place(NoTarget::NotSsh) => there("workflows.remote.notSsh", ""),
        Error::Place(NoTarget::Refused) => there("workflows.remote.refused", ""),
        Error::Place(NoTarget::Removed) => there("workflows.remote.removed", ""),
        #[cfg(unix)]
        Error::Offline => text(cx, "workflows.offline"),
        #[cfg(unix)]
        Error::Unsafe => text(cx, "workflows.unsafe"),
        #[cfg(unix)]
        Error::Version => text(cx, "workflows.version"),
        #[cfg(unix)]
        Error::Service(message) => literal(message),
        #[cfg(not(unix))]
        Error::Unsupported => text(cx, "workflows.unsupported"),
        Error::Invalid => text(cx, "workflows.error"),
    }
}

/// A change run its optimization dropped, which nobody cancelled by hand.
pub(super) fn dropped_chip(selector: String, pressed: bool, cx: &App) -> Div {
    div()
        .flex_none()
        .debug_selector(|| selector.clone())
        .child(status((&selector, pressed), "dropped", None, None, cx))
}

/// `id` names the chip's text among those of the view, and whether what
/// holds it is pressed.
fn status(
    (id, pressed): (&str, bool),
    value: &str,
    snapshot: Option<&Snapshot>,
    node: Option<&str>,
    cx: &App,
) -> Div {
    let chip = |said: String, color| {
        let words = copy::text(format!("state-{id}"), said);
        let words = if pressed { words.pressed() } else { words };
        copy::chip(words, color)
    };
    if value == "waiting_approval" {
        let label = snapshot.map(Snapshot::waiting_label).unwrap_or(match node {
            Some("topics-confirm") => "workflows.waitTopics",
            Some("accept" | "choose" | "review" | "implement") => "workflows.waitDecision",
            Some("open-pr") => "workflows.waitPublish",
            Some("optimize") => "workflows.waitDecision",
            Some("clarify" | "architect") => "workflows.waitAnswers",
            _ => "workflows.waiting",
        });
        return chip(text(cx, label), ui::warning());
    }
    let (key, color) = match value {
        // Nothing works until the person says so.
        "running" if snapshot.is_some_and(Snapshot::awaits_step) => {
            let ready = chip(text(cx, "workflows.readyStep"), ui::warning());
            return ready.debug_selector(|| "run-state-ready".into());
        }
        "running" => ("workflows.running", ui::info()),
        "paused" => ("workflows.paused", ui::warning()),
        "completed" => ("workflows.completed", ui::success()),
        "cancelled" => ("workflows.cancelled", ui::muted()),
        // Not a status of the service: a change run its optimization ended.
        "dropped" => ("workflows.dropped", ui::muted()),
        "failed" => ("workflows.failed", ui::danger()),
        _ => return chip(literal(value), ui::muted()),
    };
    let selector = format!("run-state-{value}");
    chip(text(cx, key), color).debug_selector(move || selector)
}

/// Replace `{name}` placeholders of a catalog text.
pub(super) fn fill(cx: &App, key: &'static str, values: &[(&str, String)]) -> String {
    values
        .iter()
        .fold(text(cx, key), |out, (name, value)| out.replace(name, value))
}

/// A wrapping line of text, found by tests under `selector`.
pub(super) fn line(selector: impl Into<String>, content: String) -> Div {
    let selector: String = selector.into();
    let said = copy::text(format!("line-{selector}"), content);
    div().min_w_0().debug_selector(|| selector).child(said)
}

/// What cleanup left behind, each entry shown as the service wrote it.
pub(super) fn left_behind(prefix: &'static str, value: &Value, cx: &App) -> Option<Div> {
    let entries = leftovers(value);
    if entries.is_empty() {
        return None;
    }
    let title = line(
        format!("{prefix}-leftovers"),
        text(cx, "workflows.optLeftovers"),
    );
    let block = v_flex().min_w_0().text_color(ui::warning()).child(title);
    Some(entries.iter().enumerate().fold(block, |block, (i, left)| {
        block.child(line(format!("{prefix}-leftover-{i}"), literal(left)))
    }))
}

/// Which workflows this service does not have yet, and the command that adds one.
fn import_hint(page: &Page, machine: Option<String>, cx: &App) -> Option<Div> {
    let missing = page.service.missing_imports(&page.catalog);
    let last = missing.len().checked_sub(1)?;
    let names = missing.iter().enumerate().map(|(i, (id, key))| {
        let end = if i == last { "." } else { "," };
        line(*id, format!("{}{end}", text(cx, key)))
    });
    Some(
        v_flex()
            .min_w_0()
            .debug_selector(|| "workflow-import-hint".into())
            .text_color(ui::muted())
            .child(
                h_flex()
                    .flex_wrap()
                    .gap_x_1()
                    .child(copy::text(
                        "import-missing",
                        text(cx, "workflows.importMissing"),
                    ))
                    .children(names),
            )
            .child(div().min_w_0().child(copy::text(
                "import-how",
                match machine {
                    Some(machine) => {
                        fill(cx, "workflows.importHowThere", &[("{machine}", machine)])
                    }
                    None => text(cx, "workflows.importHow"),
                },
            )))
            .child(copy::hover(
                "import-command",
                div().min_w_0().font_family(ui::mono()).child(copy::text(
                    "import-command-text",
                    text(cx, "workflows.importCommand"),
                )),
                copy::of(text(cx, "workflows.importCommand")),
                cx,
            )),
    )
}

/// About six and a half rows, so that a cut row says there are more.
const RUNS_HEIGHT: f32 = 15.;

fn runs_heading(count: usize, cx: &App) -> String {
    format!("{} · {count}", text(cx, "workflows.runs"))
}

impl WorkflowsView {
    pub(super) fn launcher(&self, page: &Page, cx: &Context<Self>) -> Div {
        let mut options = h_flex().flex_wrap().gap_2();
        // Marked as picked at once, though its page is still to be read.
        let chosen = self.choice.as_ref().unwrap_or(&page.revision);
        for (i, item) in page.catalog.iter().enumerate() {
            let revision = item.clone();
            let slug = item.slug.clone();
            let picked = item == chosen && !self.builtin_chosen(page) && !self.bench_chosen(page);
            let button = ActionButton::new(("template", i))
                .copyable()
                .small()
                .debug_selector(move || format!("template-{slug}"))
                .selected(picked)
                .label(format!("{} · #{}", literal(&item.slug), item.version))
                .on_click(cx.listener(move |view, _, window, cx| {
                    // What is typed stays; the cursor goes to it.
                    view.goal.focus_handle(cx).focus(window, cx);
                    view.implementation.chosen = false;
                    view.optimization.chosen = false;
                    view.choice = Some(revision.clone());
                    view.generation += 1;
                    view.refresh(cx);
                    cx.notify();
                }));
            let selector = format!("template-picked-{}", item.slug);
            options = options.child(match picked {
                true => div()
                    .debug_selector(move || selector)
                    .child(button)
                    .into_any_element(),
                false => button.into_any_element(),
            });
        }
        // A run may still be pinned to an older revision. Edit the latest.
        let latest = page
            .catalog
            .iter()
            .filter(|r| r.slug == page.revision.slug)
            .max_by_key(|r| r.version)
            .unwrap_or(&page.revision)
            .clone();
        let edit = ActionButton::new("workflow-edit")
            .copyable()
            .small()
            .debug_selector(|| "workflow-edit".into())
            .label(text(cx, "workflows.edit"))
            .disabled(
                self.sending
                    || self.failure.is_some()
                    || self.choice.as_ref() != Some(&page.revision),
            )
            .on_click(cx.listener(move |v, _, window, cx| {
                let request = Request {
                    method: "templates.get".into(),
                    params: json!(latest),
                };
                v.send(Some(request), window, cx);
            }));
        // The built-in Implementation graph is not a template of the catalog.
        // A session has no editor: closing its tab would drop a draft unasked.
        if self.session.is_none() && !self.builtin_chosen(page) && !self.bench_chosen(page) {
            options = options.child(edit);
        }
        if page.service.builtin(&page.catalog) {
            options = options.child(self.implementation_option(cx));
        }
        if page.service.builtin_optimization(&page.catalog) {
            options = options.child(self.optimization_option(cx));
        }
        if let Some(hint) = import_hint(page, self.host.name(cx), cx) {
            options = v_flex().gap_2().min_w_0().child(options).child(hint);
        }
        // What shows below is still the last template's; Start waits.
        if chosen != &page.revision && self.poll_error.is_none() {
            let said = text(cx, "workflows.loadingTemplate");
            let loading = self
                .waiting("loading-template", said)
                .debug_selector(|| "template-loading".into());
            options = v_flex().gap_2().min_w_0().child(options).child(loading);
        }
        if self.implementing(page) {
            return self.implementation_launcher(page, options, cx);
        }
        if self.optimizing(page) {
            return self.optimization_launcher(page, options, cx);
        }
        // The built-in template of this name measures nothing: say so where
        // measured optimization could be meant.
        let drafts_only = page.service.optimization
            && page.revision.builtin
            && page.revision.slug == "optimization";
        let phases = page.template.main_path().join(" → ");
        let form = &self.forms[&page.form_key()];
        let pull = page.template.repository == "pull-request";
        let local = page.template.local_review();
        let valid = form.params(page, cx).is_some()
            && (!pull
                || gentle_core::workflows::review::valid_pull(self.goal.read(cx).value().as_ref()));
        let disabled = !valid
            || self.poll_error.is_some()
            || self.sending
            || self.failure.is_some()
            || self.choice.as_ref() != Some(&page.revision)
            || self.goal.read(cx).value().to_string().trim().is_empty();
        // Where the first step is an agent's, Start goes on by itself.
        // Only a Planning run goes on until it needs the person.
        let starts = page.template.planning
            && page.template.nodes.iter().any(|node| {
                node.id == page.template.entry
                    && matches!(node.r#type.as_str(), "agent" | "fanout" | "items")
            });
        let text_only = !local
            && !pull
            && page.template.repository != "read"
            && !page.template.needs_repository();
        let link = gentle_core::workflows::review::pull_link(self.goal.read(cx).value().as_ref())
            .filter(|_| text_only);
        let revision = page.revision.clone();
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
            .on_click(cx.listener(move |view, event: &ClickEvent, window, cx| {
                let goal = view.goal.read(cx).value().to_string();
                if event.click_count() <= 1
                    && !goal.trim().is_empty()
                    && let Some(page) = &view.page
                    && page.revision == revision
                    && let Some(request) = view.forms[&page.form_key()].create(page, goal, cx)
                {
                    view.send(Some(request), window, cx);
                }
            }));
        ui::card()
            .gap_2()
            .p_3()
            .flex_none()
            .child(copy::label(
                "launcher-template",
                text(cx, "workflows.template"),
            ))
            .child(options)
            .child(
                div()
                    .text_color(ui::muted())
                    .child(copy::text("launcher-phases", literal(&phases))),
            )
            .when(drafts_only, |card| {
                card.child(
                    div()
                        .debug_selector(|| "opt-draft-note".into())
                        .text_color(ui::warning())
                        .child(copy::text(
                            "launcher-draft-note",
                            text(cx, "workflows.optDraftNote"),
                        )),
                )
            })
            .when(
                page.template.needs_repository() || page.template.params.is_some(),
                |card| card.child(form.render(&page.template, page.service.fixes, cx)),
            )
            .child(copy::label(
                "launcher-goal",
                text(
                    cx,
                    if pull {
                        "workflows.prRef"
                    } else {
                        "workflows.goal"
                    },
                ),
            ))
            .child(Textarea::new(&self.goal).h(if pull { rems(3.) } else { rems(6.) }))
            .when(pull && !valid, |c| {
                c.child(div().text_color(ui::warning()).child(copy::text(
                    "launcher-example",
                    text(cx, "workflows.example"),
                )))
            })
            .when_some(link, |card, link| {
                card.child(self.pull_hint(page, link, cx))
            })
            .child(
                h_flex().gap_2().child(start).child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .when(local, |note| note.debug_selector(|| "local-note".into()))
                        .when(starts, |note| {
                            note.debug_selector(|| "launch-note-starts".into())
                        })
                        .child(copy::text(
                            "launcher-note",
                            text(
                                cx,
                                if local {
                                    "workflows.localNote"
                                } else if pull {
                                    "workflows.noTurn"
                                } else if page.template.repository == "read" {
                                    match starts {
                                        true => "workflows.readOnlyStarts",
                                        false => "workflows.readOnly",
                                    }
                                } else if page.template.needs_repository() {
                                    match starts {
                                        true => "workflows.pinStarts",
                                        false => "workflows.pin",
                                    }
                                } else {
                                    match starts {
                                        true => "workflows.draftStarts",
                                        false => "workflows.draft",
                                    }
                                },
                            ),
                        )),
                ),
            )
    }

    /// A text-only workflow cannot open a pull request: offer the one that can.
    fn pull_hint(&self, page: &Page, link: String, cx: &Context<Self>) -> Div {
        let review = page
            .catalog
            .iter()
            .filter(|r| r.slug == "pr-review")
            .max_by_key(|r| r.version)
            .cloned();
        v_flex()
            .gap_2()
            .min_w_0()
            .debug_selector(|| "pull-hint".into())
            .child(
                div()
                    .text_color(ui::warning())
                    .child(copy::text("pull-hint-text", text(cx, "workflows.pullHint"))),
            )
            .when_some(review, |hint, review| {
                hint.child(
                    h_flex().child(
                        ActionButton::new("pull-hint-use")
                            .copyable()
                            .small()
                            .debug_selector(|| "pull-hint-use".into())
                            .label(text(cx, "workflows.pullHintUse"))
                            .on_click(cx.listener(move |view, _, window, cx| {
                                view.choice = Some(review.clone());
                                let link = link.clone();
                                view.goal.update(cx, |s, cx| s.set_value(link, window, cx));
                                view.generation += 1;
                                view.refresh(cx);
                                cx.notify();
                            })),
                    ),
                )
            })
    }

    /// One of the run's actions as the footer offers it now, or `None` for one
    /// with no button.
    pub(super) fn action_button(
        &self,
        s: &Snapshot,
        action: &str,
        cx: &Context<Self>,
    ) -> Option<ActionButton> {
        let shown = self.shown_action(s, action, cx);
        let label = match action {
            "publish" if shown.publishing => "workflows.github",
            "publish" => "workflows.reviewPublication",
            "review.reconcile" => "workflows.reconcile",
            "runs.step" if s.current().is_some_and(|n| n.r#type == "pull-request") => {
                "workflows.readPr"
            }
            "runs.publish" => "workflows.reconcile",
            "continue" => "workflows.continue",
            "skip" => "workflows.skip",
            "runs.continue" => "workflows.auto",
            "runs.retry" => "workflows.again",
            "runs.step" if s.next_turns.is_some() => "workflows.one",
            "answers.submit" => "workflows.send",
            "confirmed" => "workflows.confirmTopics",
            "rework" if s.requires_note() => "workflows.changes",
            "runs.step" => "workflows.step",
            "runs.pause" => "workflows.pause",
            "runs.resume" => "workflows.resume",
            "runs.cancel" | "cancel" if shown.confirming => "workflows.confirm",
            "runs.cancel" | "cancel" => "workflows.cancel",
            "approved" => "workflows.approve",
            "rejected" => "workflows.reject",
            "rework" => "workflows.rework",
            _ => return None,
        };
        // With answers missing, Send is pressed to find the first of them.
        let fields = &self.planning.fields;
        let missing = action == "answers.submit"
            && shown.params.is_none()
            && fields
                .iter()
                .any(|(f, _)| f.read(cx).value().trim().is_empty());
        let disabled = shown.params.is_none() && !missing
            || self.sending
            || self.failure.is_some()
            || self.poll_error.is_some();
        let selector = if shown.params.is_none() {
            format!("{action}-disabled")
        } else {
            action.to_owned()
        };
        let mut caption = text(cx, label);
        if matches!(action, "runs.step" | "runs.retry")
            && !s.current().is_some_and(|n| n.r#type == "pull-request")
            && let Some(turns) = s.next_turns
        {
            let unit = if turns == 1 {
                "workflows.turn"
            } else {
                "workflows.turns"
            };
            caption.push_str(&format!(" · {turns} {}", text(cx, unit)));
        }
        let button = ActionButton::new(SharedString::from(action.to_owned()))
            .copyable()
            .small()
            .debug_selector(move || selector)
            .when(action == "runs.continue", |b| b.primary())
            .label(caption)
            .disabled(disabled)
            .on_click(cx.listener(move |view, event: &ClickEvent, window, cx| {
                if event.click_count() <= 1 {
                    view.act(&shown, window, cx);
                }
            }));
        Some(button)
    }

    /// What pressing `action` would do, as the run stands now.
    pub(super) fn shown_action(&self, s: &Snapshot, action: &str, cx: &App) -> Shown {
        Shown {
            id: s.id.clone(),
            seq: s.seq,
            action: action.to_owned(),
            params: self.planning.params(s, action, cx),
            ticket: s.ticket(),
            publishing: action == "publish" && self.pending.is_some(),
            confirming: self
                .confirm
                .as_ref()
                .is_some_and(|(seq, name)| *seq == s.seq && name == action),
        }
    }

    /// Press one of the run's actions.
    pub(super) fn act(&mut self, shown: &Shown, window: &mut Window, cx: &mut Context<Self>) {
        if self.poll_error.is_some() || self.selected.as_ref() != Some(&shown.id) {
            return;
        }
        let action = shown.action.as_str();
        if action == "publish" {
            let Some(ticket) = &shown.ticket else {
                return;
            };
            if shown.publishing {
                if let Some(request) = self.confirm_publication(ticket) {
                    self.send(Some(request), window, cx);
                }
            } else if self
                .page
                .as_ref()
                .and_then(|p| p.detail.as_ref()?.0.ticket())
                .as_ref()
                == Some(ticket)
            {
                self.queue_preview(shown.ticket.clone());
                cx.notify();
            }
            return;
        }
        self.queue_preview(None);
        if matches!(action, "runs.cancel" | "cancel") && !shown.confirming {
            self.confirm = Some((shown.seq, shown.action.clone()));
            cx.notify();
        } else if let Some(params) = &shown.params {
            self.send(Some(Request::new(action, params.clone())), window, cx);
        } else if action == "answers.submit" {
            let mut fields = self.planning.fields.iter();
            let empty = fields.find(|(f, _)| f.read(cx).value().trim().is_empty());
            if let Some(field) = empty.map(|(field, _)| field.clone()) {
                field.focus_handle(cx).focus(window, cx);
                self.seek = Some(field.entity_id());
                cx.notify();
            }
        }
    }

    /// Withdraws a confirmation, where one is pending.
    pub(super) fn keep_button(&self, s: &Snapshot, cx: &Context<Self>) -> Option<ActionButton> {
        let confirm = self.confirm.as_ref().is_some_and(|(seq, _)| *seq == s.seq);
        (confirm || self.pending.is_some() && s.publication.is_some()).then(|| {
            ActionButton::new("keep")
                .copyable()
                .small()
                .debug_selector(|| "keep".into())
                .label(text(cx, "workflows.keep"))
                .on_click(cx.listener(|view, _, _, cx| {
                    view.queue_preview(None);
                    cx.notify();
                }))
        })
    }

    /// What the gate's answer starts, where the run goes on by itself after it.
    /// While answers are missing, how many are there.
    pub(super) fn answers_counted(&self, s: &Snapshot, cx: &App) -> Option<String> {
        if !s.actions().contains(&"answers.submit") {
            return None;
        }
        let fields = self.planning.fields.iter();
        let written = fields.filter(|(f, _)| !f.read(cx).value().trim().is_empty());
        let (n, m) = (written.count(), s.questions.len());
        let counts = [("{n}", n.to_string()), ("{m}", m.to_string())];
        (n < m).then(|| fill(cx, "workflows.answered", &counts))
    }

    pub(super) fn goes_on(&self, s: &Snapshot, cx: &App) -> Option<String> {
        let offered = s.actions();
        let on = |next: &String| s.run.template.phases().any(|node| node.id == *next);
        let key = if offered.contains(&"answers.submit") {
            "workflows.answersContinue"
        } else if offered.contains(&"confirmed")
            && s.current()
                .and_then(|node| node.next.get("confirmed"))
                .is_some_and(on)
        {
            "workflows.topicsContinue"
        } else {
            return None;
        };
        Some(text(cx, key))
    }

    pub(super) fn estimate_line(&self, s: &Snapshot, cx: &App) -> Option<Div> {
        let (turns, parallel) = s.estimate()?;
        let key = if turns == 1 {
            "workflows.estimateOne"
        } else {
            "workflows.estimate"
        };
        let estimate = text(cx, key)
            .replace("{n}", &turns.to_string())
            .replace("{m}", &parallel.to_string());
        Some(
            div()
                .debug_selector(|| "workflow-estimate".into())
                .text_xs()
                .text_color(ui::muted())
                .child(copy::text("estimate", estimate)),
        )
    }

    fn controls(&self, s: &Snapshot, cx: &Context<Self>) -> Div {
        let mut row = h_flex().flex_wrap().gap_2();
        let mut safety = h_flex().justify_between().gap_2().flex_wrap().w_full();
        let mut has_main = false;
        let mut has_safety = false;
        let mut actions = s.actions();
        let can_pause = actions.contains(&"runs.pause");
        actions.sort_by_key(|a| matches!(*a, "cancel" | "runs.cancel"));
        for action in actions {
            let Some(button) = self.action_button(s, action, cx) else {
                continue;
            };
            if matches!(action, "runs.pause" | "runs.cancel" | "cancel") {
                if !has_safety && !can_pause {
                    safety = safety.child(div());
                }
                has_safety = true;
                safety = safety.child(button);
            } else {
                has_main = true;
                row = row.child(button);
                if action == "runs.continue" {
                    row = row.children(self.estimate_line(s, cx));
                }
            }
        }
        let keep = self.keep_button(s, cx);
        let keeps = keep.is_some();
        let row = row.children(keep);
        v_flex()
            .gap_2()
            .when(has_main || keeps, |bar| bar.child(row))
            .when(has_safety, |bar| bar.child(safety))
    }

    // One-shot anchors for selection, creation, review and new input requests.
    // Arm the final action only after a frame has placed the gate in view.
    pub(super) fn reveal(&self, ticket: Option<Ticket>, cx: &Context<Self>) -> impl IntoElement {
        let scroll = self.body_scroll.clone();
        let weak = cx.entity().downgrade();
        // Capture the phase at render, not during layout: prepaint can run more
        // than once. Only a later frame's paint may acknowledge the target.
        let checking = ticket.is_some() && self.checking_preview;
        canvas(
            move |bounds, window, cx| {
                if checking {
                    return ticket;
                }
                let viewport = scroll.bounds();
                if viewport.size.height < window.rem_size() {
                    return None;
                }
                _ = weak.update(cx, |view, _| {
                    if view.poll_error.is_some()
                        || (ticket.is_some() && (view.review != ticket || view.checking_preview))
                    {
                        return;
                    }
                    let mut offset = scroll.offset();
                    offset.y += viewport.top() - bounds.top();
                    if ticket.is_some() {
                        offset.y += rems(0.5).to_pixels(window.rem_size());
                        view.checking_preview = true;
                    }
                    if !view.reveal_detail {
                        view.reveal_space += (-offset.y - scroll.max_offset().y).max(px(0.));
                    }
                    view.reveal_detail = false;
                    scroll.set_offset(offset);
                    window.on_next_frame(|window, _| window.refresh());
                });
                None
            },
            {
                let weak = cx.entity().downgrade();
                move |bounds, ticket, window, cx| {
                    let Some(ticket) = ticket else {
                        return;
                    };
                    _ = weak.update(cx, |view, _| {
                        if view.poll_error.is_some()
                            || !view.checking_preview
                            || view.review.as_ref() != Some(&ticket)
                        {
                            return;
                        }
                        let viewport = view.body_scroll.bounds();
                        view.checking_preview = false;
                        view.review = None;
                        if bounds.top() >= viewport.top() && bounds.top() < viewport.bottom() {
                            view.pending = Some(ticket);
                        }
                        window.on_next_frame(|window, _| window.refresh());
                    });
                }
            },
        )
        .absolute()
        .inset_0()
    }

    /// Scrolls the body to what it is laid over, once.
    pub(super) fn sought(&self, cx: &Context<Self>) -> impl IntoElement + use<> {
        let scroll = self.body_scroll.clone();
        let weak = cx.entity().downgrade();
        canvas(
            move |bounds, window, cx| {
                let viewport = scroll.bounds();
                if bounds.top() < viewport.top() || bounds.bottom() > viewport.bottom() {
                    let mut offset = scroll.offset();
                    offset.y += viewport.top() - bounds.top() + window.rem_size() * 2.;
                    scroll.set_offset(offset);
                    window.on_next_frame(|window, _| window.refresh());
                }
                _ = weak.update(cx, |view, _| view.seek = None);
            },
            |_, _, _, _| {},
        )
        .absolute()
        .inset_0()
    }

    pub(super) fn footer(&self, s: &Snapshot, cx: &Context<Self>) -> Div {
        let mut bar = v_flex()
            .flex_none()
            .min_w_0()
            .px_4()
            .py_2()
            .gap_2()
            .text_sm()
            .text_color(ui::fg())
            .debug_selector(|| "workflow-actions".into());
        if let Some(error) = &self.poll_error {
            let said = message(error, cx);
            bar = bar.child(copy::hover(
                "workflow-connection",
                div()
                    .debug_selector(|| "workflow-connection".into())
                    .text_color(ui::warning())
                    .child(copy::text("connection", said.clone())),
                copy::of(said),
                cx,
            ));
        }
        let (said, rows) = self.gate_bars(s, Note::Inline, cx);
        if !said.is_empty() || !rows.is_empty() {
            bar = bar.child(v_flex().min_w_0().gap_1().children(said).children(rows));
        }
        let starts = self.goes_on(s, cx).filter(|_| self.poll_error.is_none());
        bar.children(starts.map(|said| {
            div()
                .debug_selector(|| "workflow-goes-on".into())
                .min_w_0()
                .text_color(ui::muted())
                .child(copy::text("goes-on", said))
        }))
        .child(self.controls(s, cx))
    }

    /// The decisions of the gates that have their own: Implementation,
    /// benchmark, publication and review. What they say comes apart from the
    /// buttons, so that a session's dock can scroll the one and keep the other.
    pub(super) fn gate_bars(
        &self,
        s: &Snapshot,
        note: Note,
        cx: &Context<Self>,
    ) -> (Vec<AnyElement>, Vec<Div>) {
        let (mut said, mut rows) = (vec![], vec![]);
        if let Some(counted) = self.answers_counted(s, cx) {
            let words = copy::text("answered", counted);
            let line = div().debug_selector(|| "answered-count".into());
            said.push(line.child(words).into_any_element());
        }
        if !s.implementation.is_null() && !s.builds_change() {
            rows.extend(self.implementation_bar(s, note, &mut said, cx));
        }
        if !s.optimization.is_null() {
            rows.extend(self.optimization_bar(s, note, &mut said, cx));
        }
        if self.pending.is_some()
            && let Some(p) = &s.publication
        {
            said.push(
                div()
                    .debug_selector(|| "workflow-destination".into())
                    .child(copy::text(
                        "destination",
                        format!(
                            "{}: {} · {}?",
                            text(cx, "workflows.confirmPush"),
                            literal(&p.repo),
                            literal(&p.branch)
                        ),
                    ))
                    .into_any_element(),
            );
        }
        if s.reviewing() {
            rows.extend(self.review_bar(s, &mut said, cx));
        }
        (said, rows)
    }
}

impl WorkflowsView {
    pub(super) fn say(&self, error: &Error, cx: &App) -> String {
        message_at(error, self.host.name(cx), cx)
    }

    /// That the failed action may have been done, while the machine is away.
    pub(super) fn unsure_notice(&self, cx: &App) -> Option<Div> {
        let (_, error) = self.failure.as_ref().filter(|_| self.unsure())?;
        let said = self.say(error, cx);
        Some(copy::hover(
            "workflow-unsure",
            div()
                .debug_selector(|| "workflow-unsure".into())
                .child(copy::text("unsure", said.clone())),
            copy::of(said),
            cx,
        ))
    }

    /// The error of a request or of the first read, with its ways out.
    pub(super) fn trouble(&self, cx: &Context<Self>) -> Option<Div> {
        let error = self.failure.as_ref().map(|f| &f.1).or_else(|| {
            self.poll_error.as_ref().filter(|_| {
                !self
                    .page
                    .as_ref()
                    .and_then(|p| p.detail.as_ref())
                    .is_some_and(|(s, _)| self.selected.as_ref() == Some(&s.id))
            })
        })?;
        let retry = ActionButton::new("retry")
            .copyable()
            .small()
            .debug_selector(|| "retry".into())
            .label(text(cx, "workflows.retry"))
            .on_click(cx.listener(|view, event: &ClickEvent, window, cx| {
                if event.click_count() > 1 {
                    return;
                }
                view.send(None, window, cx);
            }));
        let said = self.say(error, cx);
        Some(
            v_flex()
                .gap_3()
                .child(copy::hover(
                    "workflow-trouble",
                    div()
                        .debug_selector(|| "workflow-trouble".into())
                        .child(copy::text("trouble", said.clone())),
                    copy::of(said),
                    cx,
                ))
                .child(
                    h_flex()
                        .gap_2()
                        // An action that may have been done is not sent again.
                        .when(!self.unsure(), |row| row.child(retry))
                        .when(self.failure.is_some(), |row| {
                            row.child(
                                ActionButton::new("dismiss")
                                    .copyable()
                                    .small()
                                    .debug_selector(|| "dismiss".into())
                                    .label(text(cx, "workflows.dismiss"))
                                    .on_click(cx.listener(|view, _, _, cx| {
                                        view.failure = None;
                                        cx.notify();
                                    })),
                            )
                        }),
                ),
        )
    }

    /// The inputs the launcher shows for the loaded template.
    pub(super) fn prepare_launchers(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.prepare_implementation_launcher(window, cx);
        self.prepare_optimization_launcher(window, cx);
        if let Some(page) = &self.page {
            let remote = self.host.remote();
            self.forms.entry(page.form_key()).or_insert_with(|| {
                form::Form::new(&page.template, &self.workspace, remote, window, cx)
            });
        }
    }

    /// Follow the selected run before it is drawn. `Some` while it is loaded,
    /// saying whether its current step should be scrolled into view.
    pub(super) fn prepare_detail(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<bool> {
        let page = self.page.as_ref()?;
        let (snapshot, _) = page.detail.as_ref()?;
        if self.selected.as_ref() != Some(&snapshot.id) {
            return None;
        }
        // Keep selection and scroll across polls, even when the sequence advances.
        let run = &snapshot.run;
        let changed = self.last_run.as_ref().is_some_and(|(id, status, node)| {
            id == &snapshot.id && (status != &run.status || node != &run.node)
        });
        if changed || self.reveal_detail {
            self.reveal_space = px(0.);
        }
        self.last_run = Some((snapshot.id.clone(), run.status.clone(), run.node.clone()));
        let form = &self.forms[&page.form_key()];
        let typing = self.goal.read(cx).focus_handle(cx).is_focused(window)
            || form
                .repository
                .iter()
                .chain(&form.base)
                .chain(&form.branch)
                .chain(&form.fields)
                .any(|f| f.read(cx).focus_handle(cx).is_focused(window))
            || self
                .planning
                .fields
                .iter()
                .any(|(f, _)| f.read(cx).focus_handle(cx).is_focused(window))
            || self.implementation.typing(
                snapshot.offer().is_some() || snapshot.question().is_some(),
                window,
                cx,
            )
            || self.optimization.typing(
                snapshot.pick_list().is_some()
                    || snapshot.opt_offer().is_some()
                    || snapshot.opt_question().is_some_and(|q| q.kind == "unclean"),
                window,
                cx,
            )
            || self.pr.fix.as_ref().is_some_and(|f| {
                [&f.checks, &f.setup]
                    .iter()
                    .any(|f| f.read(cx).focus_handle(cx).is_focused(window))
                    || f.place.host.read(cx).focus_handle(cx).is_focused(window)
            });
        // A session also follows the run to each new step, whatever its state.
        let moved = self.session.as_mut().is_some_and(|s| s.moved(snapshot));
        let reveal_now = !typing
            && !self.reveal_detail
            && (moved
                || changed
                    && (matches!(run.status.as_str(), "waiting_approval" | "paused")
                        // A finished Implementation run, benchmark run or
                        // Local review opens with its result.
                        || run.status == "completed"
                            && (!snapshot.implementation.is_null()
                                || !snapshot.optimization.is_null()
                                || snapshot.local())));
        self.pr.prepare(snapshot, window, cx);
        let keeps = self.session.is_some();
        let machine = self.host.machine_id().unwrap_or_default().to_owned();
        self.planning.prepare(snapshot, &machine, keeps, window, cx);
        self.implementation.prepare(snapshot, window, cx);
        self.optimization.prepare(snapshot, window, cx);
        let drafts = if snapshot.reviewing() {
            Default::default()
        } else {
            publication::drafts(snapshot, keeps, cx)
        };
        self.artifacts.retain(|name, state| {
            drafts
                .get(name)
                .is_some_and(|body| state.read(cx).text() == body.as_str())
        });
        for (name, body) in &drafts {
            self.artifacts.entry(name.clone()).or_insert_with(|| {
                cx.new(|cx| {
                    TextareaState::new(window, cx)
                        .auto_grow(1, 10)
                        .default_value(body.clone())
                })
            });
        }
        if let Some((snapshot, events)) = self.page.as_mut().and_then(|p| p.detail.take()) {
            self.keep_note(&snapshot, window, cx);
            if let Some(page) = &mut self.page {
                page.detail = Some((snapshot, events));
            }
        }
        Some(reveal_now)
    }

    /// A run of the list, which opens it.
    pub(super) fn run_row(
        &self,
        page: &Page,
        i: usize,
        run: &gentle_core::workflows::Summary,
        cx: &Context<Self>,
    ) -> impl IntoElement + use<> {
        let id = run.id.clone();
        let row_id = run.id.clone();
        // What Copy all takes from the row.
        let mut whole = literal(&run.goal);
        if let Some(name) = &run.template {
            whole = format!("{whole}\n{}", literal(name));
        }
        let whole = copy::of(whole);
        let template = run.template.as_deref().map(|name| {
            let id = run.id.clone();
            let shown = literal(name.lines().next().unwrap_or_default());
            let said = copy::text(format!("run-template-text-{id}"), shown)
                .all(Some(whole.clone()))
                .pressed();
            div()
                .debug_selector(move || format!("run-template-{id}"))
                .min_w_0()
                .max_w(rems(10.))
                .truncate()
                .text_xs()
                .text_color(ui::muted())
                .child(said)
        });
        // Listed under its optimization, and never waiting for you.
        let child = run.parent_run_id.is_some();
        let mark = child.then(|| {
            let id = run.id.clone();
            div()
                .debug_selector(move || format!("run-child-{id}"))
                .flex_none()
                .pl_4()
                .text_color(ui::muted())
                .child("↳")
        });
        let shown = if child && run.status == "waiting_approval" {
            "running"
        } else {
            run.status.as_str()
        };
        ui::option_row(("run", i), self.selected.as_ref() == Some(&id))
            .debug_selector(move || format!("run-{row_id}"))
            .aria_label(literal(&run.goal))
            .flex_none()
            .children(mark)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    // One line, so that every row has the same height.
                    .child(
                        copy::text(
                            format!("run-goal-{}", run.id),
                            literal(gentle_core::workflows::next::title_line(&run.goal)),
                        )
                        .copies(copy::of(literal(&run.goal)))
                        .all(Some(whole.clone()))
                        .pressed(),
                    ),
            )
            .children(template)
            .child(
                if run.status == "cancelled" && self.optimization.dropped(&run.id) {
                    dropped_chip(format!("run-dropped-{}", run.id), true, cx)
                } else {
                    status(
                        (&format!("run-{}", run.id), true),
                        shown,
                        page.detail
                            .as_ref()
                            .map(|(s, _)| s)
                            .filter(|s| s.id == run.id && s.run.status == run.status),
                        run.node.as_deref(),
                        cx,
                    )
                },
            )
            .on_click(cx.listener(move |view, _, _, cx| view.open_run(id.clone(), cx)))
            .test_support()
    }

    /// The scrolling area that `reveal` moves.
    pub(super) fn scroller(&self, content: Vec<Div>) -> Div {
        div()
            .relative()
            .flex_1()
            .min_h_0()
            .child(
                v_flex()
                    .id("workflows-body")
                    .debug_selector(|| "workflows-body".into())
                    .size_full()
                    .overflow_y_scroll()
                    .track_scroll(&self.body_scroll)
                    .children(content)
                    .child(div().flex_none().h(self.reveal_space))
                    .children(self.session.as_ref().map(|s| div().flex_none().h(s.room()))),
            )
            .vertical_scrollbar(&self.body_scroll)
    }

    // Nothing else moves while the service reads the repository.
    pub(super) fn preparing_bar(&self, cx: &Context<Self>) -> Option<Div> {
        self.preparing.then(|| {
            h_flex()
                .flex_none()
                .gap_2()
                .px_4()
                .py_2()
                .bg(ui::well())
                .text_sm()
                .text_color(ui::fg())
                .debug_selector(|| "workflow-preparing".into())
                .child(ui::spinner(gpui_kit::component::Size::Small, ui::info()))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .child(copy::text("preparing", text(cx, "workflows.implPreparing"))),
                )
        })
    }
}

impl Render for WorkflowsView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.drawn = true;
        if self.session.is_some() {
            return self.render_session(window, cx).into_any_element();
        }
        let (backdrop, panel) = ui::workspace_screen(None);
        let header = ui::screen_header()
            .child(
                Icon::new(IconName::Workflow)
                    .small()
                    .text_color(ui::muted()),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(copy::text("screen-title", text(cx, "workflows.title"))),
            )
            .child(
                ActionButton::new("workflows-close")
                    .copyable()
                    .ghost()
                    .xsmall()
                    .icon(Icon::new(IconName::X))
                    .aria_label(text(cx, "workflows.close"))
                    .on_click(cx.listener(|v, _, _, cx| v.leave(true, cx))),
            );
        let panel = panel.w_full().max_w(rems(52.)).h_full().child(header);
        if let Some(editor) = &self.editor {
            return backdrop
                .occlude()
                .child(ui::pop_in(
                    "workflows-screen",
                    panel.child(self.editor_body(editor, cx)),
                ))
                .into_any_element();
        }
        let mut detail = None;
        let mut footer = None;
        let mut body = v_flex()
            .flex_none()
            .gap_3()
            .p_4()
            .text_sm()
            .text_color(ui::fg())
            .children(self.trouble(cx));
        self.prepare_launchers(window, cx);
        if let Some(page) = &self.page {
            let active = page.active();
            if active {
                body = body.child(
                    h_flex().child(
                        ActionButton::new("workflow-new")
                            .copyable()
                            .small()
                            .debug_selector(|| "workflow-new".into())
                            .label(text(cx, "workflows.new"))
                            .icon(Icon::new(if self.launcher_open {
                                IconName::ChevronDown
                            } else {
                                IconName::ChevronRight
                            }))
                            .on_click(cx.listener(|v, _, _, cx| {
                                v.launcher_open = !v.launcher_open;
                                cx.notify();
                            })),
                    ),
                );
            }
            body = body
                .when(!active || self.launcher_open, |body| {
                    body.child(self.launcher(page, cx).min_w_0())
                })
                .child(
                    copy::label("runs-heading", runs_heading(page.runs.len(), cx))
                        .debug_selector(|| "workflow-runs-heading".into()),
                );
            // Follow the selection, without undoing the user's own scrolling.
            let selected = self.selected.as_ref().and_then(|id| {
                let row = page.runs.iter().position(|run| &run.id == id)?;
                Some((id.clone(), row))
            });
            if selected != self.runs_shown {
                if let Some((_, row)) = &selected {
                    self.runs_scroll.scroll_to_item(*row);
                }
                self.runs_shown = selected;
            }
            let mut runs = v_flex()
                .id("workflow-runs")
                .debug_selector(|| "workflow-runs".into())
                .max_h(rems(RUNS_HEIGHT))
                .overflow_y_scroll()
                .track_scroll(&self.runs_scroll);
            for (i, run) in page.runs.iter().enumerate() {
                runs = runs.child(self.run_row(page, i, run, cx));
            }
            body = body.child(
                div()
                    .relative()
                    .flex_none()
                    .child(runs)
                    .vertical_scrollbar(&self.runs_scroll),
            );
            if page.runs.is_empty() {
                body = body.child(copy::text("runs-empty", text(cx, "workflows.empty")));
            }
        } else if self.poll_error.is_none() {
            body = body.child(copy::text("loading", text(cx, "workflows.loading")));
        }
        if let Some(reveal_now) = self.prepare_detail(window, cx)
            && let Some(page) = &self.page
            && let Some((snapshot, events)) = &page.detail
        {
            detail = Some(
                div()
                    .flex_none()
                    .min_h(relative(1.))
                    .px_4()
                    .pb_4()
                    .text_sm()
                    .text_color(ui::fg())
                    .child(self.detail(snapshot, events, reveal_now, cx)),
            );
            footer = Some(self.footer(snapshot, cx));
        }
        // A selection stays in the part it starts in.
        let content = self
            .scroller([body].into_iter().chain(detail).collect())
            .contain_text_selection("workflows-body-selection");
        let footer = footer.map(|footer| footer.contain_text_selection("workflows-footer"));
        let panel = panel
            .children(self.preparing_bar(cx))
            .child(content)
            .children(footer);
        backdrop
            .occlude()
            .child(ui::pop_in("workflows-screen", panel))
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::{Error, Page, Request, Revision, WorkflowsView, json};
    use gpui_kit::{Context, Modifiers, Task, TestAppContext, Window};

    mod review_tests {
        include!("review_tests.rs");
    }

    mod session_tests {
        include!("session_tests.rs");
    }

    mod remote_tests {
        include!("remote_tests.rs");
    }

    mod implementation_tests {
        include!("implementation_tests.rs");
    }

    mod local_tests {
        include!("local_tests.rs");
    }

    mod fix_tests {
        include!("fix_tests.rs");
    }

    mod optimization_tests {
        include!("optimization_tests.rs");
    }

    // What a service refuses is told apart only where its socket is reached.
    #[cfg(unix)]
    mod updates_tests {
        include!("updates_tests.rs");
    }

    #[cfg(unix)]
    mod watch_tests {
        include!("watch_tests.rs");
    }

    #[gpui_kit::test]
    fn held_post_only_reconciles_or_cancels(cx: &mut TestAppContext) {
        cx.update(gpui_kit::init);
        let (_, cx) = cx.add_window_view(|window, cx| {
            let mut view = fixture(window, cx);
            view.page.as_mut().unwrap().detail.as_mut().unwrap().0 = serde_json::from_value(json!({
                "id":"a","seq":4,"artifacts":{},"attempts":{},"posting":{"phase":"pending"},
                "run":{"template":{"entry":"review","repository":"pull-request","limits":{"maxAttemptsPerNode":3},
                "nodes":[{"id":"review","type":"review-gate"}]},"goal":"Review","node":"review","status":"paused"}
            })).unwrap();
            view
        });
        cx.update(|window, cx| {
            _ = window.draw(cx);
        });
        for id in ["review.reconcile", "runs.cancel"] {
            assert!(cx.debug_bounds(id).is_some(), "{id}");
        }
        for id in ["runs.retry", "runs.continue", "review.post"] {
            assert!(cx.debug_bounds(id).is_none());
        }
    }

    fn fixture(window: &mut Window, cx: &mut Context<WorkflowsView>) -> WorkflowsView {
        let mut view = WorkflowsView::new(String::new(), window, cx);
        view._poll = Task::ready(());
        let template = json!({"entry":"gate","limits":{"maxAttemptsPerNode":1},
        "nodes":[{"id":"gate","input":"plan","next":{"approved":"yes","rejected":"no"}}]});
        let snapshot = serde_json::from_value(json!({
            "id":"a","seq":3,"artifacts":{"plan":"Draft"},"attempts":{},
            "run":{"template":template,"goal":"Review","node":"gate","status":"waiting_approval"}
        }))
        .unwrap();
        view.selected = Some("a".into());
        view.page = Some(Page {
            catalog: vec![],
            revision: Revision {
                slug: "test".into(),
                version: 1,
                builtin: false,
            },
            template: serde_json::from_value(template).unwrap(),
            runs: vec![],
            detail: Some((snapshot, vec![])),
            service: Default::default(),
        });
        view.choice = view.page.as_ref().map(|p| p.revision.clone());
        view
    }

    #[gpui_kit::test]
    fn active_attempt_and_goal_readiness(cx: &mut TestAppContext) {
        cx.update(gpui_kit::init);
        let (view, cx) = cx.add_window_view(|window, cx| {
            let mut view = fixture(window, cx);
            let s = &mut view.page.as_mut().unwrap().detail.as_mut().unwrap().0;
            s.run.status = "running".into();
            s.attempt = Some("a".into());
            view
        });
        for goal in ["", "  ", "Draft"] {
            cx.update(|window, cx| {
                view.update(cx, |view, cx| {
                    view.goal.update(cx, |s, cx| s.set_value(goal, window, cx));
                });
            });
            cx.run_until_parked();
            cx.update(|window, cx| {
                _ = window.draw(cx);
            });
            assert!(cx.debug_bounds("workflow-working").is_some());
            assert_eq!(
                cx.debug_bounds("start-disabled").is_some(),
                goal.trim().is_empty()
            );
            assert_eq!(cx.debug_bounds("start-ready").is_some(), goal == "Draft");
        }
    }

    #[gpui_kit::test]
    fn literal_artifact_wraps_inside_card(cx: &mut TestAppContext) {
        use gpui_kit::{px, size};
        cx.update(gpui_kit::init);
        let (view, cx) = cx.add_window_view(fixture);
        for width in [480., 1200.] {
            cx.simulate_resize(size(px(width), px(1100.)));
            let mut short = None;
            for body in ["Draft".to_owned(), "x".repeat(4000)] {
                cx.update(|_, cx| {
                    view.update(cx, |v, cx| {
                        let s = &mut v.page.as_mut().unwrap().detail.as_mut().unwrap().0;
                        s.artifacts.insert("plan".into(), body);
                        s.seq += 1;
                        cx.notify();
                    });
                });
                cx.run_until_parked();
                cx.update(|window, cx| {
                    _ = window.draw(cx);
                });
                let card = cx.debug_bounds("workflow-detail").unwrap();
                let draft = cx.debug_bounds("workflow-artifact").unwrap();
                assert!(card.size.width <= px(width), "{card:?} at {width}");
                assert!(draft.left() >= card.left() && draft.right() <= card.right());
                if let Some(height) = short {
                    assert!(draft.size.height > height, "{draft:?} vs {height:?}");
                }
                short = Some(draft.size.height);
            }
        }
    }

    #[gpui_kit::test]
    fn artifact_survives_refresh_and_displays_new_literal_text(cx: &mut TestAppContext) {
        cx.update(gpui_kit::init);
        let (view, cx) = cx.add_window_view(fixture);
        let mut previous = None;
        for body in [
            "Draft",
            "Draft",
            "  # Literal\n    ![image](https://example.org)",
        ] {
            view.update(cx, |v, cx| {
                let s = &mut v.page.as_mut().unwrap().detail.as_mut().unwrap().0;
                s.artifacts.insert("plan".into(), body.into());
                s.seq += 1;
                cx.notify();
            });
            cx.run_until_parked();
            cx.update(|window, cx| {
                _ = window.draw(cx);
            });
            view.read_with(cx, |v, cx| {
                let state = &v.artifacts["plan"];
                assert_eq!(state.read(cx).value().as_ref(), body);
                if let Some(id) = previous
                    && body == "Draft"
                {
                    assert_eq!(state.entity_id(), id);
                }
                previous = Some(state.entity_id());
            });
        }
    }

    #[gpui_kit::test]
    fn builtin_only_allows_fork_with_a_new_slug(cx: &mut TestAppContext) {
        cx.update(gpui_kit::init);
        let (view, cx) = cx.add_window_view(fixture);
        cx.update(|window, cx| {
            view.update(cx, |v, cx| {
                let page = v.page.as_mut().unwrap();
                page.revision.builtin = true;
                page.catalog.push(page.revision.clone());
                let revision = page.revision.clone();
                v.open_editor(revision, json!({"version":1}), window, cx);
            });
        });
        for (name, valid) in [("A", false), ("test", false), ("copy", true)] {
            cx.update(|window, cx| {
                view.update(cx, |v, cx| {
                    let editor = v.editor.as_ref().unwrap();
                    let slug = editor.slug.as_ref().unwrap();
                    slug.update(cx, |s, cx| s.set_value(name, window, cx));
                    assert_eq!(v.template_request("templates.fork", cx).is_some(), valid);
                    assert!(v.template_request("templates.publish", cx).is_none());
                });
            });
            cx.run_until_parked();
            cx.update(|window, cx| {
                _ = window.draw(cx);
            });
            assert!(cx.debug_bounds("builtin-json").is_some());
            assert_eq!(cx.debug_bounds("fork-ready").is_some(), valid);
        }
        cx.update(|window, cx| {
            view.update(cx, |v, cx| {
                let fork = v.template_request("templates.fork", cx).unwrap();
                assert_eq!(
                    fork.params,
                    json!({"source":"test","version":1,"slug":"copy"})
                );
                v.finish_template(fork, Ok(json!({"version":1})), window, cx);
                let draft = v.template_request("templates.validate", cx).unwrap();
                assert_eq!(
                    draft.params,
                    json!({"slug":"copy","definition":{"version":2}})
                );
            });
        });
        for width in [640., 1200.] {
            use gpui_kit::{px, size};
            cx.simulate_resize(size(px(width), px(700.)));
            cx.run_until_parked();
            cx.update(|window, cx| {
                _ = window.draw(cx);
            });
            let bounds = cx.debug_bounds("draft-json").unwrap();
            assert!(bounds.right() <= px(width) && bounds.size.height > px(0.));
        }
    }

    #[gpui_kit::test]
    fn poll_refusal_and_dirty_close_preserve_draft_and_launcher(cx: &mut TestAppContext) {
        cx.update(gpui_kit::init);
        let (view, cx) = cx.add_window_view(fixture);
        cx.update(|window, cx| {
            view.update(cx, |v, cx| {
                v.goal.update(cx, |s, cx| s.set_value("Goal", window, cx));
                let revision = v.choice.clone().unwrap();
                v.open_editor(revision, json!({"version":1}), window, cx);
                assert!(v.template_request("templates.publish", cx).is_none());
                let code = v.editor.as_ref().unwrap().code.clone();
                let draft = r#"{"version":2,"extra":true}"#;
                code.update(cx, |s, cx| s.set_value(draft, window, cx));
                let page = v.page.take().unwrap();
                v.accept_page(page);
                let request = v.template_request("templates.publish", cx).unwrap();
                assert_eq!(request.params["definition"]["extra"], true);
                #[cfg(unix)]
                let error = Error::Service("conflicting revision".into());
                #[cfg(not(unix))]
                let error = Error::Invalid;
                v.finish_template(request, Err(error), window, cx);
                let editor = v.editor.as_ref().unwrap();
                assert_eq!(editor.code.entity_id(), code.entity_id());
                assert_eq!(code.read(cx).text(), draft);
                assert!(editor.notice.is_some());
                v.leave(true, cx);
                assert_eq!(v.editor.as_ref().unwrap().leaving, Some(true));
                v.leave(false, cx);
                assert_eq!(v.editor.as_ref().unwrap().leaving, Some(false));
                v.discard(false, cx);
                assert!(v.editor.is_none());
                assert_eq!(v.goal.read(cx).value().to_string(), "Goal");
                assert_eq!(v.selected.as_deref(), Some("a"));
            });
        });
    }

    #[gpui_kit::test]
    fn validation_is_non_mutating_and_publish_selects_revision(cx: &mut TestAppContext) {
        cx.update(gpui_kit::init);
        let (view, cx) = cx.add_window_view(fixture);
        cx.update(|window, cx| {
            view.update(cx, |v, cx| {
                let revision = v.choice.clone().unwrap();
                v.open_editor(revision, json!({"version":1}), window, cx);
                let code = v.editor.as_ref().unwrap().code.clone();
                code.update(cx, |s, cx| s.set_value("{\n  ?", window, cx));
                assert!(v.template_request("templates.validate", cx).is_none());
                assert_eq!(
                    v.editor.as_ref().unwrap().notice.as_deref(),
                    Some("Invalid JSON at line 2, column 3.")
                );
                let draft = json!({"version":2,"custom":true});
                code.update(cx, |s, cx| s.set_value(draft.to_string(), window, cx));
                #[cfg(unix)]
                for reason in ["invalid graph", "unknown method"] {
                    let request = v.template_request("templates.validate", cx).unwrap();
                    v.finish_template(request, Err(Error::Service(reason.into())), window, cx);
                    let notice = v.editor.as_ref().unwrap().notice.as_deref().unwrap();
                    if reason == "unknown method" {
                        assert!(notice.contains("Restart") && notice.contains("publish"));
                    } else {
                        assert_eq!(notice, reason);
                    }
                }
                let validate = v.template_request("templates.validate", cx).unwrap();
                assert_eq!(validate.params, json!({"slug":"test","definition":draft}));
                v.finish_template(validate, Ok(draft.clone()), window, cx);
                assert_eq!(v.choice.as_ref().unwrap().version, 1);
                assert_eq!(
                    v.editor.as_ref().unwrap().notice.as_deref(),
                    Some("Template is valid.")
                );
                let publish = v.template_request("templates.publish", cx).unwrap();
                let request = v.begin(Some(publish)).unwrap();
                assert!(v.template_request("templates.publish", cx).is_none());
                v.finish_template(request, Ok(draft), window, cx);
                assert_eq!(v.choice.as_ref().unwrap().version, 2);
                assert_eq!(
                    v.editor.as_ref().unwrap().notice.as_deref(),
                    Some("Published version 2")
                );
                assert!(v.template_request("templates.publish", cx).is_none());
            });
        });
    }

    fn publication(view: &mut WorkflowsView, node: &str, status: &str) {
        let page = view.page.as_mut().unwrap();
        let template = json!({"entry":"open-pr","limits":{"maxAttemptsPerNode":3},"nodes":[
            {"id":"future","type":"unknown","extra":[],"next":{"success":"open-pr"}},
            {"id":"open-pr","type":"approval","next":{"publish":"publish","rejected":"end"}},
            {"id":"publish","type":"publish","next":{"success":"end"}}]});
        page.detail.as_mut().unwrap().0 = serde_json::from_value(json!({
            "id":"a","seq":3,"artifacts":{"review":"raw"},"attempts":{},"reason":"interrupted",
            "structured":{"prepare":{"files":{"one":"first","two":"second"}},"review":{"findings":[{"severity":"blocking","where":"a","problem":"bad","fix":"good"}]}},
            "publication":{"host":"github.com","repo":"a/b","remote":"origin","branch":"topic","head":"abc",
                "base":"main","title":"Test","draft":true,"commits":1,"review":"skip","bodySha256":"digest"},
            "publicationHash":"shown","publicationBody":"# Literal",
            "run":{"template":template,"goal":"Review","node":node,"status":status}
        })).unwrap();
    }

    #[gpui_kit::test]
    fn unknown_node_findings_and_publication_controls(cx: &mut TestAppContext) {
        cx.update(gpui_kit::init);
        let (view, cx) = cx.add_window_view(fixture);
        cx.simulate_resize(gpui_kit::size(gpui_kit::px(640.), gpui_kit::px(1900.)));
        for (node, status, expected) in [
            (
                "open-pr",
                "waiting_approval",
                vec!["publish", "rejected", "runs.pause", "runs.cancel"],
            ),
            ("publish", "paused", vec!["runs.publish", "runs.cancel"]),
            ("future", "running", vec!["runs.cancel"]),
        ] {
            view.update(cx, |v, cx| {
                publication(v, node, status);
                cx.notify();
            });
            cx.run_until_parked();
            cx.update(|window, cx| {
                _ = window.draw(cx);
            });
            for action in [
                "publish",
                "approved",
                "rejected",
                "runs.pause",
                "runs.resume",
                "runs.step",
                "runs.publish",
                "runs.cancel",
            ] {
                assert_eq!(
                    cx.debug_bounds(action).is_some(),
                    expected.contains(&action),
                    "{action}"
                );
            }
            view.read_with(cx, |v, cx| {
                assert_eq!(
                    v.artifacts["prepare · one"].read(cx).value().as_ref(),
                    "first"
                );
                assert_eq!(
                    v.artifacts["prepare · two"].read(cx).value().as_ref(),
                    "second"
                );
                assert_eq!(v.artifacts[":body"].read(cx).value().as_ref(), "# Literal");
                let review = v.artifacts["review"].read(cx).value().to_string();
                for word in ["blocking", "bad", "good"] {
                    assert!(review.contains(word));
                }
            });
        }
    }

    #[gpui_kit::test]
    fn params_form(cx: &mut TestAppContext) {
        cx.update(gpui_kit::init);
        let (view, cx) = cx.add_window_view(|window, cx| {
            let mut v = fixture(window, cx);
            v.page.as_mut().unwrap().template = serde_json::from_value(json!({
                "entry":"a","limits":{"maxAttemptsPerNode":2},"nodes":[],"repository":true,
                "params":[{"key":"base","label":"Base","type":"string","default":"main"},
                    {"key":"draft","label":"Draft","type":"boolean","default":true},
                    {"key":"count","label":"Count","type":"number","default":2}]
            }))
            .unwrap();
            v
        });
        cx.run_until_parked();
        cx.update(|window, cx| {
            _ = window.draw(cx);
        });
        let repo = cx.debug_bounds("workflow-repository").unwrap();
        let toggle = cx.debug_bounds("workflow-toggle").unwrap();
        assert!(toggle.size.width < repo.size.width / 2. && toggle.left() == repo.left());
        cx.update(|window, cx| {
            view.update(cx, |v, cx| {
                let page = v.page.as_ref().unwrap();
                let form = &v.forms[&page.form_key()];
                let repo = form.repository.as_ref().unwrap();
                let path = if cfg!(windows) { r"C:\repo" } else { "/repo" };
                repo.update(cx, |s, cx| s.set_value(path, window, cx));
                form.fields[0].update(cx, |s, cx| s.set_value("topic", window, cx));
                let request = form.create(page, "Goal".into(), cx).unwrap();
                assert_eq!(request.params["repository"], path);
                assert_eq!(
                    request.params["params"],
                    json!({"base":"topic","draft":true,"count":2})
                );
                #[cfg(unix)]
                let error = Error::Service("unknown base".into());
                #[cfg(not(unix))]
                let error = Error::Invalid;
                v.finish(request, Err(error), window, cx);
                let page = v.page.take().unwrap();
                v.accept_page(page);
                let page = v.page.as_ref().unwrap();
                assert_eq!(
                    v.forms[&page.form_key()].fields[0]
                        .read(cx)
                        .value()
                        .to_string(),
                    "topic"
                );
                #[cfg(unix)]
                assert_eq!(
                    super::message(&v.failure.as_ref().unwrap().1, cx),
                    "unknown base"
                );
            })
        });
    }

    #[gpui_kit::test]
    fn publish_retry_preserves_request_but_rechecks_gate(cx: &mut TestAppContext) {
        cx.update(gpui_kit::init);
        let (view, cx) = cx.add_window_view(|window, cx| {
            let mut v = fixture(window, cx);
            publication(&mut v, "open-pr", "waiting_approval");
            v
        });
        view.update(cx, |v, _| {
            let ticket = v
                .page
                .as_ref()
                .unwrap()
                .detail
                .as_ref()
                .unwrap()
                .0
                .ticket()
                .unwrap();
            v.pending = Some(ticket.clone());
            let req = v.confirm_publication(&ticket).unwrap();
            let sent = v.begin(Some(req)).unwrap();
            assert!(v.pending.is_none());
            v.sending = false;
            let fresh = Request::new("publish", sent.params.clone());
            assert!(v.begin(Some(fresh)).is_none());
            let params = sent.params.clone();
            v.failure = Some((sent, Error::Invalid));
            let replay = v.begin(None).expect("retry the same approved request");
            assert_eq!(replay.params, params);
            v.sending = false;
            v.failure = Some((replay, Error::Invalid));
            v.page.as_mut().unwrap().detail.as_mut().unwrap().0.seq += 1;
            assert!(v.begin(None).is_none());
        });
    }

    #[gpui_kit::test]
    fn publish_twice_uses_displayed_hash_and_expires_on_refresh(cx: &mut TestAppContext) {
        cx.update(gpui_kit::init);
        let (view, cx) = cx.add_window_view(|window, cx| {
            let mut v = fixture(window, cx);
            publication(&mut v, "open-pr", "waiting_approval");
            v.page.as_mut().unwrap().detail.as_mut().unwrap().0.run.goal = "Long goal\n".repeat(40);
            v
        });
        cx.simulate_resize(gpui_kit::size(gpui_kit::px(640.), gpui_kit::px(580.)));
        cx.run_until_parked();
        cx.update(|w, cx| {
            _ = w.draw(cx);
        });
        let pos = cx.debug_bounds("publish").unwrap().center();
        let footer = cx.debug_bounds("workflow-actions").unwrap();
        assert!(footer.contains(&pos));
        assert!(cx.debug_bounds("workflow-destination").is_none());
        cx.simulate_click(pos, Modifiers::none());
        for _ in 0..3 {
            cx.run_until_parked();
            cx.update(|window, cx| {
                _ = window.draw(cx);
            });
        }
        let body = cx.debug_bounds("workflows-body").unwrap();
        let gate = cx.debug_bounds("workflow-publication").unwrap();
        assert!(
            gate.top() >= body.top() && gate.top() < body.bottom(),
            "{gate:?} {body:?}"
        );
        assert!(cx.debug_bounds("workflow-destination").unwrap().top() >= body.bottom());
        view.update(cx, |v, _| {
            assert!(!v.sending);
            let ticket = v.pending.clone().unwrap();
            let req = v.confirm_publication(&ticket).unwrap();
            assert_eq!(req.method, "approvals.respond");
            assert_eq!(req.params["decision"], "publish");
            assert_eq!(req.params["hash"], "shown");
            assert_eq!(req.params["seq"], 3);
            assert_eq!(req.params["id"], "a");
            let mut page = v.page.take().unwrap();
            page.detail.as_mut().unwrap().0.seq += 1;
            v.accept_page(page);
            assert!(v.pending.is_none());
            assert!(v.confirm_publication(&ticket).is_none());
        });
    }

    #[gpui_kit::test]
    fn start_reveals_detail_once_and_actions_stay_in_footer(cx: &mut TestAppContext) {
        cx.update(gpui_kit::init);
        let (view, cx) = cx.add_window_view(fixture);
        cx.simulate_resize(gpui_kit::size(gpui_kit::px(640.), gpui_kit::px(760.)));
        cx.update(|window, cx| {
            view.update(cx, |v, cx| {
                let snapshot = v.page.as_mut().unwrap().detail.take().unwrap().0;
                v.finish(create(), Ok(snapshot), window, cx);
                cx.notify();
            })
        });
        for _ in 0..3 {
            cx.run_until_parked();
            cx.update(|w, cx| {
                _ = w.draw(cx);
            });
        }
        let body = cx.debug_bounds("workflows-body").unwrap();
        let detail = cx.debug_bounds("workflow-detail").unwrap();
        assert_eq!(body.top(), detail.top());
        let button = cx.debug_bounds("approved").unwrap();
        assert!(button.top() >= body.bottom() && button.bottom() <= gpui_kit::px(760.));
        view.update(cx, |v, cx| {
            v.body_scroll
                .set_offset(gpui_kit::point(gpui_kit::px(0.), gpui_kit::px(-50.)));
            let mut page = v.page.take().unwrap();
            page.detail.as_mut().unwrap().0.seq += 1;
            v.accept_page(page);
            cx.notify();
        });
        cx.run_until_parked();
        cx.update(|w, cx| {
            _ = w.draw(cx);
        });
        assert_eq!(cx.debug_bounds("approved").unwrap(), button);
        assert!(cx.debug_bounds("workflow-detail").unwrap().top() > body.top());
        view.read_with(cx, |v, _| {
            assert_eq!(v.body_scroll.offset().y, gpui_kit::px(-50.))
        });
    }

    fn planning(view: &mut WorkflowsView, extra: serde_json::Value) {
        let mut raw = json!({"id":"a","seq":3,"artifacts":{},"attempts":{},"nextTurns":0,
            "run":{"goal":"Plan","node":"gate","status":"waiting_approval","template":{
            "entry":"gate","planning":true,"limits":{"maxAttemptsPerNode":3},"nodes":[
            {"id":"gate","type":"agent","questions":true}]}}});
        raw.as_object_mut()
            .unwrap()
            .extend(extra.as_object().unwrap().clone());
        let mut page = view.page.take().unwrap();
        page.detail = Some((serde_json::from_value(raw).unwrap(), vec![]));
        view.accept_page(page);
    }

    #[gpui_kit::test]
    fn planning_questions_topics_and_required_note(cx: &mut TestAppContext) {
        cx.update(gpui_kit::init);
        let (view, cx) = cx.add_window_view(fixture);
        for (kind, extra, selector) in [
            (
                "agent",
                json!({"questions":["Why?","When?"]}),
                "answers.submit-disabled",
            ),
            (
                "items",
                json!({"structured":{"list":{"items":[{"name":"API","complexity":"simple"}]}}}),
                "workflow-topic",
            ),
            ("approval", json!({}), "rework-disabled"),
        ] {
            for poll in 0..2 {
                cx.update(|_, cx| view.update(cx, |v,cx| {
                    planning(v,extra.clone());
                    let s = &mut v.page.as_mut().unwrap().detail.as_mut().unwrap().0;
                    s.run.template.nodes[0] = serde_json::from_value(json!({"type":kind,"id":"gate","max":4,"input":"list","next":{"approved":"end","rework":"rev","cancel":"end"}})).unwrap();
                    cx.notify();
                }));
                cx.run_until_parked();
                cx.update(|window, cx| {
                    _ = window.draw(cx);
                });
                if poll == 0 {
                    assert!(cx.debug_bounds(selector).is_some(), "{selector}");
                    cx.update(|window, cx| {
                        view.update(cx, |v, cx| {
                            for (f, _) in &v.planning.fields {
                                f.update(cx, |f, cx| f.set_value("Edited", window, cx));
                            }
                            cx.notify();
                        })
                    });
                } else {
                    let (action, key, expected) = match kind {
                        "agent" => ("answers.submit", "answers", json!(["Edited", "Edited"])),
                        "items" => (
                            "confirmed",
                            "items",
                            json!([{"name":"Edited","complexity":"simple"}]),
                        ),
                        _ => ("rework", "note", json!("Edited")),
                    };
                    assert!(cx.debug_bounds(action).is_some(), "{action}");
                    view.read_with(cx, |v, cx| {
                        let s = &v.page.as_ref().unwrap().detail.as_ref().unwrap().0;
                        let params = v.planning.params(s, action, cx).unwrap();
                        assert_eq!(Request::new(action, params).params[key], expected);
                    });
                }
            }
        }
    }

    #[gpui_kit::test]
    fn planning_live_activity_and_retry(cx: &mut TestAppContext) {
        cx.update(gpui_kit::init);
        let (view, cx) = cx.add_window_view(fixture);
        for count in 0..=1 {
            cx.update(|_,cx| view.update(cx, |v,cx| {
                planning(v,json!({"reason":"timeout","nextTurns":count,"fanouts":{"research":{"items":[{
                    "name":"API","status":"failed","attempts":1,"reason":"bad",
                    "activity":[vec![json!({"name":"repo_read","path":"src/x.rs"});count]]
                }]}}}));
                v.page.as_mut().unwrap().detail.as_mut().unwrap().0.run.status = "paused".into();
                cx.notify();
            }));
            cx.run_until_parked();
            cx.update(|window, cx| {
                _ = window.draw(cx);
            });
            assert!(cx.debug_bounds("workflow-job").is_some());
            assert_eq!(cx.debug_bounds("workflow-activity").is_some(), count > 0);
            assert_eq!(cx.debug_bounds("runs.retry").is_some(), count > 0);
        }
    }

    #[gpui_kit::test]
    fn revision_keeps_literal_proposal(cx: &mut TestAppContext) {
        cx.update(gpui_kit::init);
        let (view, cx) = cx.add_window_view(fixture);
        cx.simulate_resize(gpui_kit::size(gpui_kit::px(640.), gpui_kit::px(1600.)));
        view.update(cx, |v, cx| {
            planning(
                v,
                json!({"attempt":"a","feedback":"revise",
                "structured":{"proposal":{"sections":[{"title":"One","brief":"Overview",
                "body":"![literal](https://example.org)\u{1b}","executed":false}],
                "phases":[{"title":"Two","depends_on":["one"]}]}}}),
            );
            v.page
                .as_mut()
                .unwrap()
                .detail
                .as_mut()
                .unwrap()
                .0
                .run
                .status = "running".into();
            cx.notify();
        });
        cx.run_until_parked();
        cx.update(|window, cx| {
            _ = window.draw(cx);
        });
        assert!(cx.debug_bounds("workflow-section-body").is_some());
        assert!(cx.debug_bounds("workflow-save").is_some());
        view.read_with(cx, |v, cx| {
            assert_eq!(
                v.artifacts[":section0"].read(cx).text(),
                "![literal](https://example.org)�"
            );
        });
    }

    #[gpui_kit::test]
    fn decision_order_and_failed_research(cx: &mut TestAppContext) {
        cx.update(gpui_kit::init);
        let (_, cx) = cx.add_window_view(|w,cx| {
            let mut v = fixture(w,cx);
            planning(&mut v,json!({"fanouts":{"research":{"items":[{"status":"done"},{"name":"Tests","status":"failed"}]}},
                "structured":{"proposal":{"sections":[{"title":"Plan","body":"Draft"}]}}}));
            let s = &mut v.page.as_mut().unwrap().detail.as_mut().unwrap().0;
            s.run.template.nodes[0] = serde_json::from_value(json!({"type":"approval","id":"gate","next":{"approved":"end","rework":"rev","cancel":"end"}})).unwrap();
            v
        });
        cx.simulate_resize(gpui_kit::size(gpui_kit::px(640.), gpui_kit::px(1800.)));
        cx.run_until_parked();
        cx.update(|w, cx| {
            _ = w.draw(cx);
        });
        let mut y = |id| {
            cx.debug_bounds(id)
                .unwrap_or_else(|| panic!("missing {id}"))
                .top()
        };
        assert!(y("workflow-progress") < y("workflow-failures"));
        assert!(y("workflow-failures") < y("workflow-note"));
        assert!(y("workflow-note") < y("workflow-section-body"));
        assert!(y("workflow-section-body") < y("workflow-details"));
        assert!(cx.debug_bounds("workflow-events").is_none());
        let pos = cx.debug_bounds("workflow-details").unwrap().center();
        cx.simulate_click(pos, Modifiers::none());
        cx.run_until_parked();
        cx.update(|w, cx| {
            _ = w.draw(cx);
        });
        assert!(cx.debug_bounds("workflow-events").is_some());
        assert!(cx.debug_bounds("workflow-job").is_some());
    }

    #[gpui_kit::test]
    fn collapsed_launcher_retains_goal_and_controls_stay_apart(cx: &mut TestAppContext) {
        cx.update(gpui_kit::init);
        let (view, cx) = cx.add_window_view(|w, cx| {
            let mut v = fixture(w, cx);
            planning(
                &mut v,
                json!({"nextTurns":1,"estimate":{"turns":1,"parallel":1}}),
            );
            let page = v.page.as_mut().unwrap();
            page.runs.push(
                serde_json::from_value(json!({"id":"a","status":"running","goal":"Plan"})).unwrap(),
            );
            page.detail.as_mut().unwrap().0.run.status = "running".into();
            v.goal.update(cx, |s, cx| s.set_value("Keep", w, cx));
            v
        });
        cx.simulate_resize(gpui_kit::size(gpui_kit::px(640.), gpui_kit::px(820.)));
        cx.run_until_parked();
        cx.update(|w, cx| {
            _ = w.draw(cx);
        });
        assert!(cx.debug_bounds("start-ready").is_none());
        let pos = cx.debug_bounds("workflow-new").unwrap().center();
        cx.simulate_click(pos, Modifiers::none());
        cx.run_until_parked();
        cx.update(|w, cx| {
            _ = w.draw(cx);
        });
        assert!(cx.debug_bounds("start-ready").is_some());
        let estimate = cx.debug_bounds("workflow-estimate").unwrap();
        let main = cx.debug_bounds("runs.continue").unwrap();
        assert!(estimate.size.width > gpui_kit::px(0.) && estimate.left() >= main.right());
        assert!(estimate.right() <= gpui_kit::px(640.));
        let cancel = cx.debug_bounds("runs.cancel").unwrap();
        assert!(cx.debug_bounds("runs.pause").unwrap().right() < cancel.left());
        assert!(main.bottom() <= cancel.top());
        view.update(cx, |v, cx| {
            v.page
                .as_mut()
                .unwrap()
                .detail
                .as_mut()
                .unwrap()
                .0
                .automatic = true;
            cx.notify();
        });
        cx.run_until_parked();
        cx.update(|w, cx| {
            _ = w.draw(cx);
        });
        assert_eq!(cx.debug_bounds("runs.cancel").unwrap(), cancel);
    }

    #[gpui_kit::test]
    fn requests_reveal_once_and_status_matches_gate(cx: &mut TestAppContext) {
        cx.update(gpui_kit::init);
        let (view, cx) = cx.add_window_view(|w, cx| {
            let mut v = fixture(w, cx);
            v.page
                .as_mut()
                .unwrap()
                .detail
                .as_mut()
                .unwrap()
                .0
                .run
                .status = "running".into();
            v
        });
        cx.simulate_resize(gpui_kit::size(gpui_kit::px(640.), gpui_kit::px(800.)));
        cx.run_until_parked();
        cx.update(|w, cx| {
            _ = w.draw(cx);
        });
        view.update(cx, |v, cx| {
            planning(v, json!({"questions":["Why?"]}));
            let s = &v.page.as_ref().unwrap().detail.as_ref().unwrap().0;
            assert_eq!(
                super::text(cx, s.waiting_label()),
                "Waiting for your answers"
            );
            cx.notify();
        });
        for _ in 0..3 {
            cx.run_until_parked();
            cx.update(|w, cx| {
                _ = w.draw(cx);
            });
        }
        assert_eq!(
            cx.debug_bounds("workflow-now").unwrap().top(),
            cx.debug_bounds("workflows-body").unwrap().top()
        );
        view.update(cx, |v, cx| {
            let s = &mut v.page.as_mut().unwrap().detail.as_mut().unwrap().0;
            s.questions.clear();
            s.run.template.nodes[0].r#type = "items".into();
            assert_eq!(
                super::text(cx, s.waiting_label()),
                "Waiting for you to confirm topics"
            );
            s.run.template.nodes[0].r#type = "approval".into();
            assert_eq!(
                super::text(cx, s.waiting_label()),
                "Waiting for your decision"
            );
            publication(v, "open-pr", "waiting_approval");
            let s = &v.page.as_ref().unwrap().detail.as_ref().unwrap().0;
            assert_eq!(super::text(cx, s.waiting_label()), "Ready to publish");
        });
    }

    fn create() -> Request {
        Request::new(
            "runs.create",
            json!({"goal":"Draft","template":"test","version":1}),
        )
    }

    #[gpui_kit::test]
    fn failure_keeps_goal_and_retry_reuses_key_and_params(cx: &mut TestAppContext) {
        cx.update(gpui_kit::init);
        let (view, cx) = cx.add_window_view(fixture);
        cx.update(|window, cx| {
            view.update(cx, |v, cx| {
                v.goal.update(cx, |s, cx| s.set_value("Draft", window, cx));
                let request = v.begin(Some(create())).unwrap();
                let params = request.params.clone();
                assert!(params["key"].is_string());
                v.finish(request, Err(Error::Invalid), window, cx);
                assert_eq!(v.goal.read(cx).value().to_string(), "Draft");
                let retry = v.begin(None).unwrap();
                assert_eq!(retry.method, "runs.create");
                assert_eq!(retry.params, params);
            });
        });
    }

    #[gpui_kit::test]
    fn ignores_second_send_and_clears_only_unchanged_goal(cx: &mut TestAppContext) {
        cx.update(gpui_kit::init);
        for (goal, expected) in [("Edited", "Edited"), ("Draft", "")] {
            let (view, cx) = cx.add_window_view(fixture);
            cx.update(|window, cx| {
                view.update(cx, |v, cx| {
                    let request = v.begin(Some(create())).unwrap();
                    assert!(v.begin(Some(create())).is_none());
                    v.goal.update(cx, |s, cx| s.set_value(goal, window, cx));
                    let snapshot = v.page.as_mut().unwrap().detail.take().unwrap().0;
                    v.finish(request, Ok(snapshot), window, cx);
                    assert_eq!(v.goal.read(cx).value().to_string(), expected);
                });
            });
        }
    }

    #[gpui_kit::test]
    fn approval_shows_only_its_routes_and_cancel_needs_confirmation(cx: &mut TestAppContext) {
        cx.update(gpui_kit::init);
        let (view, cx) = cx.add_window_view(fixture);
        cx.run_until_parked();
        cx.update(|window, cx| {
            _ = window.draw(cx);
        });
        for action in ["approved", "rejected", "runs.pause"] {
            assert!(cx.debug_bounds(action).is_some(), "{action}");
        }
        for action in ["rework", "runs.step", "runs.resume"] {
            assert!(cx.debug_bounds(action).is_none(), "{action}");
        }
        let cancel = cx.debug_bounds("runs.cancel").unwrap().center();
        cx.simulate_click(cancel, Modifiers::none());
        cx.run_until_parked();
        view.read_with(cx, |view, _| {
            assert_eq!(view.confirm, Some((3, "runs.cancel".into())));
            assert!(!view.sending);
        });
    }
}
