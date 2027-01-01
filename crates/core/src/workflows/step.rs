//! The step of a run that waits for the person, for a chat beside the run:
//! what the chat is told it may propose, and how a proposal is read. Nothing
//! here is sent: a proposal is what the person would otherwise have typed.
use super::*;
use crate::markdown::fenced_blocks;
use std::collections::{BTreeMap, BTreeSet};

/// The fence a chat proposes an answer in.
pub const FENCE: &str = "run-answer";
/// The most of one proposal that is read, in bytes.
const MOST: usize = 64 * 1024;
const SEVERITIES: [&str; 4] = ["blocking", "major", "minor", "nit"];

/// What a waiting step takes from the person.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Takes {
    /// An answer to each of so many questions.
    Answers(usize),
    /// The topics to research, at most so many.
    Topics(usize),
    /// Approval, and with `notes` what to change instead. No code changes.
    Decision { notes: bool },
    /// What to do differently. Approving is done where the change is read.
    Note,
    /// The ideas to try, or a note that asks for others.
    Pick,
    /// The reviewers to start.
    Reviewers,
    /// Changes to the comments of a review; `posts` when it ends on GitHub.
    Comments { posts: bool },
    /// Nothing a chat could prepare.
    Nothing,
}

/// A step that waits for the person.
#[derive(Clone, Debug, PartialEq)]
pub struct Step {
    /// Names this step of this run, and no later one.
    pub id: String,
    pub takes: Takes,
}

/// A change to a review's comments.
#[derive(Clone, Debug, PartialEq)]
pub enum Edit {
    Delete(u64),
    Change {
        comment: u64,
        title: Option<String>,
        body: Option<String>,
        severity: Option<String>,
    },
    Add {
        file: String,
        line: Option<u64>,
        title: String,
        body: String,
        severity: String,
    },
}

/// The answer a chat proposes to a step.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Proposal {
    pub step: String,
    pub answers: Vec<String>,
    /// Each with whether it takes the stronger model.
    pub topics: Vec<(String, bool)>,
    pub note: String,
    pub approve: bool,
    pub pick: Vec<String>,
    pub reviewers: Vec<String>,
    pub summary: String,
    pub comments: Vec<Edit>,
}

/// A short name for `parts`, the same on every computer and version.
fn short(parts: &[&str]) -> String {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in parts.join("\u{1f}").bytes() {
        hash = (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3);
    }
    format!("{:08x}", (hash ^ (hash >> 32)) as u32)
}

impl Snapshot {
    /// The step that waits for the person now.
    pub fn waiting_step(&self) -> Option<Step> {
        if self.run.status != "waiting_approval" || self.builds_change() {
            return None;
        }
        let (takes, what) = self.wanted();
        let node: String = self
            .run
            .node
            .chars()
            .filter(|c| c.is_ascii_alphanumeric() || *c == '-')
            .take(40)
            .collect();
        let id = short(&[&self.id, &self.run.node, &what]);
        Some(Step {
            id: format!("{node}-{id}"),
            takes,
        })
    }

    /// What the step takes, and what tells it from the same step later on.
    fn wanted(&self) -> (Takes, String) {
        // Every change asked for leaves a note, and a step done twice counts.
        let turn = || {
            let turns = self.attempts.values().sum::<u64>();
            format!("{} {turns}", self.notes.len())
        };
        if self.gate("choose") {
            return (Takes::Reviewers, turn());
        }
        if self.gate("review") {
            let posts = !self.local();
            return (Takes::Comments { posts }, turn());
        }
        let ticket = |ticket: Ticket| ticket.hash;
        if !self.implementation.is_null() {
            if let Some(offer) = self.offer() {
                return (Takes::Note, ticket(offer));
            }
            return match self.question() {
                Some(asks) if asks.kind != "service" => (Takes::Note, asks.id),
                Some(asks) => (Takes::Nothing, asks.id),
                None => (Takes::Nothing, turn()),
            };
        }
        if !self.optimization.is_null() {
            if let Some(list) = self.pick_list() {
                return (Takes::Pick, list.to_owned());
            }
            if let Some(offer) = self.opt_offer() {
                return (Takes::Note, ticket(offer));
            }
            return match self.opt_question() {
                Some(asks) if asks.kind == "unclean" => (Takes::Note, asks.id),
                Some(asks) => (Takes::Nothing, asks.id),
                None => (Takes::Nothing, turn()),
            };
        }
        let actions = self.actions();
        let has = |action| actions.contains(&action);
        if has("answers.submit") {
            let asked = self.questions.join("\u{1f}");
            return (Takes::Answers(self.questions.len()), asked);
        }
        if has("confirmed") {
            let most = self.current().and_then(|node| node.max.as_u64());
            let proposed = self.structured["list"]["items"].to_string();
            return (Takes::Topics(most.unwrap_or(1) as usize), proposed);
        }
        if has("publish") && has("rework") {
            let (body, what) = (self.publication_hash.as_deref(), turn());
            return (Takes::Note, format!("{what} {}", body.unwrap_or_default()));
        }
        if has("approved") && !has("publish") {
            let notes = self.requires_note();
            return (Takes::Decision { notes }, turn());
        }
        // Only sent back: the note says what to change.
        if has("rework") && self.takes_note() && !self.requires_note() {
            return (Takes::Note, turn());
        }
        (Takes::Nothing, turn())
    }
}

impl Step {
    /// The step of a review is named by its `comments` too: what was proposed
    /// for other revisions of them is of an earlier step.
    pub fn about(mut self, comments: &Value) -> Self {
        if matches!(self.takes, Takes::Comments { .. })
            && let Some((node, hash)) = self.id.rsplit_once('-')
        {
            let each = revisions(comments).into_iter();
            let each: Vec<_> = each.map(|(id, at)| format!("{id}:{at}")).collect();
            self.id = format!("{node}-{}", short(&[hash, &each.join(" ")]));
        }
        self
    }

    /// What the chat is told of the step, in the app's own words.
    pub fn guide(&self) -> String {
        let id = &self.id;
        let (example, rules) = match self.takes {
            Takes::Answers(n) => {
                let each = |i: usize| format!("\"your answer to question {i}\"");
                let answers: Vec<_> = (1..=n).map(each).collect();
                (
                    format!(r#""answers":[{}]"#, answers.join(",")),
                    format!(
                        "`answers` has exactly {n} entries, in the order of the questions; use \
                         \"\" for one that is still open."
                    ),
                )
            }
            Takes::Topics(n) => (
                r#""topics":[{"name":"what to research","complex":false}]"#.into(),
                format!(
                    "`topics` is the whole list, at most {n}; `complex` takes the stronger model."
                ),
            ),
            Takes::Decision { notes: true } => (
                r#""note":"what should change""#.into(),
                "Use `\"approve\":true` instead of `note` when I say that I approve.".into(),
            ),
            Takes::Decision { notes: false } => (
                r#""approve":true"#.into(),
                "Only when I say that I approve.".into(),
            ),
            Takes::Note => (
                r#""note":"what the agents should do differently""#.into(),
                "Approving or publishing is not yours to propose: I do it beside you, where I \
                 read what it is about."
                    .into(),
            ),
            Takes::Pick => (
                r#""pick":["p1"]"#.into(),
                "`pick` holds the ids of the ideas to try. Use `note` instead to ask for other \
                 ideas."
                    .into(),
            ),
            Takes::Reviewers => (
                r#""reviewers":["correctness"]"#.into(),
                "`reviewers` holds keys from the options below.".into(),
            ),
            Takes::Comments { posts } => {
                let summary = "`summary` is the text of the review on GitHub. ";
                (
                    concat!(
                        r#""comments":[{"id":7,"delete":true},{"id":5,"body":"the new text"},"#,
                        r#"{"file":"src/a.rs","line":12,"title":"a title","body":"what is wrong"}]"#
                    )
                    .into(),
                    format!(
                        "`comments` holds only what changes: delete one, change its `title`, \
                         `body` or `severity` (blocking, major, minor or nit), or add one. \
                         {}Finishing and posting are mine to do beside you.",
                        if posts { summary } else { "" }
                    ),
                )
            }
            Takes::Nothing => {
                return "The workflow waits for me at this step, and only I can answer it, \
                        beside you. Explain what I need to know; do not act for me."
                    .into();
            }
        };
        format!(
            "The workflow waits for me at this step. Help me with it: explain, look things up in \
             the folder, discuss. When I ask you for an answer to it, or we settle on one, end \
             your reply with one block like this. The app shows it to me with a button that sends \
             it; until I press that, nothing reaches the workflow.\n\n```{FENCE}\n{{\"step\":\
             \"{id}\",{example}}}\n```\n\n{rules} Never answer, approve or publish in another \
             way, and never say that it was sent."
        )
    }
}

/// Each comment's revision.
pub fn revisions(comments: &Value) -> BTreeMap<u64, u64> {
    let each = list(comments).iter();
    each.filter_map(|row| Some((row["id"].as_u64()?, row["revision"].as_u64().unwrap_or(0))))
        .collect()
}

/// Whether a comment is still part of the review.
fn active(row: &Value) -> bool {
    matches!(
        field(row, "state"),
        "draft" | "defended" | "challenged" | "posted"
    )
}

impl Edit {
    /// The comment it changes; a new one has none yet.
    pub fn comment(&self) -> Option<u64> {
        match self {
            Edit::Delete(comment) | Edit::Change { comment, .. } => Some(*comment),
            Edit::Add { .. } => None,
        }
    }

    /// Whether `row` reads as this change leaves a comment.
    fn shows(&self, row: &Value) -> bool {
        let is = |key: &str, said: &Option<String>| {
            said.as_ref().is_none_or(|said| field(row, key) == said)
        };
        match self {
            Edit::Delete(_) => !active(row),
            Edit::Change {
                title,
                body,
                severity,
                ..
            } => is("title", title) && is("body", body) && is("severity", severity),
            Edit::Add { title, body, .. } => {
                active(row) && field(row, "title") == title && field(row, "body") == body
            }
        }
    }
}

/// The places of the `edits` that `comments` still lack, after those the
/// service took (`made`) from comments at the revisions `then`. One whose
/// answer was lost counts as made where the comments show it. `None` where the
/// comments changed by more than these edits.
pub fn unmade(
    edits: &[Edit],
    made: &BTreeSet<usize>,
    then: &BTreeMap<u64, u64>,
    comments: &Value,
) -> Option<Vec<usize>> {
    let mut done = made.clone();
    let mut seen = BTreeSet::new();
    for row in list(comments) {
        let id = row["id"].as_u64()?;
        seen.insert(id);
        if then.get(&id) == Some(&row["revision"].as_u64().unwrap_or(0)) {
            continue;
        }
        let mut ours = edits.iter().enumerate().filter(|(at, edit)| {
            let its = match then.contains_key(&id) {
                true => edit.comment() == Some(id),
                // A new comment is one edit's alone.
                false => edit.comment().is_none() && !done.contains(at),
            };
            its && edit.shows(row)
        });
        let found: Vec<usize> = match then.contains_key(&id) {
            true => ours.map(|(at, _)| at).collect(),
            false => ours.next().map(|(at, _)| at).into_iter().collect(),
        };
        if found.is_empty() {
            return None;
        }
        done.extend(found);
    }
    for id in then.keys().filter(|id| !seen.contains(id)) {
        let gone = edits.iter().position(|edit| *edit == Edit::Delete(*id))?;
        done.insert(gone);
    }
    Some((0..edits.len()).filter(|at| !done.contains(at)).collect())
}

/// `reply` without its proposals, and the last of them; `None` where there is
/// none. One that cannot be read stays in the reply.
pub fn proposed(reply: &str) -> Option<(String, Proposal)> {
    if !reply.contains(FENCE) {
        return None;
    }
    let mut rest = String::new();
    let mut at = 0;
    let mut last = None;
    for block in fenced_blocks(reply, FENCE) {
        if let Some(found) = proposal(&reply[block.source]) {
            rest.push_str(reply[at..block.range.start].trim_end());
            rest.push_str("\n\n");
            at = block.range.end;
            // The blank lines around it go with it.
            at += reply[at..].len() - reply[at..].trim_start_matches('\n').len();
            last = Some(found);
        }
    }
    rest.push_str(&reply[at..]);
    last.map(|found| (rest.trim().to_owned(), found))
}

fn proposal(source: &str) -> Option<Proposal> {
    if source.len() > MOST {
        return None;
    }
    let value: Value = serde_json::from_str(source).ok()?;
    let said = |key: &str| value[key].as_str().unwrap_or_default().trim().to_owned();
    let words = |key: &str| {
        let words = list(&value[key]).iter().map(|word| word.as_str());
        words
            .map(|word| word.unwrap_or_default().trim().to_owned())
            .collect::<Vec<_>>()
    };
    let named = |key: &str| {
        let mut names = words(key);
        names.retain(|name| !name.is_empty());
        names
    };
    let topics = list(&value["topics"]).iter().filter_map(|topic| {
        let name = topic["name"].as_str()?.trim();
        (!name.is_empty()).then(|| (name.to_owned(), topic["complex"] == true))
    });
    let found = Proposal {
        step: said("step"),
        answers: words("answers"),
        topics: topics.collect(),
        note: said("note"),
        approve: value["approve"] == true,
        pick: named("pick"),
        reviewers: named("reviewers"),
        summary: said("summary"),
        comments: list(&value["comments"]).iter().filter_map(edit).collect(),
    };
    let nothing = Proposal {
        step: found.step.clone(),
        ..Default::default()
    };
    (!found.step.is_empty() && found != nothing).then_some(found)
}

fn edit(value: &Value) -> Option<Edit> {
    let said = |key: &str| {
        let said = value[key].as_str()?.trim();
        (!said.is_empty()).then(|| said.to_owned())
    };
    let severity = said("severity").filter(|said| SEVERITIES.contains(&said.as_str()));
    let (title, body) = (said("title"), said("body"));
    if let Some(comment) = value["id"].as_u64() {
        if value["delete"] == true {
            return Some(Edit::Delete(comment));
        }
        let changes = title.is_some() || body.is_some() || severity.is_some();
        return changes.then_some(Edit::Change {
            comment,
            title,
            body,
            severity,
        });
    }
    Some(Edit::Add {
        file: said("file").unwrap_or_default(),
        line: value["line"].as_u64(),
        title: title?,
        body: body?,
        severity: severity.unwrap_or_else(|| "minor".into()),
    })
}
