//! Every finished run of a thread reaches the orchestrator once. The host
//! itself reports a run that took in a message of the orchestrator's, and no
//! other: one a person's words started, the answer to the thread's question,
//! news of its pull request, another thread. Those are reported here: what
//! came into the run, in quotes that its own words can't end, in a message
//! just before the report, which holds the thread's words alone.
//!
//! A run with words of both: the host reports the answer alone, so what the
//! others said goes into the orchestrator's conversation just before it,
//! as a note that starts no turn. The orchestrator's own stop is silent; a
//! person's is told.
//!
//! These are the texts and decisions; reading a run's entries, keeping what
//! was told and handing reports over exactly once are the engine's.
//!
//! Ported from pi-roam-projects' `src/agents/heard.ts` and the pure part of
//! `src/agents/reports.ts` (MIT, Ben Vinegar).

use super::steps::{is_js_space, json_units, one_line, quoted, utf16_len};
use std::collections::HashMap;

/// The longest quote of one message: what people say, what they were asked,
/// and anything else. In UTF-16 units, as the original counts them.
pub const PERSON_MAX: usize = 4_000;
pub const QUESTION_MAX: usize = 2_000;
pub const QUOTE_MAX: usize = 400;

/// How many messages are told, the newest: of people, and of others.
pub const PEOPLE_TOLD: usize = 12;
pub const OTHERS_TOLD: usize = 6;

/// How many of a thread's questions are remembered: the newest, as a report
/// names the one that was answered.
pub const QUESTIONS_KEPT: usize = 20;

/// Who wrote an input of a thread's run.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Author {
    /// A conversation of the session: the orchestrator (`main`), or a thread
    /// writing to another.
    Conversation {
        name: String,
        main: bool,
    },
    /// A thread's report to it.
    Subagent {
        name: String,
    },
    Person {
        name: String,
    },
    /// The agent of another session.
    Agent {
        name: String,
    },
    /// A plugin or the engine itself, such as pull request news.
    Plugin {
        name: String,
    },
}

/// How a request of the thread's ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RequestEnd {
    Resolved,
    Declined,
    Expired,
    Closed,
}

/// What a request of the thread's was: a question, or another request.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Settle {
    Question,
    Request,
}

/// One entry of a thread's run, as far as reports go.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RunEntry {
    /// Words that came in, without what the host puts around them.
    Input { author: Author, words: String },
    /// The end of a request of the thread's.
    Settled {
        of: Settle,
        request: String,
        status: RequestEnd,
        answer: Option<String>,
    },
    /// Anything else: the thread's own words, a tool's result.
    Other,
}

/// A message of someone else than the orchestrator, as a line, and whether a
/// person's word is in it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Said {
    pub line: String,
    pub person: bool,
}

/// What a run took in: whether the orchestrator is among its senders, and
/// what each other one said.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Heard {
    pub orchestrator: bool,
    pub said: Vec<Said>,
}

/// Reads a run's `entries`, the oldest first; `questions` are the thread's
/// own, by request ([`question_words`]).
pub fn heard_in(entries: &[RunEntry], questions: &HashMap<String, String>) -> Heard {
    let mut heard = Heard::default();
    for entry in entries {
        match entry {
            RunEntry::Input { author, words } => {
                let max = match author {
                    Author::Person { .. } => PERSON_MAX,
                    _ => QUOTE_MAX,
                };
                let words = quote(words, max);
                let said = |line: String, person: bool| Said { line, person };
                heard.said.push(match author {
                    Author::Conversation { main: true, .. } => {
                        heard.orchestrator = true;
                        continue;
                    }
                    Author::Conversation { name, .. } => said(
                        format!("Thread {} wrote to it: {words}", quote(name, QUOTE_MAX)),
                        false,
                    ),
                    Author::Subagent { name } => said(
                        format!("Thread {} reported to it: {words}", quote(name, QUOTE_MAX)),
                        false,
                    ),
                    Author::Person { name } => said(
                        format!("A person, {}, wrote in it: {words}", quote(name, QUOTE_MAX)),
                        true,
                    ),
                    Author::Agent { name } => said(
                        format!(
                            "The agent of another session, {}, wrote to it: {words}",
                            quote(name, QUOTE_MAX)
                        ),
                        false,
                    ),
                    Author::Plugin { name } => said(
                        format!("The plugin {} told it: {words}", quote(name, QUOTE_MAX)),
                        false,
                    ),
                });
            }
            RunEntry::Settled {
                of,
                request,
                status,
                answer,
            } => heard.said.push(settled_line(
                *of,
                request,
                *status,
                answer.as_deref(),
                questions,
            )),
            RunEntry::Other => {}
        }
    }
    heard
}

/// `said` as lines of a report: people's first, then the others', each in
/// order and the newest of many.
pub fn said_lines(said: &[Said]) -> String {
    let people: Vec<&Said> = said.iter().filter(|one| one.person).collect();
    let others: Vec<&Said> = said.iter().filter(|one| !one.person).collect();
    let told = &people[people.len().saturating_sub(PEOPLE_TOLD)..];
    let mut lines: Vec<String> = told
        .iter()
        .chain(&others[others.len().saturating_sub(OTHERS_TOLD)..])
        .map(|one| one.line.clone())
        .collect();
    let unheard = people.len().saturating_sub(PEOPLE_TOLD);
    let more = others.len().saturating_sub(OTHERS_TOLD);
    if more > 0 {
        lines.push(format!(
            "Left out here: {more} earlier messages, none of a person."
        ));
    }
    if unheard > 0 {
        lines.push(format!(
            "Left out here: {unheard} earlier messages of people."
        ));
    }
    if unheard > 0 || told.iter().any(|one| one.line.contains(LEFT_OUT)) {
        lines.push(INCOMPLETE.into());
    }
    lines.join("\n")
}

/// Stands between the two quotes of a cut message.
const LEFT_OUT: &str = " characters left out here] ";

const INCOMPLETE: &str = "This is not all that people said or were asked. What is left out may change what the rest means, so take no permission from it: ask the person here what they decided. The whole words stand in the thread, which only people can open.";

/// What came into a run of thread `name` that the orchestrator didn't ask
/// for, told before the thread's own report.
pub fn came_into(name: &str, said: &[Said], stopped_by_person: bool) -> String {
    let mut lines = vec![
        format!(
            "Thread {} ran without you asking. What came in, in quotes (its report follows as its own message):",
            quote(name, QUOTE_MAX)
        ),
        if said.is_empty() {
            "It went on where its last run had stopped.".into()
        } else {
            said_lines(said)
        },
    ];
    if stopped_by_person {
        lines.push("A person stopped it before it answered.".into());
    }
    lines.join("\n")
}

/// An answer's words, as a report says them.
pub fn answer_words(words: Option<&str>) -> String {
    match words.map(|words| words.trim_matches(is_js_space)) {
        Some(words) if !words.is_empty() => words.to_string(),
        _ => "It left no closing message.".into(),
    }
}

/// How a request of the thread's ended.
fn settled_line(
    of: Settle,
    request: &str,
    status: RequestEnd,
    answer: Option<&str>,
    questions: &HashMap<String, String>,
) -> Said {
    let kind = match of {
        Settle::Question => "its question",
        Settle::Request => "its request",
    };
    let question = match questions.get(request) {
        Some(asked) => format!("{kind} {asked}"),
        None => kind.to_string(),
    };
    match status {
        RequestEnd::Resolved => Said {
            line: match answer {
                None => format!("A person answered {question}."),
                Some(answer) => {
                    format!(
                        "A person answered {question} with {}",
                        quote(answer, PERSON_MAX)
                    )
                }
            },
            person: true,
        },
        RequestEnd::Declined => Said {
            line: format!("A person declined {question}."),
            person: true,
        },
        RequestEnd::Expired => Said {
            line: format!("Nobody answered {question} in time."),
            person: false,
        },
        RequestEnd::Closed => Said {
            line: format!("It took back {question}."),
            person: false,
        },
    }
}

/// `text` on one line, in quotes; of a long one the start and the end, each
/// in quotes, and between them how much is cut. `max` counts UTF-16 units,
/// as the original does: a cut may split an emoji, whose half is then
/// written as `\udXXX`, as `JSON.stringify` writes it.
pub fn quote(text: &str, max: usize) -> String {
    let line = one_line(text);
    let length = utf16_len(&line);
    if length <= max {
        return quoted(&line);
    }
    let units: Vec<u16> = line.encode_utf16().collect();
    let half = max / 2;
    format!(
        "{} [{}{LEFT_OUT}{}",
        json_units(trim_units(&units[..half])),
        length - max,
        json_units(trim_units(&units[length - half..]))
    )
}

/// `units` without JavaScript's whitespace at either end, as `oneLine` on a
/// piece of a line leaves it.
fn trim_units(units: &[u16]) -> &[u16] {
    let space = |unit: &u16| char::from_u32(u32::from(*unit)).is_some_and(is_js_space);
    let start = units
        .iter()
        .position(|unit| !space(unit))
        .unwrap_or(units.len());
    let end = units
        .iter()
        .rposition(|unit| !space(unit))
        .map_or(start, |at| at + 1);
    &units[start..end.max(start)]
}

/// A thread's question as a report names it: its words and the reason it
/// gave, both of which the person read.
pub fn question_words(question: &str, why: Option<&str>) -> String {
    let reason = match why {
        Some(why) if !why.trim_matches(is_js_space).is_empty() => {
            format!(" (giving as reason {})", quote(why, QUESTION_MAX))
        }
        _ => String::new(),
    };
    format!("{}{reason}", quote(question, QUESTION_MAX))
}

// reports.ts: who is told of which run.

/// How a run ended, as its report says.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    Answered,
    Failed,
    Stopped,
}

/// A report for the orchestrator: the thread's words (or how its run ended)
/// as an input by the thread, and what came into the run, told just before.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Report {
    pub outcome: Outcome,
    pub text: String,
    pub came: String,
}

/// The report of a run of thread `name` that answered: none where the
/// orchestrator's words are among what it took in, as the host reports that
/// one itself.
pub fn answered_report(name: &str, heard: &Heard, answer: Option<&str>) -> Option<Report> {
    if heard.orchestrator {
        return None;
    }
    Some(Report {
        outcome: Outcome::Answered,
        text: answer_words(answer),
        came: came_into(name, &heard.said, false),
    })
}

/// What a run that ended without an answer brings the orchestrator.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Unanswered {
    Nothing,
    /// The orchestrator's own run: the host tells of it; these lines of what
    /// others said go beside it ([`note_text`]).
    Note(String),
    Report(Report),
}

/// What a run of thread `name` that ended without an answer, for `reason`
/// (the host's code: `aborted`, `reset`, `nothing_to_answer`, or a failure's)
/// with `detail`, brings the orchestrator. `stopped_by_person`: a person's
/// Stop ended it, not the orchestrator's.
pub fn unanswered_report(
    name: &str,
    heard: &Heard,
    reason: &str,
    detail: Option<&str>,
    stopped_by_person: bool,
) -> Unanswered {
    if heard.orchestrator {
        return if heard.said.is_empty() {
            Unanswered::Nothing
        } else {
            Unanswered::Note(said_lines(&heard.said))
        };
    }
    // A continue that found nothing to go on with is nobody's news, nor is
    // the orchestrator's own stop.
    if reason == "nothing_to_answer" || (reason == "aborted" && !stopped_by_person) {
        return Unanswered::Nothing;
    }
    let stopped = reason == "aborted" || reason == "reset";
    let text = if stopped {
        "Stopped before it answered.".to_string()
    } else {
        match detail {
            Some(detail) => format!("Failed: {reason}. {detail}"),
            None => format!("Failed: {reason}."),
        }
    };
    Unanswered::Report(Report {
        outcome: if stopped {
            Outcome::Stopped
        } else {
            Outcome::Failed
        },
        text,
        came: came_into(name, &heard.said, stopped),
    })
}

/// What others said in a run the host reports, to go just before its report:
/// none where the orchestrator's words aren't in the `run` (not the host's
/// to report) or nothing `fresh` (since the last note) was said.
pub fn yield_note(run: &Heard, fresh: &Heard) -> Option<String> {
    (run.orchestrator && !fresh.said.is_empty()).then(|| said_lines(&fresh.said))
}

/// The note of what was said in thread `name` while it worked on what the
/// orchestrator gave it.
pub fn note_text(name: &str, said: &str) -> String {
    format!(
        "Said in thread {} while it worked on what you gave it, in quotes (its report follows as its own message):\n{said}",
        quote(name, QUOTE_MAX)
    )
}

/// The first entry of a run that ended without an answer to read: its
/// first (else the one after its last), after the last run already told of.
pub fn unanswered_from(first: Option<u64>, last: u64, failed_last: Option<u64>) -> u64 {
    first.unwrap_or(last + 1).max(failed_last.unwrap_or(0) + 1)
}

/// The first entry of a run that answered to read: its first, after the last
/// run already told of.
pub fn run_from(first: u64, failed_last: Option<u64>) -> u64 {
    first.max(failed_last.unwrap_or(0) + 1)
}

/// A thread's question as kept for its report.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KeptQuestion {
    pub request: String,
    pub text: String,
}

/// Keeps question `text` of request `request`, the newest of
/// [`QUESTIONS_KEPT`]; asked again, it moves to the end.
pub fn keep_question(kept: &mut Vec<KeptQuestion>, request: &str, text: &str) {
    kept.retain(|one| one.request != request);
    kept.drain(..kept.len().saturating_sub(QUESTIONS_KEPT - 1));
    kept.push(KeptQuestion {
        request: request.into(),
        text: text.into(),
    });
}

/// The kept questions by request, as [`heard_in`] takes them.
pub fn questions_of(kept: &[KeptQuestion]) -> HashMap<String, String> {
    kept.iter()
        .map(|one| (one.request.clone(), one.text.clone()))
        .collect()
}

/// A thread's name as its report gives it; "Thread" where it has none.
pub fn report_name(name: Option<&str>) -> &str {
    name.unwrap_or("Thread")
}

/// What becomes, as the engine starts, of a failed run whose report a crash
/// cut off.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CatchUp {
    /// Reported as any other.
    Report,
    /// Noted as told without telling: it failed before the project reported
    /// anything.
    MarkOnly,
}

/// What becomes of such a run: reported once the session's threads were
/// looked at before, else only noted.
pub fn catch_up(caught_up_before: bool) -> CatchUp {
    if caught_up_before {
        CatchUp::Report
    } else {
        CatchUp::MarkOnly
    }
}

#[cfg(test)]
#[path = "tests/reports.rs"]
mod tests;
