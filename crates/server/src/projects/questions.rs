//! Questions an agent asks with `project_ask` (`docs/projects.md`,
//! "Questions"), as the original's: the call answers at once with the
//! question's id and the agent ends its turn; the question is saved with the
//! project until a person answers or declines it with `project_answer`, and
//! the answer reaches the agent as a delivery of kind `answer`, which starts
//! a run or joins the one going on and counts as come into it. The first
//! answer counts.
//!
//! The facts are those Pi Roam gives, in words of ours: the call's result is
//! `{"request":"<id>","status":"open"}`, and the answer
//! `Your question is settled: {"request":"<id>","status":"resolved","answer":{"text":"…"}}`,
//! or `"status":"declined"` without an answer.

use std::sync::Arc;

use gentle_core::projects::prompt::CHANGE_MY_COPY;
use gentle_core::projects::reports::{RequestEnd, keep_question, question_words};
use gentle_core::projects::steps::json_string;
use pi_rpc::UiAnswer;
use pi_rpc::remote::relay::projects::QuestionView;
use serde_json::Value;

use super::calls::NOT_OURS;
use super::runs::{self, queue_from};
use super::store::{Asked, Input, Kind, Saved};
use super::{Projects, engine, now};
use crate::host::Server;

/// The longest question and answer, in characters.
pub const QUESTION_MAX: usize = 4_000;
/// The longest choice, and the longest reason.
pub const CHOICE_MAX: usize = 400;
/// How many choices a question has, when it has them.
pub const CHOICES: std::ops::RangeInclusive<usize> = 2..=10;

/// What the agent reads when a question is answered a second time.
pub const SETTLED: &str = "projects: that question was answered already";

/// `text`, when it has 1 to `max` characters.
fn bounded(text: Option<&str>, field: &str, max: usize) -> Result<Option<String>, String> {
    match text {
        None => Ok(None),
        Some(text) if !text.is_empty() && text.chars().count() <= max => Ok(Some(text.into())),
        Some(_) => Err(format!("projects: `{field}` holds 1 to {max} characters")),
    }
}

/// `project_ask` of session `session`: its result, the question's id.
pub fn ask(server: &Arc<Server>, session: &str, input: &Value) -> Result<String, String> {
    let question = bounded(input["question"].as_str(), "question", QUESTION_MAX)?
        .ok_or("projects: `question` holds 1 to 4000 characters")?;
    let choices = match &input["choices"] {
        Value::Null => Vec::new(),
        Value::Array(all) if CHOICES.contains(&all.len()) => all
            .iter()
            .map(|one| bounded(one.as_str(), "choices", CHOICE_MAX)?.ok_or(String::new()))
            .collect::<Result<Vec<_>, _>>()
            .map_err(|_| {
                format!("projects: each of `choices` holds 1 to {CHOICE_MAX} characters")
            })?,
        _ => {
            return Err(format!(
                "projects: `choices` are {} to {} answers to pick from",
                CHOICES.start(),
                CHOICES.end()
            ));
        }
    };
    let why = bounded(input["why"].as_str(), "why", CHOICE_MAX)?;
    let id = format!("q-{}", crate::saved::new_id());
    let asked = Asked {
        id: id.clone(),
        session: session.into(),
        question,
        choices,
        why,
        at: now(),
    };
    let project = keep(&server.projects, asked)?;
    engine::changed(server, &project);
    Ok(format!(
        "{{\"request\":{},\"status\":\"open\"}}",
        json_string(&id)
    ))
}

/// Saves `asked` with its project and only then lets it be shown: its
/// project's id.
fn keep(projects: &Projects, asked: Asked) -> Result<String, String> {
    let (id, session) = (asked.id.clone(), asked.session.clone());
    let project = {
        let mut inner = projects.inner.lock().unwrap();
        let at = inner.of(&session).ok_or(NOT_OURS)?;
        let words = question_words(&asked.question, asked.why.as_deref());
        let project = &mut inner.projects[at];
        project.questions.push(asked);
        let member = project.member_mut(&session).expect("a member");
        keep_question(&mut member.questions, &id, &words);
        inner.unsaved.insert(id.clone());
        inner.touch(at, true).0
    };
    projects.persist(&project);
    projects.inner.lock().unwrap().unsaved.remove(&id);
    Ok(project)
}

/// The questions member `session` of `project` asked that are still open,
/// as the panel shows them: without a `method`, with their choices and why.
pub fn open_of(project: &Saved, session: &str) -> Vec<QuestionView> {
    project
        .questions
        .iter()
        .filter(|one| one.session == session)
        .map(|one| QuestionView {
            dialog: one.id.clone(),
            text: one.question.clone(),
            method: None,
            message: None,
            options: one.choices.clone(),
            why: one.why.clone(),
        })
        .collect()
}

/// What the agent reads of an answer: the original's words.
pub fn answer_text(id: &str, answer: Option<&str>) -> String {
    let id = json_string(id);
    match answer {
        Some(text) => format!(
            "Your question is settled: {{\"request\":{id},\"status\":\"resolved\",\"answer\":{{\"text\":{}}}}}",
            json_string(text)
        ),
        None => {
            format!("Your question is settled: {{\"request\":{id},\"status\":\"declined\"}}")
        }
    }
}

/// A person's answer to question `dialog` of member `session` of project
/// `project`: none when it is no question of `project_ask`'s (a dialog).
pub fn answer(
    server: &Arc<Server>,
    project: &str,
    session: &str,
    dialog: &str,
    answer: &UiAnswer,
) -> Option<Result<(), String>> {
    let words = match answer {
        UiAnswer::Value(text) => Some(text.clone()),
        UiAnswer::Confirmed(yes) => Some(if *yes { "yes" } else { "no" }.to_string()),
        UiAnswer::Cancelled => None,
    };
    let (id, to) = {
        let mut inner = server.projects.inner.lock().unwrap();
        let at = inner.project(project)?;
        let Some(found) = inner.projects[at]
            .questions
            .iter()
            .position(|one| one.id == dialog && one.session == session)
        else {
            return inner
                .settled
                .contains(dialog)
                .then(|| Err(SETTLED.to_string()));
        };
        if let Some(text) = &words
            && (text.is_empty() || text.chars().count() > QUESTION_MAX)
        {
            return Some(Err(format!(
                "projects: an answer holds 1 to {QUESTION_MAX} characters"
            )));
        }
        let asked = inner.projects[at].questions.remove(found);
        inner.settled.insert(asked.id.clone());
        let thread = inner.is_thread(session);
        // The person let the orchestrator change their own copy: only by
        // picking that choice, which the engine alone can see them do.
        if !thread
            && words.as_deref() == Some(CHANGE_MY_COPY)
            && asked.choices.iter().any(|one| one == CHANGE_MY_COPY)
        {
            inner.live.entry(session.into()).or_default().own_copy = true;
        }
        if thread {
            // Read after the run under way, when one goes on.
            let member = inner.projects[at].member_mut(session).expect("a member");
            member.came_in(Input::Settled {
                request: asked.id.clone(),
                end: if words.is_some() {
                    RequestEnd::Resolved
                } else {
                    RequestEnd::Declined
                },
                answer: words.clone(),
            });
        }
        let text = answer_text(&asked.id, words.as_deref());
        queue_from(
            &mut inner,
            at,
            session,
            "person",
            None,
            (Kind::Answer, text, None, true),
        );
        (inner.touch(at, true).0, session.to_string())
    };
    server.projects.persist(&id);
    engine::changed(server, &id);
    runs::send(server, &to, false);
    Some(Ok(()))
}

#[cfg(test)]
mod tests {
    use super::super::store::Member;
    use super::*;

    /// A/B case G3: the server was killed between showing a question and
    /// saving it, so the question was gone and the person had seen it.
    #[test]
    fn a_question_is_shown_only_once_it_is_saved() {
        let state = std::env::temp_dir().join(format!("gss-ask-{}", crate::saved::new_id()));
        std::fs::create_dir_all(&state).unwrap();
        let projects = Arc::new(Projects::load(&state));
        let saved = Saved {
            id: "p1".into(),
            name: "Shop".into(),
            created: 1,
            revision: 1,
            record: Default::default(),
            orchestrator: Member::new("main", "/w", "local", "Shop", 1),
            threads: vec![Member::new("t1", "/w", "local", "Five", 2)],
            deliveries: Vec::new(),
            added: Default::default(),
            questions: Vec::new(),
        };
        projects.inner.lock().unwrap().projects.push(saved);
        let shown = |projects: &Projects| {
            let inner = projects.inner.lock().unwrap();
            engine::questions_of(&inner, &inner.projects[0], "t1").len()
        };
        // The write is held: nothing reaches the file yet.
        let held = projects.written.lock().unwrap();
        let asking = {
            let projects = projects.clone();
            std::thread::spawn(move || {
                keep(
                    &projects,
                    Asked {
                        id: "q-1".into(),
                        session: "t1".into(),
                        question: "Still there?".into(),
                        choices: Vec::new(),
                        why: None,
                        at: 3,
                    },
                )
            })
        };
        while projects.inner.lock().unwrap().projects[0]
            .questions
            .is_empty()
        {
            std::thread::yield_now();
        }
        assert_eq!(shown(&projects), 0, "not in the file yet");
        drop(held);
        assert_eq!(asking.join().unwrap(), Ok("p1".to_string()));
        assert_eq!(shown(&projects), 1);
        let again = Projects::load(&state);
        assert_eq!(shown(&again), 1, "a start after a kill has it");
        let _ = std::fs::remove_dir_all(&state);
    }
}
