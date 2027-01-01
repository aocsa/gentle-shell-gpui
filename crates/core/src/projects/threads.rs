//! The threads list as data: a project's threads by what they need from the
//! person, the newest activity first, how long one at work has been quiet,
//! which was never heard of, the new-activity dot, and the questions that
//! wait on a person. Time is always a parameter ([`Clock`]).
//!
//! What a person reads of it comes out as values for the app to say in its
//! language: a [`Group`], [`Quiet`] and [`QuietFor`].
//!
//! Ported from pi-roam-projects' `src/shared/threads.ts`, `quiet.ts`,
//! `waiting.ts`, `use-quiet.ts` and `src/panel/seen.ts` (MIT, Ben Vinegar).

use super::model::ThreadStatus;
use super::model::{Keyed, Note, Output, Plan, ProjectFile, PullSeen, PullState, PullStateKind};
use super::steps::{js_trim, matches_words};
use std::collections::HashMap;

/// A thread's group, by what it needs from the person.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Group {
    /// Waiting on you: it has an open question.
    Needs,
    /// Ready for review: it says so, or has an open pull request of its own.
    Ready,
    /// Its last run ended in an error.
    Failed,
    /// It is running.
    Working,
    /// On hold: it waits for something that is neither you nor its own work.
    Waiting,
    Idle,
    /// Put away.
    Resolved,
}

/// The groups in the order the panel shows them.
pub const GROUPS: [Group; 7] = [
    Group::Needs,
    Group::Ready,
    Group::Failed,
    Group::Working,
    Group::Waiting,
    Group::Idle,
    Group::Resolved,
];

/// How a thread's last run stands.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Run {
    Idle,
    Busy,
    /// Ended in an error, with the host's code for it.
    Failed {
        reason: String,
    },
}

/// A thread as the host knows it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ThreadRow {
    pub conversation: String,
    pub name: String,
    pub run: Run,
    /// When it last did something; 0 while nothing was heard of it yet.
    pub last_activity_at: i64,
    /// The machine it works on; none: nowhere.
    pub machine: Option<String>,
}

/// From when on a thread at work is called quiet, and one that was never
/// heard of no longer starting.
pub const QUIET_MS: i64 = 10 * 60_000;
pub const UNHEARD_MS: i64 = 2 * 60_000;

/// What is known of the time: now, and when each thread nothing was heard of
/// yet was first seen. The default clock tells nothing quiet.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Clock {
    pub now: i64,
    pub seen: HashMap<String, i64>,
}

/// For how long a thread has been quiet.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Quiet {
    /// At work, and quiet for this many minutes.
    Minutes(i64),
    /// Never heard of, long after it began: "No news since it started".
    Unheard,
}

/// A pull request as a thread shows it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ThreadPull {
    pub url: String,
    pub number: String,
    pub is: Option<PullState>,
}

/// One thread as the panel lists it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Thread {
    pub conversation: String,
    pub name: String,
    pub group: Group,
    /// What it waits for, else its own note.
    pub line: Option<String>,
    /// Its steps, when it gave any.
    pub plan: Option<Plan>,
    /// The host's code of a failed run.
    pub reason: Option<String>,
    pub at: i64,
    pub quiet: Option<Quiet>,
    /// The machine it works on; none: nowhere.
    pub machine: Option<String>,
    /// What it made, the newest first.
    pub files: Vec<ProjectFile>,
    pub pulls: Vec<ThreadPull>,
}

/// What the list is made of.
#[derive(Clone, Debug, Default)]
pub struct ThreadSource {
    pub open: Vec<ThreadRow>,
    pub archived: Vec<ThreadRow>,
    pub notes: Keyed<Note>,
    pub plans: Keyed<Plan>,
    pub outputs: Keyed<Output>,
    pub pulls: Keyed<PullSeen>,
    /// The question each conversation waits on a person for.
    pub questions: HashMap<String, String>,
    /// The time quiet threads are told by.
    pub clock: Clock,
}

/// Every group, in the panel's order, with its threads.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ThreadGroups(Vec<(Group, Vec<Thread>)>);

impl ThreadGroups {
    /// The threads of `group`.
    pub fn get(&self, group: Group) -> &[Thread] {
        self.0
            .iter()
            .find(|(one, _)| *one == group)
            .map_or(&[], |(_, threads)| threads)
    }

    pub fn iter(&self) -> impl Iterator<Item = &(Group, Vec<Thread>)> {
        self.0.iter()
    }
}

/// Every thread by group, the newest activity first; only those matching
/// `query` when it says something.
pub fn thread_groups(source: &ThreadSource, query: &str) -> ThreadGroups {
    let mut threads: Vec<Thread> = source
        .open
        .iter()
        .map(|row| thread_of(row, source, false))
        .chain(
            source
                .archived
                .iter()
                .map(|row| thread_of(row, source, true)),
        )
        .filter(|thread| js_trim(query).is_empty() || matches_words(&searched(thread), query))
        .collect();
    threads.sort_by_key(|thread| std::cmp::Reverse(thread.at));
    ThreadGroups(
        GROUPS
            .iter()
            .map(|group| {
                let those = threads
                    .iter()
                    .filter(|thread| thread.group == *group)
                    .cloned()
                    .collect();
                (*group, those)
            })
            .collect(),
    )
}

/// What a search looks in: the name, the line, the pull requests' numbers
/// and titles.
fn searched(thread: &Thread) -> String {
    let pulls: Vec<String> = thread
        .pulls
        .iter()
        .map(|pull| {
            let title = pull.is.as_ref().map_or("", |is| is.title.as_str());
            format!("#{} {title}", pull.number)
        })
        .collect();
    format!(
        "{} {} {}",
        thread.name,
        thread.line.as_deref().unwrap_or(""),
        pulls.join(" ")
    )
}

/// One thread, resolved or not; none where the session has no such thread.
pub fn thread_in(source: &ThreadSource, conversation: &str) -> Option<Thread> {
    let is = |row: &&ThreadRow| row.conversation == conversation;
    match source.open.iter().find(is) {
        Some(open) => Some(thread_of(open, source, false)),
        None => source
            .archived
            .iter()
            .find(is)
            .map(|row| thread_of(row, source, true)),
    }
}

/// A pull request's number: the last piece of its address.
pub fn pull_number(url: &str) -> &str {
    url.rsplit('/').next().unwrap_or("")
}

fn thread_of(row: &ThreadRow, source: &ThreadSource, archived: bool) -> Thread {
    let question = source.questions.get(&row.conversation);
    let output = source.outputs.get(&row.conversation);
    let own: Vec<ThreadPull> = output
        .map(|output| output.pulls.as_slice())
        .unwrap_or_default()
        .iter()
        .map(|url| ThreadPull {
            url: url.clone(),
            number: pull_number(url).to_string(),
            is: source.pulls.get(url).map(|seen| seen.is.clone()),
        })
        .collect();
    let group = if archived {
        Group::Resolved
    } else if question.is_some() {
        Group::Needs
    } else {
        rest_group(
            row,
            output.and_then(|output| output.status),
            &own,
            &source.clock,
        )
    };
    let unheard = group == Group::Idle && is_unheard(row, &source.clock);
    let quiet = if unheard {
        Some(Quiet::Unheard)
    } else if group == Group::Working {
        quiet_minutes(row, &source.clock).map(Quiet::Minutes)
    } else {
        None
    };
    let line = (!archived)
        .then_some(question)
        .flatten()
        .cloned()
        .or_else(|| {
            source
                .notes
                .get(&row.conversation)
                .map(|note| note.line.clone())
        });
    Thread {
        files: output
            .map(|output| output.files.iter().rev().cloned().collect())
            .unwrap_or_default(),
        pulls: own.into_iter().rev().collect(),
        conversation: row.conversation.clone(),
        name: row.name.clone(),
        group,
        quiet,
        line,
        plan: source.plans.get(&row.conversation).cloned(),
        reason: match &row.run {
            Run::Failed { reason } => Some(reason.clone()),
            _ => None,
        },
        at: row.last_activity_at,
        machine: row.machine.clone(),
    }
}

/// A resting thread's group: what it says, else ready while a pull request
/// of its own is open for review. What its run came to goes first.
fn rest_group(
    row: &ThreadRow,
    status: Option<ThreadStatus>,
    pulls: &[ThreadPull],
    clock: &Clock,
) -> Group {
    let group = run_group(row, clock);
    if group != Group::Idle {
        return group;
    }
    match status {
        Some(ThreadStatus::Ready) => Group::Ready,
        Some(ThreadStatus::Waiting) => Group::Waiting,
        None if pulls.iter().any(|pull| {
            pull.is
                .as_ref()
                .is_some_and(|is| is.state == PullStateKind::Open)
        }) =>
        {
            Group::Ready
        }
        None => Group::Idle,
    }
}

/// Whether a thread is at work now.
pub fn is_working(row: &ThreadRow, clock: &Clock) -> bool {
    run_group(row, clock) == Group::Working
}

/// A thread its worker has not reported yet is starting, for a while: it
/// works.
fn run_group(row: &ThreadRow, clock: &Clock) -> Group {
    if is_unheard(row, clock) {
        return Group::Idle;
    }
    match row.run {
        Run::Failed { .. } => Group::Failed,
        Run::Busy => Group::Working,
        Run::Idle if row.last_activity_at == 0 => Group::Working,
        Run::Idle => Group::Idle,
    }
}

/// Whether nothing was heard of a thread though it should have started long
/// ago: its worker's news was lost, or it hangs.
pub fn is_unheard(row: &ThreadRow, clock: &Clock) -> bool {
    let seen = clock
        .seen
        .get(&row.conversation)
        .copied()
        .unwrap_or(clock.now);
    row.last_activity_at == 0 && clock.now - seen >= UNHEARD_MS
}

/// For how many minutes a thread at work did nothing; none while that is
/// short.
pub fn quiet_minutes(row: &ThreadRow, clock: &Clock) -> Option<i64> {
    let quiet = clock.now - row.last_activity_at;
    if row.run != Run::Busy || row.last_activity_at == 0 || quiet < QUIET_MS {
        return None;
    }
    Some(quiet.div_euclid(60_000))
}

/// `seen` with the threads of `rows` nothing was heard of yet noted as first
/// seen `now`, and without those that said something.
pub fn note_unheard(
    seen: &HashMap<String, i64>,
    rows: &[ThreadRow],
    now: i64,
) -> HashMap<String, i64> {
    let mut next = seen.clone();
    for row in rows {
        if row.last_activity_at != 0 {
            next.remove(&row.conversation);
        } else {
            next.entry(row.conversation.clone()).or_insert(now);
        }
    }
    next
}

/// How long a quiet thread has been quiet, as the panel says it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum QuietFor {
    Minutes(i64),
    /// Hours and the minutes past them.
    Hours(i64, i64),
    Days(i64),
}

/// `minutes` as the panel says them: in minutes under an hour, in hours and
/// minutes under a day, else in days.
pub fn quiet_for(minutes: i64) -> QuietFor {
    if minutes < 60 {
        QuietFor::Minutes(minutes)
    } else if minutes < 24 * 60 {
        QuietFor::Hours(minutes / 60, minutes % 60)
    } else {
        QuietFor::Days(minutes / (24 * 60))
    }
}

/// A thread's pull requests of one state.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PullGroup {
    pub state: PullStateKind,
    pub pulls: Vec<ThreadPull>,
}

const PULL_STATES: [PullStateKind; 5] = [
    PullStateKind::Open,
    PullStateKind::Draft,
    PullStateKind::Closed,
    PullStateKind::Merged,
    PullStateKind::Unknown,
];

/// How many pull requests of one state show each by its number; more show
/// as a count.
const PULLS_NAMED: usize = 2;

/// `pulls` by state, what is open first: a group of its own for each that
/// shows by its number.
pub fn pull_groups(pulls: &[ThreadPull]) -> Vec<PullGroup> {
    PULL_STATES
        .iter()
        .flat_map(|state| {
            let those: Vec<ThreadPull> = pulls
                .iter()
                .filter(|pull| {
                    pull.is
                        .as_ref()
                        .map_or(PullStateKind::Unknown, |is| is.state)
                        == *state
                })
                .cloned()
                .collect();
            if those.len() <= PULLS_NAMED {
                those
                    .into_iter()
                    .map(|pull| PullGroup {
                        state: *state,
                        pulls: vec![pull],
                    })
                    .collect()
            } else {
                vec![PullGroup {
                    state: *state,
                    pulls: those,
                }]
            }
        })
        .collect()
}

/// Whether a thread came to rest after the person last had it open; `news` is
/// when something last came of it (what it did, or the end of its run), and
/// `seen` the same as it was then, by conversation. A resolved one is dealt
/// with.
pub fn is_new(seen: &HashMap<String, i64>, thread: &Thread, news: i64) -> bool {
    thread.group != Group::Working
        && thread.group != Group::Resolved
        && thread.at > 0
        && news.max(thread.at) > seen.get(&thread.conversation).copied().unwrap_or(0)
}

/// What to note as seen of a thread the person has open with activity at
/// `at`; none where nothing changes.
pub fn seen_up_to(seen: &HashMap<String, i64>, conversation: &str, at: Option<i64>) -> Option<i64> {
    at.filter(|at| *at > seen.get(conversation).copied().unwrap_or(0))
}

/// A request waiting on a person, as the host's inbox lists it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OpenAsk {
    pub id: String,
    pub session: String,
    /// The conversation that asked; none for a request of no conversation.
    pub conversation: Option<String>,
    pub description: String,
}

/// The questions waiting on the person: by session, then by the
/// conversation that asked.
pub type Waiting = HashMap<String, HashMap<String, String>>;

/// The requests' ids by the same keys, the oldest first.
pub type Asks = HashMap<String, HashMap<String, Vec<String>>>;

/// What waits on the person, from the inbox's rows, newest first: the
/// newest question is the one a thread shows.
pub fn waiting_of(rows: &[OpenAsk]) -> (Waiting, Asks) {
    let mut waiting = Waiting::new();
    let mut asks = Asks::new();
    for row in rows {
        let Some(conversation) = &row.conversation else {
            continue;
        };
        waiting
            .entry(row.session.clone())
            .or_default()
            .entry(conversation.clone())
            .or_insert_with(|| row.description.clone());
        asks.entry(row.session.clone())
            .or_default()
            .entry(conversation.clone())
            .or_default()
            .insert(0, row.id.clone());
    }
    (waiting, asks)
}

#[cfg(test)]
#[path = "tests/threads.rs"]
mod tests;
