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

use gentle_core::projects::reports::{RequestEnd, keep_question, question_words};
use gentle_core::projects::steps::json_string;
use pi_rpc::UiAnswer;
use pi_rpc::remote::relay::projects::QuestionView;
use serde_json::Value;

use super::calls::NOT_OURS;
use super::runs::{self, queue_from};
use super::store::{Asked, Input, Kind, Saved};
use super::{engine, now};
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
    let project = {
        let mut inner = server.projects.inner.lock().unwrap();
        let at = inner.of(session).ok_or(NOT_OURS)?;
        let words = question_words(&question, why.as_deref());
        let project = &mut inner.projects[at];
        project.questions.push(Asked {
            id: id.clone(),
            session: session.into(),
            question,
            choices,
            why,
            at: now(),
        });
        let member = project.member_mut(session).expect("a member");
        keep_question(&mut member.questions, &id, &words);
        inner.touch(at, true).0
    };
    server.projects.persist(&project);
    engine::changed(server, &project);
    Ok(format!(
        "{{\"request\":{},\"status\":\"open\"}}",
        json_string(&id)
    ))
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
