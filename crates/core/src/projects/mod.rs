//! Projects: one long conversation whose orchestrator splits the work into
//! threads, each a session of its own, with shared instructions, memory,
//! files, pins, steps, pull requests and custom views.
//!
//! These are the feature's pure rules: no IO, no clock (time is always a
//! parameter), no randomness (ids and news marks come in from the caller),
//! no GPUI. What a person reads in the app is returned as structured values
//! (enums, numbers) for the app to localise; text meant for agents is English
//! and kept word for word.
//!
//! Origin: a port of the rules of pi-roam-projects 0.9.1 (commit `2cbbdaa`),
//! the Pi Roam plugin by Ben Vinegar, MIT licence
//! (<https://github.com/benvinegar/pi-roam-projects>). Its agent wording and
//! its host-independent test tables are ported with credit. Nothing is taken
//! from Pi Roam itself, which states no licence: where the plugin leans on it
//! (word search, a path's last name) the behaviour was rebuilt here from what
//! it does.
//!
//! - [`model`]: the project record, its limits and its edits.
//! - [`threads`]: which group a thread is in, the list's order and search,
//!   quiet and unheard threads, the new-activity dot.
//! - [`steps`]: a thread's steps, plain one-line text, the files list.
//! - [`prompt`]: the agents' project section and where threads may run.
//! - [`changes`]: news of what changed, and when the section is written anew.
//! - [`reports`]: what came into a thread's run, and who is told of it.
//! - [`pulls`]: pull request addresses, their news, and reading `gh`.
//! - [`reviews`]: Gentle AI's review question, and skipping it for a whole
//!   project once the person chose so.

pub mod changes;
pub mod chat;
pub mod model;
pub mod prompt;
pub mod pulls;
pub mod reports;
pub mod reviews;
pub mod steps;
pub mod threads;

/// The host's name where agents' text names it ("Pi" in the original).
pub const HOST_NAME: &str = "Gentle Shell";

/// The folder in a machine's home that keeps threads' worktrees and clones
/// ("~/.pi-projects" in the original). Our own, so that neither app removes
/// the other's work; the layout inside is the original's.
pub const WORKTREES_FOLDER: &str = ".gentle-shell-projects";

/// The file in a worktree's own git folder that says it was made here
/// ("pi-projects" in the original).
pub const WORKTREE_MARK: &str = "gentle-shell-projects";
