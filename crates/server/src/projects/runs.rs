//! Runs, reports and deliveries. A run goes from its agent's `agent_start`
//! to `agent_settled`; what came into a thread's run meanwhile is kept
//! ([`store::Input`]): the orchestrator's tasks, a person's words, the
//! answers to its questions. At its end the rules
//! (`gentle_core::projects::reports`) decide what the orchestrator is told,
//! and the engine takes the place Pi Roam's host has there: it reports
//! itself a run that took in the orchestrator's words.
//!
//! Each message for an agent is a [`store::Delivery`], saved before it is
//! sent as the prompt `/gentle-projects:deliver <JSON>` and dropped once its
//! agent calls `delivered`. One whose agent started again is looked for in
//! its conversation file first (`details.id`), and sent again only when it
//! isn't there. Deliveries to one session go in order, one sender at a time.

use std::collections::HashSet;
use std::sync::Arc;

use gentle_core::projects::reports::{
    Heard, Outcome, QUOTE_MAX, RequestEnd, Unanswered, answer_words, answered_report, heard_in,
    keep_question, note_text, question_words, questions_of, quote, unanswered_report, yield_note,
};
use pi_rpc::extensions::{PROJECT_DELIVER, PROJECT_DELIVERY};
use pi_rpc::remote::relay::projects::QuestionView;
use pi_rpc::{UiAnswer, UiMethod, UiRequest};
use serde_json::{Value, json};

use super::store::{Delivery, From, Input, Kind, Run, Stopper};
use super::{Inner, Projects, apart, now, person};
use crate::host::Server;

/// How a thread's run ended.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum End {
    /// It answered, with its last words.
    Answered(Option<String>),
    Failed {
        reason: String,
        detail: Option<String>,
    },
    Stopped {
        by_person: bool,
    },
}

/// A new delivery's id.
pub fn delivery_id() -> String {
    format!("d-{}", crate::saved::new_id())
}

/// Why a run the model failed ended, as the original says it.
pub const MODEL_ERROR: &str = "model_error";

/// What is reported of a run of the orchestrator's task that a person stopped.
/// Pi Roam reports one as well; the words are ours.
pub const USER_STOPPED: &str = "A person stopped this thread.";

/// What an agent is told: kind, text, outcome and whether it starts a turn.
pub type Told = (Kind, String, Option<Outcome>, bool);

/// Adds a delivery `told` from `from` for `to` to project `at`, last: from
/// `main`, the orchestrator's session is its sender's.
pub fn queue(inner: &mut Inner, at: usize, to: &str, from: &str, told: Told) {
    let session = (from == "main").then(|| inner.projects[at].orchestrator.session.clone());
    queue_from(inner, at, to, from, session, told);
}

/// [`queue`] of a delivery that member `session` sends.
pub fn queue_from(
    inner: &mut Inner,
    at: usize,
    to: &str,
    from: &str,
    session: Option<String>,
    told: Told,
) {
    let (kind, text, outcome, turn) = told;
    inner.came(to);
    inner.projects[at].deliveries.push(Delivery {
        id: delivery_id(),
        to: to.into(),
        kind,
        from: from.into(),
        session,
        text,
        outcome,
        turn,
    });
}

/// A task from the orchestrator, which starts a turn.
pub fn task(text: String) -> Told {
    (Kind::Task, text, None, true)
}

/// The report text the orchestrator reads of thread `name`.
fn report_text(name: &str, text: &str) -> String {
    format!("Thread {} reported:\n{text}", quote(name, QUOTE_MAX))
}

/// Ends the run of thread `session` of project `at` as `end`: what it tells
/// the orchestrator is queued, what came in is forgotten, and its run stands
/// as it ended.
pub fn end_run(inner: &mut Inner, at: usize, session: &str, end: End) {
    let error = inner.live.get_mut(session).and_then(|live| {
        live.questions.clear();
        live.error.take()
    });
    let project = &mut inner.projects[at];
    let main = project.orchestrator.session.clone();
    let Some(thread) = project
        .threads
        .iter_mut()
        .find(|one| one.session == session)
    else {
        return;
    };
    let end = match (end, error) {
        (End::Answered(_), Some(detail)) => End::Failed {
            reason: MODEL_ERROR.into(),
            detail: Some(detail),
        },
        (end, _) => end,
    };
    let entries: Vec<_> = thread.inputs.iter().map(Input::entry).collect();
    let heard = heard_in(&entries, &questions_of(&thread.questions));
    let name = thread.name.clone();
    thread.inputs.clear();
    thread.stop = None;
    thread.cuts = 0;
    thread.cut_at = None;
    // Its time stays when its agent last asked the model; one that never did
    // rests all the same.
    if thread.last_activity == 0 {
        thread.last_activity = now();
    }
    // Its answer is news for a person who left the thread meanwhile (the
    // original's dot); a stop isn't.
    thread.ended = match &end {
        End::Stopped { .. } => 0,
        _ => now(),
    };
    thread.run = match &end {
        End::Failed { reason, .. } => Run::Failed(reason.clone()),
        _ => Run::Idle,
    };
    if let End::Answered(Some(answer)) = &end {
        thread.answer = Some(answer.clone());
    }
    let told = told_of(&name, &heard, &end);
    for told in told {
        // What came in is told by Projects, the report by the thread; both
        // name its session, as in the original.
        let from = if told.0 == Kind::Heard {
            ENGINE
        } else {
            name.as_str()
        };
        queue_from(inner, at, &main, from, Some(session.to_string()), told);
    }
}

/// What the orchestrator is told of a run of thread `name` that took in
/// `heard` and ended as `end`: kind, text, outcome and whether it starts a
/// turn, in order.
pub fn told_of(name: &str, heard: &Heard, end: &End) -> Vec<Told> {
    let mut told = Vec::new();
    let heard_note = |text: String| (Kind::Heard, text, None, false);
    let report = |text: &str, outcome| (Kind::Report, report_text(name, text), Some(outcome), true);
    if heard.orchestrator {
        // Pi Roam's host reports this run itself: here the engine does, with
        // what others said beside it, which starts no turn.
        if let Some(said) = yield_note(heard, heard) {
            told.push(heard_note(note_text(name, &said)));
        }
        match end {
            End::Answered(answer) => {
                told.push(report(&answer_words(answer.as_deref()), Outcome::Answered))
            }
            End::Stopped { by_person: false } => {}
            // Pi Roam reports a person's stop of the run it started itself,
            // in its own words.
            End::Stopped { by_person: true } => {
                told.push(report(USER_STOPPED, Outcome::Stopped));
            }
            End::Failed { .. } => {
                // Its words, as the rules say them of a run nobody asked for.
                let alone = Heard::default();
                let (reason, detail, by_person) = match end {
                    End::Failed { reason, detail } => (reason.as_str(), detail.as_deref(), false),
                    _ => ("aborted", None, true),
                };
                if let Unanswered::Report(said) =
                    unanswered_report(name, &alone, reason, detail, by_person)
                {
                    told.push(report(&said.text, said.outcome));
                }
            }
        }
        return told;
    }
    let report_of = match end {
        End::Answered(answer) => {
            answered_report(name, heard, answer.as_deref()).map(Unanswered::Report)
        }
        End::Failed { reason, detail } => Some(unanswered_report(
            name,
            heard,
            reason,
            detail.as_deref(),
            false,
        )),
        End::Stopped { by_person } => {
            Some(unanswered_report(name, heard, "aborted", None, *by_person))
        }
    };
    match report_of {
        Some(Unanswered::Report(said)) => {
            told.push(heard_note(said.came));
            told.push(report(&said.text, said.outcome));
        }
        Some(Unanswered::Note(said)) => told.push(heard_note(note_text(name, &said))),
        Some(Unanswered::Nothing) | None => {}
    }
    told
}

/// The text of an assistant message's parts.
fn text_of(content: &Value) -> Option<String> {
    let text: Vec<&str> = match content {
        Value::String(text) => vec![text.as_str()],
        Value::Array(parts) => parts
            .iter()
            .filter(|part| part["type"] == "text")
            .filter_map(|part| part["text"].as_str())
            .collect(),
        _ => Vec::new(),
    };
    let text = text.join("\n");
    (!text.trim().is_empty()).then_some(text)
}

/// An event of session `session`'s agent: its runs, its answers and their
/// failures, and the dialogs it closed itself.
pub fn heard_event(server: &Arc<Server>, session: &str, event: &Value) {
    let engine = &server.projects;
    let kind = event["type"].as_str().unwrap_or_default();
    if !matches!(
        kind,
        "agent_start" | "turn_start" | "message_end" | "agent_settled" | "extension_ui_response"
    ) {
        return;
    }
    let mut inner = engine.inner.lock().unwrap();
    let Some(at) = inner.of(session) else {
        return;
    };
    let thread = inner.is_thread(session);
    let mut save = None;
    match kind {
        "agent_start" => {
            let live = inner.live.entry(session.into()).or_default();
            live.error = None;
            live.answered = false;
            live.batch = 0;
            let member = inner.projects[at].member_mut(session).expect("a member");
            member.run = Run::Busy;
            // Stopped before it began: it goes no further.
            let stopped = member.stop.is_some();
            save = Some(inner.touch(at, true));
            if stopped {
                let (server, session) = (server.clone(), session.to_string());
                apart("project-stop", move || {
                    super::remote::abort(&server, &session)
                });
            }
        }
        // A thread's time is when its agent last asked the model, as the
        // original's: not when a run ends, nor a stop, a note or resolving.
        "turn_start" => {
            let at_now = now();
            let live = inner.live.entry(session.into()).or_default();
            let at_turn = match live.came_at.take() {
                Some(came) => {
                    live.lag = (at_now - came).max(0);
                    came
                }
                None => at_now - live.lag,
            };
            let member = inner.projects[at].member_mut(session).expect("a member");
            member.last_activity = member.last_activity.max(at_turn);
            save = Some(inner.touch(at, true));
        }
        "message_end" if event["message"]["role"] == "assistant" => {
            let message = &event["message"];
            // Its conversation has its model and effort from here on.
            let member = inner.projects[at].member_mut(session).expect("a member");
            member.model_due = false;
            if message["stopReason"] == "error" {
                let why = message["errorMessage"]
                    .as_str()
                    .unwrap_or("The provider returned an error")
                    .to_string();
                inner.live.entry(session.into()).or_default().error = Some(why);
            } else if let Some(text) = text_of(&message["content"]) {
                let member = inner.projects[at].member_mut(session).expect("a member");
                member.answer = Some(text);
                // Its final answer, as a crash's look at its conversation
                // takes it.
                if matches!(message["stopReason"].as_str(), Some("stop" | "length")) {
                    inner.live.entry(session.into()).or_default().answered = true;
                }
            }
        }
        "extension_ui_response" => {
            // The agent took back its question itself.
            let live = inner.live.entry(session.into()).or_default();
            if let Some(open) = live
                .questions
                .iter()
                .position(|question| event["id"] == question.dialog.as_str())
            {
                let dialog = live.questions.remove(open).dialog;
                let member = inner.projects[at].member_mut(session).expect("a member");
                member.inputs.push(Input::Settled {
                    request: dialog,
                    end: RequestEnd::Closed,
                    answer: None,
                });
                save = Some(inner.touch(at, true));
            }
        }
        "message_end"
            if thread && matches!(event["message"]["role"].as_str(), Some("user" | "custom")) =>
        {
            // The agent reads what came while it worked, the oldest first:
            // before its answer, it counts for the run under way; after it,
            // the run that answered ends here and this makes the next one.
            let (answered, batch) = inner
                .live
                .get(session)
                .map_or((false, 0), |live| (live.answered, live.batch));
            let member = inner.projects[at].member(session).expect("a member");
            if member.run != Run::Busy || member.later.is_empty() {
                return;
            }
            let (last, waiting) = (member.answer.clone(), member.later.len());
            let split = (answered && batch == 0).then(|| {
                let end = End::Answered(last);
                end_run(&mut inner, at, session, end);
                let live = inner.live.entry(session.into()).or_default();
                live.answered = false;
                live.batch = waiting;
                inner.projects[at].orchestrator.session.clone()
            });
            let live = inner.live.entry(session.into()).or_default();
            live.batch = live.batch.saturating_sub(1);
            let member = inner.projects[at].member_mut(session).expect("a member");
            member.run = Run::Busy;
            let read = member.later.remove(0);
            member.inputs.push(read);
            save = Some(inner.touch(at, split.is_some()));
            if let Some(main) = split {
                drop(inner);
                let (server, id) = (server.clone(), save.take().expect("saved").0);
                apart("project-report", move || {
                    server.projects.persist(&id);
                    super::engine::changed(&server, &id);
                    send(&server, &main, false);
                });
                return;
            }
        }
        "agent_settled" => {
            // What the person let it do in their copy lasts as long as the run.
            if let Some(live) = inner.live.get_mut(session) {
                live.own_copy = false;
            }
            let member = inner.projects[at].member(session).expect("a member");
            let was_running = member.run == Run::Busy;
            if !thread {
                // So does the worktree it did a task in: the next run starts
                // in its own folder.
                let member = inner.projects[at].member_mut(session).expect("a member");
                member.run = Run::Idle;
                member.cuts = 0;
                member.cut_at = None;
                member.worktree = None;
                save = Some(inner.touch(at, true));
            } else if was_running || !member.inputs.is_empty() {
                let end = if event["aborted"] == true {
                    End::Stopped {
                        by_person: member.stop != Some(Stopper::Orchestrator),
                    }
                } else {
                    // One whose final answer had no text gave none: its
                    // `answer` is then the run's before, which the panel
                    // still shows.
                    let said = inner.live.get(session).is_some_and(|live| live.answered);
                    End::Answered(member.answer.clone().filter(|_| said))
                };
                end_run(&mut inner, at, session, end);
                save = Some(inner.touch(at, true));
                let main = inner.projects[at].orchestrator.session.clone();
                drop(inner);
                let (server, id) = (server.clone(), save.take().expect("saved").0);
                // What the run did that the engine may not have heard of.
                look_back_later(&server, session);
                apart("project-report", move || {
                    server.projects.persist(&id);
                    super::engine::changed(&server, &id);
                    send(&server, &main, false);
                });
                return;
            }
        }
        _ => {}
    }
    drop(inner);
    if let Some((id, _)) = save {
        let server = server.clone();
        apart("project-save", move || {
            server.projects.persist(&id);
            super::engine::changed(&server, &id);
        });
    }
}

/// A dialog opened in `session`: a thread's question, kept for its report
/// and shown under it.
pub fn heard_dialog(engine: &Projects, session: &str, request: &UiRequest) {
    let (method, title, message, options) = match &request.method {
        UiMethod::Select { title, options } => ("select", title, None, options.clone()),
        UiMethod::Input { title, .. } => ("input", title, None, Vec::new()),
        UiMethod::Confirm { title, message, .. } => {
            ("confirm", title, Some(message.as_str()), Vec::new())
        }
        UiMethod::Editor { title, .. } => ("editor", title, None, Vec::new()),
        _ => return,
    };
    let mut inner = engine.inner.lock().unwrap();
    let Some(at) = inner.of(session).filter(|_| inner.is_thread(session)) else {
        return;
    };
    let member = inner.projects[at].member_mut(session).expect("a member");
    let words = question_words(title, message.filter(|message| !message.is_empty()));
    keep_question(&mut member.questions, &request.id, &words);
    let open = &mut inner.live.entry(session.into()).or_default().questions;
    // Heard of already with how another machine's guests stood.
    if open.iter().any(|one| one.dialog == request.id) {
        return;
    }
    open.push(QuestionView {
        dialog: request.id.clone(),
        text: title.clone(),
        method: Some(method.into()),
        message: message
            .filter(|message| !message.is_empty())
            .map(str::to_string),
        options,
        why: None,
    });
    let id = inner.touch(at, true).0;
    drop(inner);
    told_later(engine, &id);
}

/// Project `id` is saved, and who follows it told, on a thread of their
/// own: a question opened or settled in a thread changes its panel, with no
/// other news of the thread to carry it.
fn told_later(engine: &Projects, id: &str) {
    if let Some(server) = engine.server() {
        super::engine::save_later(&server, id);
    }
}

/// What a client wrote to `session`'s agent.
pub fn client_wrote(engine: &Projects, session: &str, command: &Value) {
    let mut inner = engine.inner.lock().unwrap();
    let Some(at) = inner.of(session).filter(|_| inner.is_thread(session)) else {
        return;
    };
    let member = inner.projects[at].member_mut(session).expect("a member");
    match command["type"].as_str() {
        Some(kind @ ("prompt" | "steer" | "follow_up")) => {
            let Some(words) = command["message"].as_str() else {
                return;
            };
            // The engine's own, and the app's requests to the agent's
            // extensions, are no person's words.
            if words.starts_with(PROJECT_DELIVER)
                || words.starts_with("/gentle:desktop")
                || words.starts_with("/gentle-ui:event")
            {
                return;
            }
            let _ = kind;
            // While its run goes on, it counts from when the agent reads it.
            member.came_in(Input::Words {
                from: From::Person(person()),
                words: words.into(),
            });
            inner.came(session);
        }
        Some("abort") if member.run == Run::Busy && member.stop.is_none() => {
            member.stop = Some(Stopper::Person);
        }
        _ => return,
    }
    let id = inner.touch(at, false).0;
    drop(inner);
    if let Some(server) = engine.server() {
        apart("project-save", move || {
            server.projects.persist(&id);
        });
    }
}

/// A client answered `session`'s dialog `dialog` with `answer`; none: its
/// time passed unanswered.
pub fn answered(engine: &Projects, session: &str, dialog: &str, answer: Option<&UiAnswer>) {
    let mut inner = engine.inner.lock().unwrap();
    let Some(at) = inner.of(session).filter(|_| inner.is_thread(session)) else {
        return;
    };
    let live = inner.live.entry(session.into()).or_default();
    live.questions.retain(|question| question.dialog != dialog);
    let (end, words) = match answer {
        Some(UiAnswer::Value(value)) => (RequestEnd::Resolved, Some(value.clone())),
        Some(UiAnswer::Confirmed(yes)) => (
            RequestEnd::Resolved,
            Some(if *yes { "yes" } else { "no" }.to_string()),
        ),
        Some(UiAnswer::Cancelled) => (RequestEnd::Declined, None),
        None => (RequestEnd::Expired, None),
    };
    let member = inner.projects[at].member_mut(session).expect("a member");
    member.inputs.push(Input::Settled {
        request: dialog.into(),
        end,
        answer: words,
    });
    let id = inner.touch(at, true).0;
    drop(inner);
    told_later(engine, &id);
}

/// Thread `session`'s agent stopped failing, for `why`: a run it had going,
/// or a task it had not begun, failed; what waited for it is told with the
/// failure ([`told_waiting`]).
pub fn agent_ended(server: &Arc<Server>, session: &str, why: &str) {
    let (id, main) = {
        let mut inner = server.projects.inner.lock().unwrap();
        let Some(at) = inner.of(session).filter(|_| inner.is_thread(session)) else {
            return;
        };
        let member = inner.projects[at].member(session).expect("a member");
        if member.run != Run::Busy && member.inputs.is_empty() && member.later.is_empty() {
            return;
        }
        told_waiting(&mut inner, at, session);
        end_run(
            &mut inner,
            at,
            session,
            End::Failed {
                reason: "exited".into(),
                detail: Some(why.to_string()),
            },
        );
        inner.projects[at]
            .deliveries
            .retain(|one| one.to != session);
        inner.touch(at, true);
        (
            inner.projects[at].id.clone(),
            inner.projects[at].orchestrator.session.clone(),
        )
    };
    server.projects.persist(&id);
    super::engine::changed(server, &id);
    send(server, &main, false);
}

/// Words that waited for member `session` of project `at` to read them come
/// into its run, which fails: its report names them, and none counts for a
/// later run. Its deliveries go: nothing of them is lost unsaid.
fn told_waiting(inner: &mut Inner, at: usize, session: &str) {
    if let Some(member) = inner.projects[at].member_mut(session) {
        let mut later = std::mem::take(&mut member.later);
        member.inputs.append(&mut later);
    }
}

/// Thread `session`, which could not start for `why`, failed: the
/// orchestrator is told, with what waited for it ([`told_waiting`]).
pub fn failed_start(server: &Arc<Server>, session: &str, why: &str) {
    let (id, main) = {
        let mut inner = server.projects.inner.lock().unwrap();
        let Some(at) = inner.of(session) else {
            return;
        };
        told_waiting(&mut inner, at, session);
        end_run(
            &mut inner,
            at,
            session,
            End::Failed {
                reason: "start".into(),
                detail: Some(why.to_string()),
            },
        );
        inner.projects[at]
            .deliveries
            .retain(|one| one.to != session);
        inner.touch(at, true);
        (
            inner.projects[at].id.clone(),
            inner.projects[at].orchestrator.session.clone(),
        )
    };
    server.projects.persist(&id);
    super::engine::changed(server, &id);
    send(server, &main, false);
}

/// What an agent whose run a crash cut short is told, by a delivery: it
/// starts a turn, and what came into the run still counts as come into it.
pub const GO_ON: &str = "Gentle Shell stopped while you worked and started you again. Go on where you stopped: what you were given still stands, and your final answer is still what counts.";

/// Who sends [`GO_ON`].
pub const ENGINE: &str = "Projects";

/// How many crashes in a row may cut one run short without a new entry in
/// its conversation before it is ended as failed: one that brings the server
/// down doesn't do so for ever.
pub const CUTS_MAX: u32 = 3;

/// What the orchestrator reads of a run ended that way.
const CUT_TOO_OFTEN: &str =
    "Gentle Shell stopped while it ran, three times in a row without it getting further.";

/// What a conversation file says of a run a crash cut short.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Cut {
    /// It ends with the run's final answer: the run ended.
    Answered(Option<String>),
    /// It ends with a run that was stopped; it has `entries` messages.
    Stopped { entries: usize },
    /// The run was under way; the conversation has `entries` messages.
    Going { entries: usize },
    /// There is no conversation: its agent hadn't written it yet (Pi does so
    /// with its first answer), so there is nothing to go on with.
    Nothing,
}

/// How the run of the conversation in `file` stands: its last message (or
/// delivery, which came after any answer before it) says.
pub fn cut_in(file: Option<&str>) -> Cut {
    let text = match file.map(std::fs::read_to_string) {
        Some(Ok(text)) => text,
        None => String::new(),
        Some(Err(error)) if error.kind() == std::io::ErrorKind::NotFound => String::new(),
        // It is there: what it holds isn't given again.
        Some(Err(_)) => return Cut::Going { entries: 0 },
    };
    if text.trim().is_empty() {
        return Cut::Nothing;
    }
    let mut entries = 0;
    let mut last = Value::Null;
    for line in text.lines() {
        let Ok(entry) = serde_json::from_str::<Value>(line) else {
            continue;
        };
        match entry["type"].as_str() {
            Some("message") => {
                entries += 1;
                last = entry["message"].clone();
            }
            Some("custom_message") if entry["customType"] == PROJECT_DELIVERY => {
                last = Value::Null;
            }
            _ => {}
        }
    }
    if last["role"] == "assistant" {
        match last["stopReason"].as_str() {
            Some("stop" | "length") => return Cut::Answered(text_of(&last["content"])),
            Some("aborted") => return Cut::Stopped { entries },
            _ => {}
        }
    }
    Cut::Going { entries }
}

/// At the start, before any session: each agent whose run a crash cut
/// short. A run whose conversation ends with its final answer ended, and is
/// reported as answered; one stopped, as stopped; any other goes on, told
/// by a delivery, unless it was cut [`CUTS_MAX`] times without a new entry:
/// then it failed, and is told once. A thread counts as cut also when
/// something came into a run that never began and nothing waits to begin
/// it. Answers the projects changed.
pub fn after_crash(inner: &mut Inner) -> Vec<usize> {
    let mut touched = Vec::new();
    for at in 0..inner.projects.len() {
        let project = &inner.projects[at];
        let cut: Vec<(String, bool)> = std::iter::once(&project.orchestrator)
            .chain(&project.threads)
            .filter(|member| {
                let thread = member.session != project.orchestrator.session;
                let waits = project
                    .deliveries
                    .iter()
                    .any(|one| one.to == member.session);
                // One on another machine goes on there, which tells.
                !member.is_remote()
                    && (member.run == Run::Busy || (thread && !member.inputs.is_empty() && !waits))
            })
            .map(|member| {
                let thread = member.session != project.orchestrator.session;
                (member.session.clone(), thread)
            })
            .collect();
        for (session, thread) in &cut {
            after_cut(inner, at, session, *thread);
        }
        if !cut.is_empty() {
            inner.touch(at, true);
            touched.push(at);
        }
    }
    touched
}

/// [`after_crash`] of member `session` of project `at`.
fn after_cut(inner: &mut Inner, at: usize, session: &str, thread: bool) {
    let member = inner.projects[at].member(session).expect("a member");
    let file = member.file.clone();
    let cut = cut_in(file.as_deref());
    if thread {
        follow_opened(inner, at, session, opened_in(file.as_deref()).urls);
        // Its file may be known only once its agent starts again.
        inner.rescan.insert(session.to_string());
        // It gave its final answer, and then read what came after it (Pi
        // keeps one run for both): the run that answered ended there, and
        // what it read after makes the run that goes on.
        // Only while that run is still open: one reported already left
        // nothing of itself.
        let member = inner.projects[at].member(session).expect("a member");
        let later = !member.later.is_empty() && !member.inputs.is_empty();
        if later
            && matches!(cut, Cut::Going { .. })
            && let Some(answer) = answered_then_more(file.as_deref())
        {
            end_run(inner, at, session, End::Answered(answer));
            let member = inner.projects[at].member_mut(session).expect("a member");
            member.inputs = std::mem::take(&mut member.later);
            member.run = Run::Busy;
        }
    }
    after_cut_as(inner, at, session, thread, cut);
}

/// The final answer conversation `file` ends with before the deliveries and
/// a person's words that follow it, when nothing else came after them.
fn answered_then_more(file: Option<&str>) -> Option<Option<String>> {
    let text = std::fs::read_to_string(file?).ok()?;
    let mut answer = None;
    let mut then_more = false;
    for line in text.lines() {
        let Ok(entry) = serde_json::from_str::<Value>(line) else {
            continue;
        };
        match entry["type"].as_str() {
            Some("message") if entry["message"]["role"] == "user" && answer.is_some() => {
                then_more = true;
            }
            Some("message") => {
                let message = &entry["message"];
                then_more = false;
                answer = (message["role"] == "assistant"
                    && matches!(message["stopReason"].as_str(), Some("stop" | "length")))
                .then(|| text_of(&message["content"]));
            }
            Some("custom_message") if entry["customType"] == PROJECT_DELIVERY => {
                then_more |= answer.is_some();
            }
            _ => {}
        }
    }
    answer.filter(|_| then_more)
}

/// A pull request thread `session` of project `at` opened as the stop
/// came, before the engine heard of the command (`ran`), is its own all the
/// same: it is followed, so its news is told. Whether one was added.
pub fn follow_opened(inner: &mut Inner, at: usize, session: &str, opened: Vec<String>) -> bool {
    let known: Vec<String> = inner.projects[at]
        .record
        .outputs
        .get(session)
        .map(|output| output.pulls.clone())
        .unwrap_or_default();
    let opened: Vec<String> = opened
        .into_iter()
        .filter(|url| !known.contains(url))
        .collect();
    if opened.is_empty() {
        return false;
    }
    match inner.projects[at].record.add_pulls(session, &opened, true) {
        Ok(()) => true,
        Err(error) => {
            eprintln!("project session {session}: {}", error.agent_text());
            false
        }
    }
}

/// Reads thread `session`'s conversation, on a thread of its own, for pull
/// requests it opened that the engine didn't hear of: the agent outlives a
/// server that is killed, and its `ran` call is lost then, while what
/// `gh pr create` printed is in its conversation. Those are followed, and
/// their news told, once.
pub fn look_back_later(server: &Arc<Server>, session: &str) {
    let (server, session) = (server.clone(), session.to_string());
    apart("project-look-back", move || {
        let file = server
            .project_session(&session)
            .and_then(|look| look.file)
            .or_else(|| server.projects.file_of(&session));
        let Opened {
            urls: mut opened,
            unanswered,
        } = opened_in(file.as_deref());
        // `gh pr create` ran, but its answer reached nothing: a kill cut the
        // command. GitHub knows the branch's pull request.
        if unanswered {
            let cwd = {
                let inner = server.projects.inner.lock().unwrap();
                inner.of(&session).and_then(|at| {
                    let member = inner.projects[at].member(&session)?;
                    Some(member.worktree.clone().unwrap_or(member.folder.clone()))
                })
            };
            if let Some(url) =
                cwd.and_then(|cwd| super::pulls::branch_pull(std::path::Path::new(&cwd)))
                && !opened.contains(&url)
            {
                opened.push(url);
            }
        }
        if opened.is_empty() {
            return;
        }
        let id = {
            let mut inner = server.projects.inner.lock().unwrap();
            let Some(at) = inner.of(&session) else {
                return;
            };
            if !follow_opened(&mut inner, at, &session, opened) {
                return;
            }
            inner.touch(at, true).0
        };
        eprintln!("project session {session}: follows a pull request it opened unheard");
        server.projects.persist(&id);
        super::engine::changed(&server, &id);
    });
}

/// What a conversation says of the pull requests it opened.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Opened {
    /// Those `gh pr create` printed.
    pub urls: Vec<String>,
    /// A `gh pr create` whose answer isn't there: the command was cut.
    pub unanswered: bool,
}

/// The pull requests `gh pr create` opened in conversation `file`, as the
/// `ran` calls would have told them.
pub fn opened_in(file: Option<&str>) -> Opened {
    let text = file
        .and_then(|file| std::fs::read_to_string(file).ok())
        .unwrap_or_default();
    let mut commands = std::collections::HashMap::new();
    let mut opened = Vec::new();
    for line in text.lines() {
        if !line.contains("bash") {
            continue;
        }
        let Ok(entry) = serde_json::from_str::<Value>(line) else {
            continue;
        };
        let message = &entry["message"];
        match message["role"].as_str() {
            Some("assistant") => {
                for part in message["content"].as_array().into_iter().flatten() {
                    if part["type"] == "toolCall" && part["name"] == "bash" {
                        commands.insert(
                            part["id"].as_str().unwrap_or_default().to_string(),
                            part["arguments"]["command"].clone(),
                        );
                    }
                }
            }
            Some("toolResult") if message["toolName"] == "bash" => {
                let call = message["toolCallId"].as_str().unwrap_or_default();
                let Some(command) = commands.remove(call) else {
                    continue;
                };
                let found = gentle_core::projects::pulls::pulls_in(
                    "bash",
                    &json!({"command": command}),
                    &json!({"content": message["content"]}),
                );
                for url in found {
                    if !opened.contains(&url) {
                        opened.push(url);
                    }
                }
            }
            _ => {}
        }
    }
    let creates = |command: &Value| {
        !gentle_core::projects::pulls::pulls_in(
            "bash",
            &json!({"command": command}),
            &json!({"content": [{"type": "text", "text": "https://github.com/o/r/pull/1"}]}),
        )
        .is_empty()
    };
    Opened {
        unanswered: commands.values().any(creates),
        urls: opened,
    }
}

/// Member `session` of project `at`, whose run a stop cut short as `cut`
/// says, ends or goes on.
fn after_cut_as(inner: &mut Inner, at: usize, session: &str, thread: bool, cut: Cut) {
    let member = inner.projects[at].member(session).expect("a member");
    let stop = member.stop;
    let end = match cut {
        Cut::Answered(answer) => Some(End::Answered(answer)),
        // A stop saved before the crash counts, whether or not its
        // conversation shows it.
        _ if stop.is_some() => Some(End::Stopped {
            by_person: stop != Some(Stopper::Orchestrator),
        }),
        Cut::Stopped { entries } | Cut::Going { entries } => going(inner, at, session, entries),
        Cut::Nothing => anew(inner, at, session, thread),
    };
    let Some(end) = end else {
        eprintln!("project session {session}: a stop cut its run short, it goes on");
        return;
    };
    eprintln!("project session {session}: a stop cut its run short, it ended: {end:?}");
    // Told to go on before: it goes no more.
    inner.projects[at]
        .deliveries
        .retain(|one| !(one.to == session && one.from == ENGINE && one.kind == Kind::Task));
    if thread {
        end_run(inner, at, session, end);
        return;
    }
    let member = inner.projects[at].member_mut(session).expect("a member");
    member.cuts = 0;
    member.cut_at = None;
    // As at the end of any run of its own: the next starts in its own folder.
    member.worktree = None;
    member.run = match end {
        End::Failed { reason, .. } => Run::Failed(reason),
        _ => Run::Idle,
    };
}

/// Member `session` of project `at`, whose conversation has `entries`
/// messages, goes on: told to, once. None; or how its run ended, when it was
/// cut too often without a new entry.
fn going(inner: &mut Inner, at: usize, session: &str, entries: usize) -> Option<End> {
    let member = inner.projects[at].member_mut(session).expect("a member");
    member.cuts = if member.cut_at == Some(entries) {
        member.cuts + 1
    } else {
        1
    };
    member.cut_at = Some(entries);
    if member.cuts >= CUTS_MAX {
        return Some(End::Failed {
            reason: "interrupted".into(),
            detail: Some(CUT_TOO_OFTEN.into()),
        });
    }
    member.run = Run::Busy;
    let told = inner.projects[at]
        .deliveries
        .iter()
        .any(|one| one.to == session && one.from == ENGINE && one.kind == Kind::Task);
    if !told {
        queue_from(
            inner,
            at,
            session,
            ENGINE,
            Some(session.to_string()),
            (Kind::Task, GO_ON.into(), None, true),
        );
    }
    None
}

/// Member `session` of project `at`, cut short before its agent wrote its
/// conversation: a thread is given again all words that came in, those it
/// hadn't read yet too, in order and each from whom it came; anything else
/// is told to go on.
fn anew(inner: &mut Inner, at: usize, session: &str, thread: bool) -> Option<End> {
    let member = inner.projects[at].member_mut(session).expect("a member");
    let mut later = std::mem::take(&mut member.later);
    member.inputs.append(&mut later);
    let said: Vec<(From, String)> = member
        .inputs
        .iter()
        .filter_map(|input| match input {
            Input::Words { from, words } if thread => Some((from.clone(), words.clone())),
            _ => None,
        })
        .collect();
    if said.is_empty() {
        return going(inner, at, session, 0);
    }
    member.cuts = if member.cut_at == Some(0) {
        member.cuts + 1
    } else {
        1
    };
    member.cut_at = Some(0);
    if member.cuts >= CUTS_MAX {
        return Some(End::Failed {
            reason: "interrupted".into(),
            detail: Some(CUT_TOO_OFTEN.into()),
        });
    }
    member.run = Run::Busy;
    // Its conversation has none of them: those still waiting go again with
    // the rest, once.
    inner.projects[at]
        .deliveries
        .retain(|one| !(one.to == session && matches!(one.kind, Kind::Task | Kind::Pull)));
    for (from, words) in said {
        let me = Some(session.to_string());
        match from {
            From::Main => queue(inner, at, session, "main", task(words)),
            From::Person(_) => queue_from(inner, at, session, "person", None, task(words)),
            From::Thread(name) => queue_from(inner, at, session, &name, None, task(words)),
            From::Engine => queue_from(
                inner,
                at,
                session,
                ENGINE,
                me,
                (Kind::Pull, words, None, true),
            ),
        }
    }
    None
}

/// Thread `session` on another machine, whose run a stop of that machine's
/// server cut short, as its journal says (`event`: `{"type":"cut",
/// "answered"?, "answer"?, "stopped"?, "entries"}`): ended, or told to go
/// on, as a thread here after a crash.
pub fn guest_cut(server: &Arc<Server>, session: &str, event: &Value) {
    let cut = if event["answered"] == true {
        Cut::Answered(event["answer"].as_str().map(str::to_string))
    } else {
        let entries = event["entries"].as_u64().unwrap_or(0) as usize;
        if event["nothing"] == true {
            Cut::Nothing
        } else if event["stopped"] == true {
            Cut::Stopped { entries }
        } else {
            Cut::Going { entries }
        }
    };
    let (id, main) = {
        let mut inner = server.projects.inner.lock().unwrap();
        let Some(at) = inner.of(session) else {
            return;
        };
        let busy = inner.projects[at]
            .member(session)
            .is_some_and(|member| member.run == Run::Busy || !member.inputs.is_empty());
        if !busy {
            return;
        }
        after_cut_as(&mut inner, at, session, true, cut);
        inner.touch(at, true);
        (
            inner.projects[at].id.clone(),
            inner.projects[at].orchestrator.session.clone(),
        )
    };
    server.projects.persist(&id);
    let (server, session) = (server.clone(), session.to_string());
    apart("project-send", move || {
        super::engine::changed(&server, &id);
        send(&server, &main, false);
        send(&server, &session, false);
    });
}

/// The ids of the deliveries in conversation `file`.
pub(crate) fn landed(file: &str, wanted: &[String]) -> HashSet<String> {
    let Ok(text) = std::fs::read_to_string(file) else {
        return HashSet::new();
    };
    let mut found = HashSet::new();
    for line in text.lines() {
        if !line.contains(PROJECT_DELIVERY) || !wanted.iter().any(|id| line.contains(id.as_str())) {
            continue;
        }
        let Ok(entry) = serde_json::from_str::<Value>(line) else {
            continue;
        };
        if entry["customType"] == PROJECT_DELIVERY
            && let Some(id) = entry["details"]["id"].as_str()
        {
            found.insert(id.to_string());
        }
    }
    found
}

/// Sends `session`'s agent what waits for it, in order; `started`: its agent
/// just started, so its set model is given again. One asleep is woken for
/// it, which sends it then.
pub fn send(server: &Arc<Server>, session: &str, started: bool) {
    let engine = &server.projects;
    let turn = engine.sending(session);
    let _sending = turn.lock().unwrap();
    // One on another machine gets it through its link.
    if super::remote::machine_of(server, session).is_some() {
        return super::remote::send(server, session);
    }
    let look = server.project_session(session);
    let (pending, scanned, model) = {
        let mut inner = engine.inner.lock().unwrap();
        let Some(at) = inner.of(session) else {
            return;
        };
        // What a session that starts again resumes.
        if let Some(file) = look.as_ref().and_then(|look| look.file.clone()) {
            let member = inner.projects[at].member_mut(session).expect("a member");
            if member.file.as_ref() != Some(&file) {
                member.file = Some(file);
                inner.touch(at, false);
            }
        }
        // A thread a stop cut short: what it did then that the engine missed.
        if started && inner.rescan.remove(session) {
            look_back_later(server, session);
        }
        let project = &inner.projects[at];
        let live = inner.live.get(session);
        let sent = live.map(|live| live.sent.clone()).unwrap_or_default();
        let pending: Vec<Delivery> = project
            .deliveries
            .iter()
            .filter(|one| one.to == session && !sent.contains(&one.id))
            .cloned()
            .collect();
        let model = project
            .member(session)
            .filter(|member| member.model_due)
            .map(|member| (member.model.clone(), member.effort.clone()));
        (pending, live.is_some_and(|live| live.scanned), model)
    };
    let Some(look) = look else {
        return;
    };
    let Some(process) = look.process else {
        if !pending.is_empty() && look.available {
            let (server, session) = (server.clone(), session.to_string());
            apart("project-wake", move || {
                if let Err(why) = server.wake_project_session(&session) {
                    eprintln!("project session {session}: could not wake it: {why}");
                }
            });
        }
        return;
    };
    if started && let Some((model, effort)) = model {
        super::remote::give(&process, model.as_deref(), effort.as_deref());
    }
    if pending.is_empty() {
        return;
    }
    // Those in its conversation already landed before its agent started.
    let mut dropped = HashSet::new();
    if !scanned {
        let ids: Vec<String> = pending.iter().map(|one| one.id.clone()).collect();
        if let Some(file) = &look.file {
            dropped = landed(file, &ids);
        }
        let id = {
            let mut inner = engine.inner.lock().unwrap();
            inner.live.entry(session.into()).or_default().scanned = true;
            let Some(at) = inner.of(session) else {
                return;
            };
            if dropped.is_empty() {
                None
            } else {
                inner.projects[at]
                    .deliveries
                    .retain(|one| !dropped.contains(&one.id));
                Some(inner.touch(at, false).0)
            }
        };
        if let Some(id) = id {
            engine.persist(&id);
        }
    }
    for delivery in pending.into_iter().filter(|one| !dropped.contains(&one.id)) {
        {
            let mut inner = engine.inner.lock().unwrap();
            let still = inner.of(session).is_some_and(|at| {
                inner.projects[at]
                    .deliveries
                    .iter()
                    .any(|one| one.id == delivery.id)
            });
            if !still {
                continue;
            }
            inner
                .live
                .entry(session.into())
                .or_default()
                .sent
                .insert(delivery.id.clone());
        }
        let prompt = format!("{PROJECT_DELIVER} {}", delivery.to_prompt());
        if let Err(error) = process.relay(json!({"type": "prompt", "message": prompt})) {
            eprintln!(
                "project session {session}: could not send it {}: {error:#}",
                delivery.id
            );
            let mut inner = engine.inner.lock().unwrap();
            if let Some(live) = inner.live.get_mut(session) {
                live.sent.remove(&delivery.id);
            }
            return;
        }
    }
}

/// Session `session`'s agent says delivery `id` is in its conversation.
pub fn delivered(server: &Arc<Server>, session: &str, id: &str) {
    let project = {
        let mut inner = server.projects.inner.lock().unwrap();
        let Some(at) = inner.of(session) else {
            return;
        };
        let before = inner.projects[at].deliveries.len();
        inner.projects[at]
            .deliveries
            .retain(|one| !(one.id == id && one.to == session));
        if inner.projects[at].deliveries.len() == before {
            return;
        }
        if let Some(live) = inner.live.get_mut(session) {
            live.sent.remove(id);
        }
        inner.touch(at, false).0
    };
    server.projects.persist(&project);
}

#[cfg(test)]
mod tests {
    use super::*;
    use gentle_core::projects::reports::Said;

    fn heard(orchestrator: bool, said: &[&str]) -> Heard {
        Heard {
            orchestrator,
            said: said
                .iter()
                .map(|line| Said {
                    line: line.to_string(),
                    person: true,
                })
                .collect(),
        }
    }

    use super::super::store::{Member, Saved};

    /// A scratch folder of its own, removed when dropped.
    struct Folder(std::path::PathBuf);

    impl Folder {
        fn new(name: &str) -> Self {
            let dir = std::env::temp_dir().join(format!(
                "gss-cut-{name}-{}-{}",
                std::process::id(),
                crate::saved::new_id()
            ));
            std::fs::create_dir_all(&dir).unwrap();
            Self(dir)
        }

        /// A conversation file of `lines`.
        fn conversation(&self, name: &str, lines: &[Value]) -> String {
            let file = self.0.join(name);
            let text: String = lines.iter().map(|line| format!("{line}\n")).collect();
            std::fs::write(&file, text).unwrap();
            file.display().to_string()
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn message(role: &str, stop: &str, text: &str) -> Value {
        json!({"type": "message", "message": {"role": role, "stopReason": stop,
            "content": [{"type": "text", "text": text}]}})
    }

    fn delivery_entry(id: &str) -> Value {
        json!({"type": "custom_message", "customType": PROJECT_DELIVERY, "details": {"id": id}})
    }

    #[test]
    fn a_conversation_says_how_a_cut_run_stands() {
        let folder = Folder::new("file");
        let task = delivery_entry("d1");
        let user = message("user", "", "go");
        let answer = message("assistant", "stop", "All done");
        let tool = message("assistant", "toolUse", "Let me look");
        let todo = json!({"type": "custom_message", "customType": "gentle-todo-state"});
        let file = |lines: &[Value]| folder.conversation("c.jsonl", lines);
        assert_eq!(
            cut_in(Some(&file(&[task.clone(), answer.clone(), todo.clone()]))),
            Cut::Answered(Some("All done".into())),
            "what isn't a message or a delivery doesn't count"
        );
        assert_eq!(
            cut_in(Some(&file(&[answer.clone(), delivery_entry("d2")]))),
            Cut::Going { entries: 1 },
            "a delivery after the answer starts another run"
        );
        assert_eq!(
            cut_in(Some(&file(&[user.clone(), tool.clone()]))),
            Cut::Going { entries: 2 }
        );
        let aborted = message("assistant", "aborted", "");
        assert_eq!(
            cut_in(Some(&file(&[user, aborted]))),
            Cut::Stopped { entries: 2 }
        );
        assert_eq!(cut_in(Some("/nowhere/at/all.jsonl")), Cut::Nothing);
        assert_eq!(cut_in(None), Cut::Nothing);
    }

    /// A project whose orchestrator is `main` and whose threads are
    /// `threads`.
    fn inner_with(main: Member, threads: Vec<Member>) -> Inner {
        Inner {
            projects: vec![Saved {
                id: "p1".into(),
                name: "Shop".into(),
                created: 1,
                revision: 1,
                record: Default::default(),
                orchestrator: main,
                threads,
                deliveries: Vec::new(),
                added: Default::default(),
                questions: Vec::new(),
            }],
            ..Inner::default()
        }
    }

    fn busy(session: &str, name: &str, file: Option<String>) -> Member {
        let mut member = Member::new(session, "/w", "local", name, 1);
        member.run = Run::Busy;
        member.file = file;
        member
    }

    fn told(inner: &Inner) -> Vec<(String, Kind, String)> {
        inner.projects[0]
            .deliveries
            .iter()
            .map(|one| (one.to.clone(), one.kind, one.text.clone()))
            .collect()
    }

    /// An answer that came after the person left the thread is
    /// news; a stop is none. Its place in the list stays either way.
    #[test]
    fn the_end_of_a_run_is_news_unless_it_was_stopped() {
        let failed = End::Failed {
            reason: MODEL_ERROR.into(),
            detail: None,
        };
        let stopped = End::Stopped { by_person: true };
        for (end, news) in [
            (End::Answered(Some("Done".into())), true),
            (failed, true),
            (stopped, false),
        ] {
            let mut thread = busy("t1", "Docs", None);
            thread.last_activity = 7;
            let mut inner = inner_with(busy("m", "Shop", None), vec![thread]);
            end_run(&mut inner, 0, "t1", end.clone());
            let thread = &inner.projects[0].threads[0];
            assert_eq!(thread.last_activity, 7, "{end:?}");
            assert_eq!(thread.ended > 7, news, "{end:?}");
        }
    }

    #[test]
    fn a_run_a_crash_cut_is_reported_once_when_it_answered_and_goes_on_otherwise() {
        let folder = Folder::new("crash");
        let answered = folder.conversation(
            "answered.jsonl",
            &[
                delivery_entry("d1"),
                message("assistant", "stop", "Shipped it"),
            ],
        );
        let going = folder.conversation("going.jsonl", &[delivery_entry("d2")]);
        let mut done = busy("t1", "Done", Some(answered));
        done.inputs.push(Input::Words {
            from: From::Main,
            words: "ship it".into(),
        });
        let mut long = busy("t2", "Long", Some(going));
        long.inputs.push(Input::Words {
            from: From::Main,
            words: "take long".into(),
        });
        // Given its task, which began no run before the crash.
        let mut given = Member::new("t3", "/w", "local", "Given", 1);
        given.inputs.push(Input::Words {
            from: From::Main,
            words: "begin".into(),
        });
        let idle = Member::new("t4", "/w", "local", "Idle", 1);
        let mut inner = inner_with(busy("m", "Shop", None), vec![done, long, given, idle]);
        assert_eq!(after_crash(&mut inner), vec![0]);
        let all = told(&inner);
        assert_eq!(
            all,
            [
                ("m".into(), Kind::Task, GO_ON.into()),
                (
                    "m".into(),
                    Kind::Report,
                    "Thread \"Done\" reported:\nShipped it".into()
                ),
                ("t2".into(), Kind::Task, GO_ON.into()),
                // No conversation yet: its task again.
                ("t3".into(), Kind::Task, "begin".into()),
            ]
        );
        let project = &inner.projects[0];
        assert_eq!(project.threads[0].run, Run::Idle);
        assert_eq!(project.threads[0].answer.as_deref(), Some("Shipped it"));
        assert_eq!(project.threads[1].run, Run::Busy, "it goes on");
        assert_eq!(project.threads[1].inputs.len(), 1, "what came in stays");
        assert_eq!(project.threads[1].cuts, 1);
        assert_eq!(project.threads[3].run, Run::Idle);

        // Cut again before it got further: told to go on once; the third
        // time it failed, and is told once.
        after_crash(&mut inner);
        assert_eq!(told(&inner).len(), 4, "nothing told twice");
        assert_eq!(inner.projects[0].threads[1].cuts, 2);
        after_crash(&mut inner);
        let all = told(&inner);
        let thread = &inner.projects[0].threads[1];
        assert_eq!(thread.run, Run::Failed("interrupted".into()));
        assert!(thread.inputs.is_empty());
        assert!(
            !all.iter().any(|one| one.0 == "t2"),
            "no more going on: {all:?}"
        );
        let failed: Vec<_> = all
            .iter()
            .filter(|one| {
                one.2
                    .starts_with("Thread \"Long\" reported:\nFailed: interrupted.")
            })
            .collect();
        assert_eq!(failed.len(), 1, "{all:?}");
        assert_eq!(
            inner.projects[0].orchestrator.run,
            Run::Failed("interrupted".into()),
            "its own run, too"
        );
        after_crash(&mut inner);
        assert_eq!(told(&inner), all, "told once");
    }

    #[test]
    fn a_cut_run_that_got_further_is_counted_anew() {
        let folder = Folder::new("further");
        let file = folder.conversation("c.jsonl", &[message("user", "", "go")]);
        let mut inner = inner_with(busy("m", "Shop", Some(file.clone())), Vec::new());
        after_crash(&mut inner);
        after_crash(&mut inner);
        assert_eq!(inner.projects[0].orchestrator.cuts, 2);
        folder.conversation(
            "c.jsonl",
            &[
                message("user", "", "go"),
                message("assistant", "toolUse", "Reading"),
            ],
        );
        after_crash(&mut inner);
        let main = &inner.projects[0].orchestrator;
        assert_eq!((main.cuts, main.run.clone()), (1, Run::Busy));
        assert_eq!(told(&inner).len(), 1, "told once");
        // Its answer came: its run ended.
        folder.conversation(
            "c.jsonl",
            &[
                message("user", "go", "go"),
                message("assistant", "stop", "Done"),
            ],
        );
        after_crash(&mut inner);
        let main = &inner.projects[0].orchestrator;
        assert_eq!((main.cuts, main.run.clone()), (0, Run::Idle));
        assert!(told(&inner).is_empty(), "going on is told no more");
    }

    #[test]
    fn a_run_stopped_before_the_crash_is_told_as_stopped() {
        let folder = Folder::new("stopped");
        let file = folder.conversation(
            "c.jsonl",
            &[delivery_entry("d1"), message("assistant", "aborted", "")],
        );
        let mut thread = busy("t1", "Docs", Some(file.clone()));
        thread.stop = Some(Stopper::Person);
        thread.inputs.push(Input::Words {
            from: From::Main,
            words: "write".into(),
        });
        let unasked = busy("t2", "Other", Some(file));
        let mut inner = inner_with(
            Member::new("m", "/w", "local", "Shop", 1),
            vec![thread, unasked],
        );
        after_crash(&mut inner);
        let all = told(&inner);
        assert!(all[0].2.ends_with(USER_STOPPED), "{all:?}");
        assert_eq!(
            all[1],
            ("t2".into(), Kind::Task, GO_ON.into()),
            "nobody stopped it: it goes on"
        );
    }

    fn kinds(told: &[(Kind, String, Option<Outcome>, bool)]) -> Vec<(Kind, bool)> {
        told.iter().map(|one| (one.0, one.3)).collect()
    }

    #[test]
    fn each_end_tells_the_orchestrator_as_the_contract_says() {
        let answered = End::Answered(Some("All done".into()));
        // Only the orchestrator's task: a report.
        let told = told_of("Docs", &heard(true, &[]), &answered);
        assert_eq!(kinds(&told), [(Kind::Report, true)]);
        assert_eq!(told[0].1, "Thread \"Docs\" reported:\nAll done");
        // Only others: heard, then the report.
        let told = told_of("Docs", &heard(false, &["A person wrote"]), &answered);
        assert_eq!(kinds(&told), [(Kind::Heard, false), (Kind::Report, true)]);
        assert!(told[0].1.contains("ran without you asking"));
        // Both: heard as a note that starts no turn, then the report.
        let told = told_of("Docs", &heard(true, &["A person wrote"]), &answered);
        assert_eq!(kinds(&told), [(Kind::Heard, false), (Kind::Report, true)]);
        assert!(
            told[0]
                .1
                .starts_with("Said in thread \"Docs\" while it worked")
        );
        // The orchestrator's stop: nothing; a person's: a report.
        let told = told_of(
            "Docs",
            &heard(true, &[]),
            &End::Stopped { by_person: false },
        );
        assert!(told.is_empty());
        let told = told_of("Docs", &heard(true, &[]), &End::Stopped { by_person: true });
        assert_eq!(told[0].2, Some(Outcome::Stopped));
        assert_eq!(
            told[0].1,
            "Thread \"Docs\" reported:\nA person stopped this thread."
        );
        let told = told_of(
            "Docs",
            &heard(false, &[]),
            &End::Stopped { by_person: true },
        );
        assert_eq!(kinds(&told), [(Kind::Heard, false), (Kind::Report, true)]);
        assert!(
            told[0]
                .1
                .contains("A person stopped it before it answered.")
        );
        let failed = End::Failed {
            reason: "error".into(),
            detail: Some("boom".into()),
        };
        let told = told_of("Docs", &heard(true, &[]), &failed);
        assert_eq!(told[0].1, "Thread \"Docs\" reported:\nFailed: error. boom");
        assert_eq!(told[0].2, Some(Outcome::Failed));
    }

    #[test]
    fn an_orchestrators_run_a_crash_ended_leaves_its_worktree() {
        let folder = Folder::new("main-worktree");
        let file = folder.conversation(
            "c.jsonl",
            &[
                message("user", "", "fix it"),
                message("assistant", "stop", "Fixed"),
            ],
        );
        let mut main = busy("m", "Shop", Some(file));
        main.worktree = Some("/w/fix".into());
        let mut inner = inner_with(main, Vec::new());
        after_crash(&mut inner);
        let main = &inner.projects[0].orchestrator;
        assert_eq!(main.run, Run::Idle);
        assert_eq!(main.worktree, None, "its next run starts in its own folder");
    }

    #[test]
    fn a_stop_saved_before_the_crash_ends_the_run_though_its_conversation_doesnt_show_it() {
        let folder = Folder::new("stop-unseen");
        let going = folder.conversation(
            "going.jsonl",
            &[
                delivery_entry("d1"),
                message("assistant", "toolUse", "Reading"),
            ],
        );
        let mut thread = busy("t1", "Docs", Some(going));
        thread.stop = Some(Stopper::Person);
        thread.inputs.push(Input::Words {
            from: From::Main,
            words: "write".into(),
        });
        // Stopped by the orchestrator before its agent wrote anything.
        let mut unwritten = busy("t2", "Other", None);
        unwritten.stop = Some(Stopper::Orchestrator);
        unwritten.inputs.push(Input::Words {
            from: From::Main,
            words: "begin".into(),
        });
        let mut inner = inner_with(
            Member::new("m", "/w", "local", "Shop", 1),
            vec![thread, unwritten],
        );
        after_crash(&mut inner);
        let all = told(&inner);
        assert_eq!(
            all.len(),
            1,
            "nothing goes on, nothing is given again: {all:?}"
        );
        assert!(all[0].2.ends_with(USER_STOPPED), "{all:?}");
        for thread in &inner.projects[0].threads {
            assert_eq!(thread.run, Run::Idle, "{}", thread.name);
            assert!(thread.inputs.is_empty(), "{}", thread.name);
        }
    }

    #[test]
    fn a_persons_words_read_after_the_answer_make_a_run_of_their_own_after_a_crash() {
        let folder = Folder::new("answered-then-words");
        let file = folder.conversation(
            "c.jsonl",
            &[
                delivery_entry("d1"),
                message("assistant", "stop", "Wrote it"),
                message("user", "", "also the readme"),
            ],
        );
        let mut thread = busy("t1", "Docs", Some(file));
        thread.inputs.push(Input::Words {
            from: From::Main,
            words: "write".into(),
        });
        let words = Input::Words {
            from: From::Person("ana".into()),
            words: "also the readme".into(),
        };
        thread.later.push(words.clone());
        let mut inner = inner_with(Member::new("m", "/w", "local", "Shop", 1), vec![thread]);
        after_crash(&mut inner);
        let all = told(&inner);
        assert_eq!(
            all,
            [
                (
                    "m".into(),
                    Kind::Report,
                    "Thread \"Docs\" reported:\nWrote it".into()
                ),
                ("t1".into(), Kind::Task, GO_ON.into()),
            ]
        );
        let thread = &inner.projects[0].threads[0];
        assert_eq!(
            thread.inputs,
            [words],
            "the words make the run that goes on"
        );
        assert_eq!(thread.run, Run::Busy);
    }

    #[test]
    fn a_conversation_that_cant_be_read_is_not_taken_for_none() {
        let folder = Folder::new("unreadable");
        let file = folder.0.join("c.jsonl");
        std::fs::create_dir_all(&file).unwrap();
        let file = file.display().to_string();
        assert_eq!(cut_in(Some(&file)), Cut::Going { entries: 0 });
        let mut thread = busy("t1", "Docs", Some(file));
        thread.inputs.push(Input::Words {
            from: From::Main,
            words: "write".into(),
        });
        let mut inner = inner_with(Member::new("m", "/w", "local", "Shop", 1), vec![thread]);
        after_crash(&mut inner);
        assert_eq!(
            told(&inner),
            [("t1".into(), Kind::Task, GO_ON.into())],
            "told to go on, not given its task again"
        );
    }
}
