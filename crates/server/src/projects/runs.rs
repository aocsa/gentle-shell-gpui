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

/// What an agent is told: kind, text, outcome and whether it starts a turn.
pub type Told = (Kind, String, Option<Outcome>, bool);

/// Adds a delivery `told` from `from` for `to` to project `at`, last.
pub fn queue(inner: &mut Inner, at: usize, to: &str, from: &str, told: Told) {
    let (kind, text, outcome, turn) = told;
    inner.projects[at].deliveries.push(Delivery {
        id: delivery_id(),
        to: to.into(),
        kind,
        from: from.into(),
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
        live.question = None;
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
            reason: "error".into(),
            detail: Some(detail),
        },
        (end, _) => end,
    };
    let entries: Vec<_> = thread.inputs.iter().map(Input::entry).collect();
    let heard = heard_in(&entries, &questions_of(&thread.questions));
    let name = thread.name.clone();
    thread.inputs.clear();
    thread.stop = None;
    thread.last_activity = now();
    thread.run = match &end {
        End::Failed { reason, .. } => Run::Failed(reason.clone()),
        _ => Run::Idle,
    };
    if let End::Answered(Some(answer)) = &end {
        thread.answer = Some(answer.clone());
    }
    let told = told_of(&name, &heard, &end);
    for (kind, text, outcome, turn) in told {
        queue(inner, at, &main, &name, (kind, text, outcome, turn));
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
            End::Stopped { by_person: true } | End::Failed { .. } => {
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
        "agent_start"
            | "message_end"
            | "agent_settled"
            | "extension_ui_response"
            | "tool_execution_end"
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
            inner.live.entry(session.into()).or_default().error = None;
            let member = inner.projects[at].member_mut(session).expect("a member");
            member.run = Run::Busy;
            member.last_activity = now();
            save = Some(inner.touch(at, true));
        }
        "message_end" if event["message"]["role"] == "assistant" => {
            let message = &event["message"];
            if message["stopReason"] == "error" {
                let why = message["errorMessage"]
                    .as_str()
                    .unwrap_or("The provider returned an error")
                    .to_string();
                inner.live.entry(session.into()).or_default().error = Some(why);
            } else if let Some(text) = text_of(&message["content"]) {
                let member = inner.projects[at].member_mut(session).expect("a member");
                member.answer = Some(text);
            }
            let member = inner.projects[at].member_mut(session).expect("a member");
            member.last_activity = now();
        }
        "tool_execution_end" => {
            let member = inner.projects[at].member_mut(session).expect("a member");
            member.last_activity = now();
        }
        "extension_ui_response" => {
            // The agent took back its question itself.
            let live = inner.live.entry(session.into()).or_default();
            if live
                .question
                .as_ref()
                .is_some_and(|(dialog, _)| event["id"] == dialog.as_str())
            {
                let (dialog, _) = live.question.take().expect("a question");
                let member = inner.projects[at].member_mut(session).expect("a member");
                member.inputs.push(Input::Settled {
                    request: dialog,
                    end: RequestEnd::Closed,
                    answer: None,
                });
                save = Some(inner.touch(at, true));
            }
        }
        "agent_settled" => {
            let member = inner.projects[at].member(session).expect("a member");
            let was_running = member.run == Run::Busy;
            if !thread {
                let member = inner.projects[at].member_mut(session).expect("a member");
                member.run = Run::Idle;
                save = Some(inner.touch(at, true));
            } else if was_running || !member.inputs.is_empty() {
                let end = if event["aborted"] == true {
                    End::Stopped {
                        by_person: member.stop != Some(Stopper::Orchestrator),
                    }
                } else {
                    End::Answered(member.answer.clone())
                };
                end_run(&mut inner, at, session, end);
                save = Some(inner.touch(at, true));
                let main = inner.projects[at].orchestrator.session.clone();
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
    let (title, message) = match &request.method {
        UiMethod::Select { title, .. } | UiMethod::Input { title, .. } => (title, None),
        UiMethod::Confirm { title, message, .. } => (title, Some(message.as_str())),
        UiMethod::Editor { title, .. } => (title, None),
        _ => return,
    };
    let mut inner = engine.inner.lock().unwrap();
    let Some(at) = inner.of(session).filter(|_| inner.is_thread(session)) else {
        return;
    };
    let member = inner.projects[at].member_mut(session).expect("a member");
    let words = question_words(title, message.filter(|message| !message.is_empty()));
    keep_question(&mut member.questions, &request.id, &words);
    member.last_activity = now();
    inner.live.entry(session.into()).or_default().question =
        Some((request.id.clone(), title.clone()));
    inner.touch(at, true);
}

/// What a client wrote to `session`'s agent.
pub fn client_wrote(engine: &Projects, session: &str, command: &Value) {
    let mut inner = engine.inner.lock().unwrap();
    let Some(at) = inner.of(session).filter(|_| inner.is_thread(session)) else {
        return;
    };
    let member = inner.projects[at].member_mut(session).expect("a member");
    match command["type"].as_str() {
        Some("prompt" | "steer" | "follow_up") => {
            let Some(words) = command["message"].as_str() else {
                return;
            };
            if words.starts_with(PROJECT_DELIVER) {
                return;
            }
            member.inputs.push(Input::Words {
                from: From::Person(person()),
                words: words.into(),
            });
        }
        Some("abort") if member.run == Run::Busy && member.stop.is_none() => {
            member.stop = Some(Stopper::Person);
        }
        _ => return,
    }
    inner.touch(at, false);
}

/// A client answered `session`'s dialog `dialog` with `answer`; none: its
/// time passed unanswered.
pub fn answered(engine: &Projects, session: &str, dialog: &str, answer: Option<&UiAnswer>) {
    let mut inner = engine.inner.lock().unwrap();
    let Some(at) = inner.of(session).filter(|_| inner.is_thread(session)) else {
        return;
    };
    let live = inner.live.entry(session.into()).or_default();
    if live.question.as_ref().is_some_and(|(id, _)| id == dialog) {
        live.question = None;
    }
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
    member.last_activity = now();
    inner.touch(at, true);
}

/// Thread `session`'s agent stopped failing, for `why`: a run it had going,
/// or a task it had not begun, failed; what waited for it is dropped.
pub fn agent_ended(server: &Arc<Server>, session: &str, why: &str) {
    let (id, main) = {
        let mut inner = server.projects.inner.lock().unwrap();
        let Some(at) = inner.of(session).filter(|_| inner.is_thread(session)) else {
            return;
        };
        let member = inner.projects[at].member(session).expect("a member");
        if member.run != Run::Busy && member.inputs.is_empty() {
            return;
        }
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

/// Thread `session`, which could not start for `why`, failed: the
/// orchestrator is told.
pub fn failed_start(server: &Arc<Server>, session: &str, why: &str) {
    let (id, main) = {
        let mut inner = server.projects.inner.lock().unwrap();
        let Some(at) = inner.of(session) else {
            return;
        };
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

/// The ids of the deliveries in conversation `file`.
fn landed(file: &str, wanted: &[String]) -> HashSet<String> {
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
            .and_then(|member| member.model.clone());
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
    if started
        && let Some((provider, id)) = model.as_deref().and_then(|model| model.split_once('/'))
    {
        let _ = process.relay(json!({"type": "set_model", "provider": provider, "modelId": id}));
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
        assert!(told[0].1.ends_with("Stopped before it answered."));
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
}
