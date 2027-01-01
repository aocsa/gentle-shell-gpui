//! Gentle AI's review question inside a project (`docs/projects.md`,
//! "Code reviews"): what the person may decide once for a whole project, and how
//! the question is told apart from every other dialog.
//!
//! Gentle AI asks, in each thread with a risky change, "Gentle AI can review
//! this change before you call it done." as a `select` of three options. Its
//! own contract (gentle-pi, `lib/review-consent-ui.ts`) says what each
//! grants: the first reviews this one change, the second skips this one and
//! grants nothing, the third belongs to the Pi host and allows later reviews
//! in one session and repository. Only a repeat of the skip is ours to give
//! for the person, after they chose "Don't ask for code reviews in this project"; a review, the
//! host's allowance and the review mode stay theirs, in each thread.
//!
//! It is recognised by the host's own constant texts, never by a position
//! alone: the ownership text in the title, exactly three options, the third
//! the host's own, and the second one whose label says that it skips. What
//! differs in any way stays a question for the person.

use serde::{Deserialize, Serialize};

/// The start of the host's ownership text in the title, as the host writes
/// it (`HOST_REVIEW_SESSION_PERMISSION_OWNERSHIP`, after `Ownership: `).
pub const OWNERSHIP: &str = "\nOwnership: The first two actions are provider-owned and apply only to this candidate. The third action is owned by the Pi host.";

/// [`HOST_LABEL`] and [`HOST_EFFECT`], which [`HOST_OPTION`] is made of.
macro_rules! host_label {
    () => {
        "Always allow (this session and repository)"
    };
}
macro_rules! host_effect {
    () => {
        "Effect: Reviews this change and allows later reviews in this session and repository; revoke anytime."
    };
}

/// The host's third option's label as it is sent over RPC
/// (`DESKTOP_REVIEW_SESSION_PERMISSION_LABEL`).
pub const HOST_LABEL: &str = host_label!();

/// The host's third option's effect line (`HOST_REVIEW_SESSION_PERMISSION_EFFECT`).
pub const HOST_EFFECT: &str = host_effect!();

/// The host's third option, whole, as it comes: `3. <label>\n<effect>`.
pub const HOST_OPTION: &str = concat!("3. ", host_label!(), "\n", host_effect!());

/// The labels of the provider's option that skips this one change and grants
/// nothing, as Gentle AI has written them.
pub const SKIP_LABELS: [&str; 2] = ["Skip this time", "Not now, just this once"];

/// The most skipped reviews a project keeps; older ones go first.
pub const SKIPPED_MAX: usize = 200;

/// The longest risk line and target kept of a skipped review, in characters.
pub const SKIPPED_TEXT_MAX: usize = 300;

/// What a person decided for the review questions of a project's threads.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Reviews {
    /// Each question waits for the person, as in any chat.
    #[default]
    Ask,
    /// Each question of the project's sessions on its home is answered with
    /// the provider's own option that skips.
    Skip,
}

impl Reviews {
    pub fn is_ask(&self) -> bool {
        *self == Self::Ask
    }

    /// `ask` or `skip`; anything else is none, never taken as a skip.
    pub fn parse(text: &str) -> Option<Self> {
        match text {
            "ask" => Some(Self::Ask),
            "skip" => Some(Self::Skip),
            _ => None,
        }
    }

    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Ask => "ask",
            Self::Skip => "skip",
        }
    }
}

/// A review question answered with its skip for the person: kept with the
/// project and shown, so nothing is hidden.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct SkippedReview {
    /// The session that asked.
    pub thread: String,
    /// What it was called then.
    pub name: String,
    /// The dialog's id: no question is answered twice.
    pub dialog: String,
    /// When (Unix ms).
    pub at: i64,
    /// The question's risk line, after `Risk: `.
    pub risk: String,
    /// The question's target, after `Target:`.
    pub target: String,
}

/// The label of `option`: its first line, without a leading `N. `.
fn label(option: &str) -> &str {
    let line = option.lines().next().unwrap_or_default();
    match line.split_once(". ") {
        Some((number, rest))
            if !number.is_empty() && number.bytes().all(|b| b.is_ascii_digit()) =>
        {
            rest
        }
        _ => line,
    }
}

fn skips(option: &str) -> bool {
    SKIP_LABELS.contains(&label(option))
}

/// Which option of a `select` titled `title` with `options` skips Gentle
/// AI's review of this one change: some only when the question is the
/// host's review question as it is known (see the module), none when
/// anything differs.
pub fn skip_choice(title: &str, options: &[String]) -> Option<usize> {
    let [first, second, third] = options else {
        return None;
    };
    let known = title.contains(OWNERSHIP)
        && third == HOST_OPTION
        && skips(second)
        && !skips(first)
        && first != HOST_OPTION;
    known.then_some(1)
}

/// The risk line and the target of the question titled `title`, each cut to
/// [`SKIPPED_TEXT_MAX`]; empty when it has none.
pub fn risk_and_target(title: &str) -> (String, String) {
    let cut = |text: &str| {
        text.trim()
            .chars()
            .take(SKIPPED_TEXT_MAX)
            .collect::<String>()
    };
    let mut lines = title.lines();
    let (mut risk, mut target) = (String::new(), String::new());
    while let Some(line) = lines.next() {
        if risk.is_empty()
            && let Some(rest) = line.strip_prefix("Risk: ")
        {
            risk = cut(rest);
        } else if target.is_empty()
            && let Some(rest) = line.strip_prefix("Target:")
        {
            // The host writes it on the same line; a long one may follow.
            target = if rest.trim().is_empty() {
                cut(lines.next().unwrap_or_default())
            } else {
                cut(rest)
            };
        }
    }
    (risk, target)
}

/// Adds `one` to `skipped`, the oldest going beyond [`SKIPPED_MAX`]; false,
/// and nothing changes, when that dialog of that thread is there already.
pub fn keep_skipped(skipped: &mut Vec<SkippedReview>, one: SkippedReview) -> bool {
    if was_skipped(skipped, &one.thread, &one.dialog) {
        return false;
    }
    skipped.push(one);
    let over = skipped.len().saturating_sub(SKIPPED_MAX);
    skipped.drain(..over);
    true
}

/// Whether dialog `dialog` of `thread` was answered with its skip already.
pub fn was_skipped(skipped: &[SkippedReview], thread: &str, dialog: &str) -> bool {
    skipped
        .iter()
        .any(|one| one.thread == thread && one.dialog == dialog)
}

#[cfg(test)]
#[path = "tests/reviews.rs"]
mod tests;
