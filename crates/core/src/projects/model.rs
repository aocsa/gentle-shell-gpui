//! The project record: the instructions a person writes, the shared memory,
//! each thread's note, steps and outputs, the files added and what is pinned,
//! the pull requests threads work on and those they opened and hear of, the
//! machines threads may run on, the custom views and whether threads follow
//! their pull requests. Every cap, clamp and order of the original's
//! `contract.ts` and `server.ts` is kept; edits that break one return an
//! [`EditError`] whose [`EditError::agent_text`] is the original's wording
//! for agents.
//!
//! Lengths a schema checks count characters (code points), as the original's
//! schemas do; the memory's own limit counts UTF-16 units, as its server
//! code does (`after.length`), so an emoji counts as two there.
//!
//! Stored as JSON, it reads what it lacks as empty and ignores what it
//! doesn't know, one bad entry of a list or map leaving the others.
//!
//! Ported from pi-roam-projects' `contract.ts` and `server.ts` (MIT, Ben
//! Vinegar).

use super::pulls::{
    PullNow, Word, followed, new_words, news_of, next_asked, outputs_once, pull_addresses, told,
    watched_once,
};
use super::reviews::{Reviews, SkippedReview};
use super::steps::{js_trim, js_trim_end, one_line, planned, same_file, same_pin, utf16_len};
use serde::de::{DeserializeOwned, MapAccess, Visitor};
use serde::ser::SerializeMap;
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::fmt;

/// The longest note: one line in the panel.
pub const NOTE_MAX: usize = 160;
/// The longest instructions. They are in every request of the orchestrator
/// and its threads.
pub const GOAL_MAX: usize = 4_000;
/// The longest step of a thread's work, and the most steps.
pub const STEP_MAX: usize = 80;
pub const STEPS_MAX: usize = 10;
/// How many files and pull requests are kept per thread, the newest.
pub const OUTPUTS_KEPT: usize = 12;
pub const PULLS_KEPT: usize = 60;
/// The longest pull request address, and title.
pub const PULL_URL_MAX: usize = 300;
pub const TITLE_MAX: usize = 300;
/// How many custom views a project keeps: each is a tab of the panel.
pub const VIEWS_KEPT: usize = 12;
/// The longest name of a place, a view or an artifact.
pub const NAME_MAX: usize = 200;
/// The longest shared memory: all of it is in every request of the
/// project's agents. In UTF-16 units where an edit grows it.
pub const MEMORY_MAX: usize = 12_000;
/// The longest line an agent adds to the memory at once.
pub const MEMORY_LINE_MAX: usize = 1_000;
/// How many files a project keeps, the newest, and how many one call adds.
pub const FILES_KEPT: usize = 200;
pub const FILES_AT_ONCE: usize = 50;
/// How many pins a project keeps, the newest: each is in every request.
pub const PINS_KEPT: usize = 30;
/// How many threads' notes, steps and outputs a project keeps, the newest.
pub const NOTES_KEPT: usize = 200;
/// How long a pull request's state holds before it is asked for again.
pub const PULL_LASTS_MS: i64 = 60_000;

/// A map that keeps its keys in order, as a JavaScript object keeps its
/// keys: setting a key that is there keeps its place, a new one goes last.
/// Stored as a JSON object; an entry that can't be read is left out.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Keyed<T>(Vec<(String, T)>);

impl<T> Default for Keyed<T> {
    fn default() -> Self {
        Self(Vec::new())
    }
}

impl<T> Keyed<T> {
    pub fn get(&self, key: &str) -> Option<&T> {
        self.0
            .iter()
            .find(|(one, _)| one == key)
            .map(|(_, value)| value)
    }

    pub fn contains_key(&self, key: &str) -> bool {
        self.get(key).is_some()
    }

    /// Sets `key`, in its place where it is there, else last.
    pub fn insert(&mut self, key: String, value: T) {
        match self.0.iter_mut().find(|(one, _)| *one == key) {
            Some((_, old)) => *old = value,
            None => self.0.push((key, value)),
        }
    }

    /// Sets `key` last, as the newest.
    pub fn put_last(&mut self, key: String, value: T) {
        self.remove(&key);
        self.0.push((key, value));
    }

    pub fn remove(&mut self, key: &str) -> Option<T> {
        let at = self.0.iter().position(|(one, _)| one == key)?;
        Some(self.0.remove(at).1)
    }

    /// Keeps only the last `count`, the oldest going first.
    pub fn keep_last(&mut self, count: usize) {
        let over = self.0.len().saturating_sub(count);
        self.0.drain(..over);
    }

    pub fn retain(&mut self, mut keep: impl FnMut(&str, &T) -> bool) {
        self.0.retain(|(key, value)| keep(key, value));
    }

    pub fn len(&self) -> usize {
        self.0.len()
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn keys(&self) -> impl Iterator<Item = &str> {
        self.0.iter().map(|(key, _)| key.as_str())
    }

    pub fn values(&self) -> impl Iterator<Item = &T> {
        self.0.iter().map(|(_, value)| value)
    }

    pub fn values_mut(&mut self) -> impl Iterator<Item = &mut T> {
        self.0.iter_mut().map(|(_, value)| value)
    }

    pub fn iter(&self) -> impl Iterator<Item = (&str, &T)> {
        self.0.iter().map(|(key, value)| (key.as_str(), value))
    }
}

impl<T> FromIterator<(String, T)> for Keyed<T> {
    fn from_iter<I: IntoIterator<Item = (String, T)>>(entries: I) -> Self {
        let mut keyed = Self::default();
        for (key, value) in entries {
            keyed.insert(key, value);
        }
        keyed
    }
}

impl<T: Serialize> Serialize for Keyed<T> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut map = serializer.serialize_map(Some(self.0.len()))?;
        for (key, value) in &self.0 {
            map.serialize_entry(key, value)?;
        }
        map.end()
    }
}

impl<'de, T: DeserializeOwned> Deserialize<'de> for Keyed<T> {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct Entries<T>(std::marker::PhantomData<T>);
        impl<'de, T: DeserializeOwned> Visitor<'de> for Entries<T> {
            type Value = Keyed<T>;
            fn expecting(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
                formatter.write_str("an object")
            }
            fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Keyed<T>, A::Error> {
                let mut keyed = Keyed::default();
                while let Some((key, value)) = map.next_entry::<String, serde_json::Value>()? {
                    if let Ok(value) = serde_json::from_value(value) {
                        keyed.insert(key, value);
                    }
                }
                Ok(keyed)
            }
        }
        deserializer.deserialize_map(Entries(std::marker::PhantomData))
    }
}

/// A field read whatever it holds: its empty value where it can't be read.
fn lenient<'de, D: Deserializer<'de>, T: DeserializeOwned + Default>(
    deserializer: D,
) -> Result<T, D::Error> {
    let value = serde_json::Value::deserialize(deserializer)?;
    Ok(serde_json::from_value(value).unwrap_or_default())
}

/// A list read whatever it holds: the entries that can be read.
fn lenient_list<'de, D: Deserializer<'de>, T: DeserializeOwned>(
    deserializer: D,
) -> Result<Vec<T>, D::Error> {
    Ok(match serde_json::Value::deserialize(deserializer)? {
        serde_json::Value::Array(values) => values
            .into_iter()
            .filter_map(|value| serde_json::from_value(value).ok())
            .collect(),
        _ => Vec::new(),
    })
}

fn yes() -> bool {
    true
}

/// Whether threads follow their pull requests: on unless turned off.
fn lenient_reacts<'de, D: Deserializer<'de>>(deserializer: D) -> Result<bool, D::Error> {
    let value = serde_json::Value::deserialize(deserializer)?;
    Ok(value.as_bool().unwrap_or(true))
}

/// A file or a folder added to the project: where it is. What it is, its
/// size and its time are read from the machine.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ProjectFile {
    pub machine: String,
    pub path: String,
}

/// What is pinned: a file or folder, or a thing of the session, whose
/// `name` reads as a [`ViewArtifact`]'s.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum Pin {
    File {
        file: ProjectFile,
    },
    Thing {
        thing: String,
        #[serde(default)]
        name: String,
    },
}

/// What a thread says it will do, in order, and how many of those it has
/// done: the first `done` of them.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Plan {
    pub steps: Vec<String>,
    pub done: usize,
}

/// A thread's one-line note, and when it was written.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Note {
    pub line: String,
    #[serde(default)]
    pub at: i64,
}

/// What a thread says of its work once it rests: ready for a person to look
/// at, or waiting for something that is neither a person's answer nor its
/// own work (another thread, a build).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ThreadStatus {
    Ready,
    Waiting,
}

/// What a thread made, and how it says its work stands.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Output {
    #[serde(deserialize_with = "lenient", skip_serializing_if = "Option::is_none")]
    pub status: Option<ThreadStatus>,
    #[serde(deserialize_with = "lenient_list")]
    pub files: Vec<ProjectFile>,
    #[serde(deserialize_with = "lenient_list")]
    pub pulls: Vec<String>,
}

/// A pull request's state as GitHub last said it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PullStateKind {
    Open,
    Draft,
    Merged,
    Closed,
    #[default]
    #[serde(other)]
    Unknown,
}

/// How a pull request's checks stand.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Checks {
    Running,
    Passed,
    Failed,
    #[default]
    #[serde(other)]
    None,
}

/// A pull request as GitHub last said it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct PullState {
    pub state: PullStateKind,
    pub checks: Checks,
    pub title: String,
}

/// A pull request's state, and when it was asked.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct PullSeen {
    pub is: PullState,
    pub at: i64,
}

/// A machine threads may run on: where they start on it, and whether builds
/// and tests go to a Boxery VM there.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Place {
    pub machine: String,
    pub name: String,
    pub folder: String,
    pub vms: bool,
}

/// The artifact a custom view shows. Read, `name` is the artifact's own.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ViewArtifact {
    pub thing: String,
    pub name: String,
}

/// A custom view: a tab of the panel showing one artifact (none: still
/// empty), under a person's name for it or its own.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct View {
    pub id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(
        default,
        deserialize_with = "lenient",
        skip_serializing_if = "Option::is_none"
    )]
    pub artifact: Option<ViewArtifact>,
}

/// What the thread that opened a pull request was last told of it: the
/// commit of each, the time of the newest word, and how often failed checks
/// and conflicts woke it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Watched {
    pub conversation: String,
    pub failed: String,
    pub conflict: String,
    pub said: String,
    pub wakes: u32,
}

/// What a piece of news of a pull request is about.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum NewsKind {
    Failed,
    Conflict,
    Said,
}

impl NewsKind {
    /// Its name, as the original writes it.
    pub fn name(self) -> &'static str {
        match self {
            NewsKind::Failed => "failed",
            NewsKind::Conflict => "conflict",
            NewsKind::Said => "said",
        }
    }
}

/// One piece of news for a thread; `mark` says which, so it is told once: a
/// commit, or a time.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct News {
    pub url: String,
    pub conversation: String,
    pub kind: NewsKind,
    pub mark: String,
    pub by: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wake: Option<u32>,
}

/// A project, as the engine keeps it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Project {
    /// What a person wrote for all its agents (the original's `goal`).
    #[serde(deserialize_with = "lenient")]
    pub instructions: String,
    /// Each thread's note by its conversation.
    #[serde(deserialize_with = "lenient")]
    pub notes: Keyed<Note>,
    /// Each thread's steps by its conversation; none until it gave some.
    #[serde(deserialize_with = "lenient")]
    pub plans: Keyed<Plan>,
    /// Files and folders added to the project, the newest last.
    #[serde(deserialize_with = "lenient_list")]
    pub files: Vec<ProjectFile>,
    #[serde(deserialize_with = "lenient_list")]
    pub pins: Vec<Pin>,
    /// What each thread made, the newest thread last.
    #[serde(deserialize_with = "lenient")]
    pub outputs: Keyed<Output>,
    /// The state of the pull requests threads named (the original's
    /// `own-pulls`), by address.
    #[serde(deserialize_with = "lenient")]
    pub pulls: Keyed<PullSeen>,
    #[serde(deserialize_with = "lenient")]
    pub memory: String,
    /// Whether threads hear of their pull requests.
    #[serde(default = "yes", deserialize_with = "lenient_reacts")]
    pub reacts: bool,
    /// The machines a person ticked for threads.
    #[serde(deserialize_with = "lenient_list")]
    pub places: Vec<Place>,
    #[serde(deserialize_with = "lenient_list")]
    pub views: Vec<View>,
    /// The pull requests threads opened, by address.
    #[serde(deserialize_with = "lenient")]
    pub watch: Keyed<Watched>,
    /// How often reviews and comments woke a thread, by address.
    #[serde(deserialize_with = "lenient")]
    pub heard_words: Keyed<u32>,
    /// What the person decided for Gentle AI's review questions of its
    /// sessions (ours: the original has no reviews). Only a person's
    /// `project_edit` changes it; agents are never told of it.
    #[serde(deserialize_with = "lenient", skip_serializing_if = "Reviews::is_ask")]
    pub reviews: Reviews,
    /// The review questions answered with their skip for the person, the
    /// newest last, at most [`super::reviews::SKIPPED_MAX`].
    #[serde(
        deserialize_with = "lenient_list",
        skip_serializing_if = "Vec::is_empty"
    )]
    pub skipped: Vec<SkippedReview>,
}

impl Default for Project {
    fn default() -> Self {
        Self {
            instructions: String::new(),
            notes: Keyed::default(),
            plans: Keyed::default(),
            files: Vec::new(),
            pins: Vec::new(),
            outputs: Keyed::default(),
            pulls: Keyed::default(),
            memory: String::new(),
            reacts: true,
            places: Vec::new(),
            views: Vec::new(),
            watch: Keyed::default(),
            heard_words: Keyed::default(),
            reviews: Reviews::Ask,
            skipped: Vec::new(),
        }
    }
}

/// Why an edit was refused. [`EditError::agent_text`] says it as agents are
/// told; the app says its own words for what a person can meet
/// ([`EditError::MemoryChanged`], [`EditError::AlreadyProject`],
/// [`EditError::ViewsFull`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum EditError {
    /// A text longer than its limit, in characters.
    TooLong { field: &'static str, max: usize },
    /// A text or list that must say something.
    Empty { field: &'static str },
    /// A list longer than its limit.
    TooMany { field: &'static str, max: usize },
    /// A value of the wrong shape, such as an address that is no pull request.
    Invalid { field: &'static str },
    /// `done` without steps to be done with.
    StepsBeforeDone,
    /// The memory would be over [`MEMORY_MAX`].
    MemoryFull,
    /// `old` isn't in the memory exactly once.
    OldNotOnce,
    /// The memory changed other than by added lines while a person edited it.
    MemoryChanged,
    /// A place given for another machine than its own.
    PlaceOfOtherMachine,
    /// There are [`VIEWS_KEPT`] custom views already.
    ViewsFull,
    /// The custom view is gone.
    ViewRemoved,
    /// A custom view's id isn't 8 hex digits.
    BadViewId,
    /// The session is a project already.
    AlreadyProject,
}

impl EditError {
    /// The refusal as agents are told it.
    pub fn agent_text(&self) -> String {
        match self {
            EditError::TooLong { field, max } => {
                format!("projects: `{field}` holds at most {max} characters")
            }
            EditError::Empty { field } => format!("projects: `{field}` can't be empty"),
            EditError::TooMany { field, max } => {
                format!("projects: `{field}` holds at most {max} at once")
            }
            EditError::Invalid { field } => format!("projects: `{field}` isn't valid"),
            EditError::StepsBeforeDone => "projects: give `steps` before `done`".into(),
            EditError::MemoryFull => format!(
                "projects: the shared memory holds {MEMORY_MAX} characters: shorten or drop what no longer matters first"
            ),
            EditError::OldNotOnce => "projects: `old` must occur exactly once in the memory".into(),
            EditError::MemoryChanged => "projects: the memory changed meanwhile".into(),
            EditError::PlaceOfOtherMachine => {
                "projects: a place is of the machine it is set for".into()
            }
            EditError::ViewsFull => format!(
                "projects: a project has at most {VIEWS_KEPT} custom views: remove one first"
            ),
            EditError::ViewRemoved => "projects: that custom view was removed".into(),
            EditError::BadViewId => "projects: a custom view's id is 8 hex digits".into(),
            EditError::AlreadyProject => "projects: this session is a project already".into(),
        }
    }
}

impl fmt::Display for EditError {
    fn fmt(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
        formatter.write_str(&self.agent_text())
    }
}

impl std::error::Error for EditError {}

/// `text`, refused when it is longer than `max` characters.
fn at_most(field: &'static str, text: &str, max: usize) -> Result<(), EditError> {
    if text.chars().count() > max {
        return Err(EditError::TooLong { field, max });
    }
    Ok(())
}

/// `text`, refused when empty or longer than `max` characters.
fn saying(field: &'static str, text: &str, max: usize) -> Result<(), EditError> {
    if text.is_empty() {
        return Err(EditError::Empty { field });
    }
    at_most(field, text, max)
}

/// Whether `id` is a custom view's: 8 small hex digits.
fn is_view_id(id: &str) -> bool {
    id.len() == 8
        && id
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

/// Whether `url` is a pull request's address as a call may give it.
fn is_pull_url(url: &str) -> bool {
    static ADDRESS: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
        regex::Regex::new(&format!("^{}$", super::pulls::PULL_PATTERN)).expect("valid pull pattern")
    });
    url.chars().count() <= PULL_URL_MAX && ADDRESS.is_match(url)
}

/// Whether a pull request is over: it is followed no more.
fn is_done(is: Option<&PullState>) -> bool {
    matches!(
        is.map(|is| is.state),
        Some(PullStateKind::Merged | PullStateKind::Closed)
    )
}

/// What one look at the pull requests threads opened asks GitHub
/// (`pullNews`, before it reads).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PullLook {
    /// The addresses followed, each once.
    pub all: Vec<String>,
    /// Those over already: merged or closed.
    pub over: Vec<String>,
    /// Those to ask GitHub about now, the ones asked longest ago first.
    pub ask: Vec<String>,
    /// The keys as stored, which an earlier version may have kept twice.
    pub written: Vec<String>,
}

impl Project {
    /// Sets the instructions (`setGoal`).
    pub fn set_instructions(&mut self, text: &str) -> Result<(), EditError> {
        at_most("goal", text, GOAL_MAX)?;
        self.instructions = text.to_string();
        Ok(())
    }

    /// Sets one thread's note and status (none given: none); the others stay.
    pub fn set_note(
        &mut self,
        conversation: &str,
        line: &str,
        status: Option<ThreadStatus>,
        now: i64,
    ) -> Result<(), EditError> {
        saying("line", line, NOTE_MAX)?;
        self.notes.insert(
            conversation.to_string(),
            Note {
                line: one_line(line),
                at: now,
            },
        );
        self.keep_newest_notes();
        self.change_output(conversation, |before| Output { status, ..before });
        Ok(())
    }

    /// Sets one thread's steps, how many are done, or both; new steps start
    /// with none done.
    pub fn set_plan(
        &mut self,
        conversation: &str,
        steps: Option<Vec<String>>,
        done: Option<usize>,
    ) -> Result<(), EditError> {
        if let Some(steps) = &steps {
            if steps.is_empty() {
                return Err(EditError::Empty { field: "steps" });
            }
            if steps.len() > STEPS_MAX {
                return Err(EditError::TooMany {
                    field: "steps",
                    max: STEPS_MAX,
                });
            }
            for step in steps {
                saying("steps", step, STEP_MAX)?;
            }
        }
        if done.is_some_and(|done| done > STEPS_MAX) {
            return Err(EditError::Invalid { field: "done" });
        }
        let steps = steps.map(|steps| steps.iter().map(|step| one_line(step)).collect());
        let next =
            planned(self.plans.get(conversation), steps, done).ok_or(EditError::StepsBeforeDone)?;
        // The newest thread last, so the oldest go first.
        self.plans.put_last(conversation.to_string(), next);
        self.plans.keep_last(NOTES_KEPT);
        Ok(())
    }

    /// Adds files or folders, as what thread `conversation` made when given;
    /// one there already moves to the end.
    pub fn add_files(
        &mut self,
        files: &[ProjectFile],
        conversation: Option<&str>,
    ) -> Result<(), EditError> {
        if files.len() > FILES_AT_ONCE {
            return Err(EditError::TooMany {
                field: "files",
                max: FILES_AT_ONCE,
            });
        }
        let with = |before: &[ProjectFile], kept: usize| {
            let mut all: Vec<ProjectFile> = before
                .iter()
                .filter(|file| !files.iter().any(|one| same_file(file, one)))
                .cloned()
                .chain(files.iter().cloned())
                .collect();
            all.drain(..all.len().saturating_sub(kept));
            all
        };
        self.files = with(&self.files, FILES_KEPT);
        if let Some(conversation) = conversation {
            self.change_output(conversation, |before| Output {
                files: with(&before.files, OUTPUTS_KEPT),
                ..before
            });
        }
        Ok(())
    }

    /// Adds pull requests a thread works on; of those it `opened` it hears.
    pub fn add_pulls(
        &mut self,
        conversation: &str,
        pulls: &[String],
        opened: bool,
    ) -> Result<(), EditError> {
        if pulls.len() > PULLS_KEPT {
            return Err(EditError::TooMany {
                field: "pulls",
                max: PULLS_KEPT,
            });
        }
        if !pulls.iter().all(|url| is_pull_url(url)) {
            return Err(EditError::Invalid { field: "pulls" });
        }
        self.change_output(conversation, |before| {
            let mut all = pull_addresses(&[before.pulls.clone(), pulls.to_vec()].concat());
            all.drain(..all.len().saturating_sub(PULLS_KEPT));
            Output {
                pulls: all,
                ..before
            }
        });
        if opened {
            self.watch = followed(&self.watch, pulls, conversation);
        }
        Ok(())
    }

    /// Adds a line to the shared memory.
    pub fn remember(&mut self, line: &str) -> Result<(), EditError> {
        saying("line", line, MEMORY_LINE_MAX)?;
        let kept = js_trim_end(&self.memory);
        let gap = if kept.is_empty() { "" } else { "\n" };
        let after = format!("{kept}{gap}- {}", one_line(line));
        if utf16_len(&after) > MEMORY_MAX {
            return Err(EditError::MemoryFull);
        }
        self.memory = after;
        Ok(())
    }

    /// Replaces the one place `old` occurs in the shared memory.
    pub fn edit_memory(&mut self, old: &str, new: &str) -> Result<(), EditError> {
        if old.is_empty() {
            return Err(EditError::Empty { field: "old" });
        }
        if self.memory.matches(old).count() != 1 {
            return Err(EditError::OldNotOnce);
        }
        let after = self.memory.replacen(old, new, 1);
        if utf16_len(&after) > MEMORY_MAX {
            return Err(EditError::MemoryFull);
        }
        self.memory = after;
        Ok(())
    }

    /// Writes the memory a person edited from `was`; lines added meanwhile
    /// stay, any other change refuses it.
    pub fn set_memory(&mut self, memory: &str, was: &str) -> Result<(), EditError> {
        at_most("memory", memory, MEMORY_MAX)?;
        at_most("was", was, MEMORY_MAX)?;
        let after = match self.memory.strip_prefix(was) {
            Some(added) => format!("{memory}{added}"),
            None => return Err(EditError::MemoryChanged),
        };
        if utf16_len(&after) > MEMORY_MAX {
            return Err(EditError::MemoryChanged);
        }
        self.memory = after;
        Ok(())
    }

    /// Lets threads run on a machine, changes how, or (none given) no longer
    /// lets them.
    pub fn set_place(&mut self, machine: &str, place: Option<Place>) -> Result<(), EditError> {
        let Some(place) = place else {
            self.places.retain(|one| one.machine != machine);
            return Ok(());
        };
        if place.machine != machine {
            return Err(EditError::PlaceOfOtherMachine);
        }
        at_most("name", &place.name, NAME_MAX)?;
        match self.places.iter_mut().find(|one| one.machine == machine) {
            Some(one) => *one = place,
            None => self.places.push(place),
        }
        Ok(())
    }

    /// Whether threads hear of their pull requests.
    pub fn set_reacts(&mut self, on: bool) {
        self.reacts = on;
    }

    /// What the person decided for review questions, from the next one on.
    pub fn set_reviews(&mut self, reviews: Reviews) {
        self.reviews = reviews;
    }

    /// Keeps `one`, a review answered with its skip; false when that
    /// question was kept already.
    pub fn review_skipped(&mut self, one: SkippedReview) -> bool {
        super::reviews::keep_skipped(&mut self.skipped, one)
    }

    /// Takes a file off the project, its threads' outputs and its pins; the
    /// file itself stays.
    pub fn remove_file(&mut self, file: &ProjectFile) {
        self.files.retain(|one| !same_file(one, file));
        for output in self.outputs.values_mut() {
            output.files.retain(|one| !same_file(one, file));
        }
        let pin = Pin::File { file: file.clone() };
        self.pins.retain(|one| !same_pin(one, &pin));
    }

    /// Pins something, or takes its pin off; pinned again, it moves to the end.
    pub fn set_pin(&mut self, pin: Pin, pinned: bool) {
        self.pins.retain(|one| !same_pin(one, &pin));
        if pinned {
            self.pins.push(pin);
            self.pins.drain(..self.pins.len().saturating_sub(PINS_KEPT));
        }
    }

    /// Adds an empty custom view with id `id`, the last tab.
    pub fn add_view(&mut self, id: &str) -> Result<String, EditError> {
        self.push_view(View {
            id: id.to_string(),
            name: None,
            artifact: None,
        })?;
        Ok(id.to_string())
    }

    /// Changes what is given of a custom view: its name (empty: its
    /// artifact's again), the artifact it shows.
    pub fn set_view(
        &mut self,
        id: &str,
        name: Option<&str>,
        artifact: Option<ViewArtifact>,
    ) -> Result<(), EditError> {
        if let Some(name) = name {
            at_most("name", name, NAME_MAX)?;
        }
        let view = self
            .views
            .iter_mut()
            .find(|one| one.id == id)
            .ok_or(EditError::ViewRemoved)?;
        if let Some(name) = name {
            let named = js_trim(name);
            view.name = (!named.is_empty()).then(|| named.to_string());
        }
        if let Some(artifact) = artifact {
            view.artifact = Some(artifact);
        }
        Ok(())
    }

    /// Removes a custom view; its artifact stays.
    pub fn remove_view(&mut self, id: &str) {
        self.views.retain(|one| one.id != id);
    }

    /// Shows an artifact in the first empty custom view, else in a new one
    /// with id `new_id`; one shown already stays where it is.
    pub fn show_artifact(&mut self, artifact: ViewArtifact, new_id: &str) -> Result<(), EditError> {
        let shows = |view: &View| {
            view.artifact
                .as_ref()
                .is_some_and(|one| one.thing == artifact.thing)
        };
        if self.views.iter().any(shows) {
            return Ok(());
        }
        match self.views.iter_mut().find(|view| view.artifact.is_none()) {
            Some(empty) => {
                empty.artifact = Some(artifact);
                Ok(())
            }
            None => self.push_view(View {
                id: new_id.to_string(),
                name: None,
                artifact: Some(artifact),
            }),
        }
    }

    /// Threads' outputs as they are read: each pull request once.
    pub fn outputs_shown(&self) -> Keyed<Output> {
        outputs_once(&self.outputs)
    }

    /// When a pull request was last asked for.
    pub fn asked_at(&self, url: &str) -> i64 {
        self.pulls.get(url).map_or(0, |seen| seen.at)
    }

    /// What a look at the pull requests threads opened asks GitHub; none
    /// while threads don't follow them, or follow none.
    pub fn pull_look(&self) -> Option<PullLook> {
        if !self.reacts || self.watch.is_empty() {
            return None;
        }
        let written: Vec<String> = self.watch.keys().map(str::to_string).collect();
        let all: Vec<String> = watched_once(&self.watch)
            .keys()
            .map(str::to_string)
            .collect();
        let (over, open): (Vec<String>, Vec<String>) = all
            .iter()
            .cloned()
            .partition(|url| is_done(self.pulls.get(url).map(|seen| &seen.is)));
        let ask = next_asked(&open, |url| self.asked_at(url));
        Some(PullLook {
            all,
            over,
            ask,
            written,
        })
    }

    /// Takes in what GitHub answered for `look` at `at`: follows no more what
    /// is over, was read in vain too often (`missed`, asked of each that
    /// isn't over) or is another one followed under its new address, and
    /// keeps each state read. Answers what is followed no more, for the
    /// caller to forget its count of missed looks.
    pub fn settle_look(
        &mut self,
        look: &PullLook,
        read: &[(String, PullNow)],
        missed: &mut dyn FnMut(&str, &PullState) -> bool,
        at: i64,
    ) -> Vec<String> {
        let mut over = look.over.clone();
        for (url, now) in read {
            let address = now.address.as_deref().unwrap_or(url);
            if is_done(Some(&now.is))
                || missed(url, &now.is)
                || (address != url && look.all.iter().any(|one| one == address))
            {
                over.push(url.clone());
            }
        }
        let twice = look.written.iter().any(|url| !look.all.contains(url));
        if !over.is_empty() || twice {
            let mut once = watched_once(&self.watch);
            once.retain(|url, _| !over.iter().any(|one| one == url));
            self.watch = once;
        }
        self.record_read(read, at);
        over
    }

    /// Which of `now`'s reviews and comments to weigh for the thread that
    /// opened `url`: whether their writer may write to the repository is the
    /// caller's to ask.
    pub fn words_to_weigh(&self, url: &str, now: &PullNow) -> Vec<Word> {
        match self.watch.get(url) {
            Some(before) => new_words(before, now, self.heard(url)),
            None => Vec::new(),
        }
    }

    /// What is news in `now` to the thread that opened `url`; `said` is the
    /// new word of someone who can write to the repository.
    pub fn pull_news_for(&self, url: &str, now: &PullNow, said: Option<&Word>) -> Vec<News> {
        match self.watch.get(url) {
            Some(before) => news_of(url, before, now, said, self.heard(url)),
            None => Vec::new(),
        }
    }

    /// Notes that a thread was told `news`.
    pub fn news_told(&mut self, news: &News) {
        if news.kind == NewsKind::Said {
            let watch = &self.watch;
            self.heard_words.retain(|url, _| watch.contains_key(url));
            self.heard_words
                .insert(news.url.clone(), news.wake.unwrap_or(1));
        }
        if let Some(watched) = self.watch.get(&news.url) {
            let next = told(watched, news);
            self.watch.insert(news.url.clone(), next);
        }
    }

    /// The pull requests threads named whose state is due to be asked for
    /// again at `now` (not asked in the last minute; merged ones stay as they
    /// are), the ones asked longest ago first.
    pub fn refresh_due(&self, now: i64) -> Vec<String> {
        let due: Vec<String> = self
            .named_pulls()
            .into_iter()
            .filter(|url| match self.pulls.get(url) {
                None => true,
                Some(known) => {
                    known.is.state != PullStateKind::Merged && now - known.at >= PULL_LASTS_MS
                }
            })
            .collect();
        next_asked(&due, |url| self.asked_at(url))
    }

    /// Takes in what a refresh read at `now`, and forgets the states of pull
    /// requests no thread names any more.
    pub fn record_refresh(&mut self, read: &[(String, PullNow)], now: i64) {
        let named = self.named_pulls();
        self.pulls
            .retain(|url, _| named.iter().any(|one| one == url));
        self.record_read(read, now);
    }

    /// How often reviews and comments on `url` woke its thread.
    fn heard(&self, url: &str) -> u32 {
        self.heard_words.get(url).copied().unwrap_or(0)
    }

    /// The pull requests threads named, each once, in order.
    fn named_pulls(&self) -> Vec<String> {
        let mut named: Vec<String> = Vec::new();
        for output in self.outputs_shown().values() {
            for url in &output.pulls {
                if !named.contains(url) {
                    named.push(url.clone());
                }
            }
        }
        named
    }

    /// What was `read` at `at`; a read that failed says nothing new, so the
    /// state known before stays.
    fn record_read(&mut self, read: &[(String, PullNow)], at: i64) {
        for (url, now) in read {
            let is = match (now.is.state, self.pulls.get(url)) {
                (PullStateKind::Unknown, Some(before)) => before.is.clone(),
                _ => now.is.clone(),
            };
            self.pulls.insert(url.clone(), PullSeen { is, at });
        }
    }

    /// Changes one thread's outputs, the newest thread last, so the oldest go
    /// first.
    fn change_output(&mut self, conversation: &str, to: impl FnOnce(Output) -> Output) {
        let before = self.outputs.remove(conversation).unwrap_or_default();
        self.outputs.put_last(conversation.to_string(), to(before));
        self.outputs.keep_last(NOTES_KEPT);
    }

    /// Only the newest [`NOTES_KEPT`] notes, the newest first once some go.
    fn keep_newest_notes(&mut self) {
        if self.notes.len() <= NOTES_KEPT {
            return;
        }
        let mut entries = std::mem::take(&mut self.notes).0;
        entries.sort_by_key(|(_, note)| std::cmp::Reverse(note.at));
        entries.truncate(NOTES_KEPT);
        self.notes = Keyed(entries);
    }

    /// `view` as the last tab, refused when there are [`VIEWS_KEPT`].
    fn push_view(&mut self, view: View) -> Result<(), EditError> {
        if !is_view_id(&view.id) {
            return Err(EditError::BadViewId);
        }
        if self.views.len() >= VIEWS_KEPT {
            return Err(EditError::ViewsFull);
        }
        self.views.push(view);
        Ok(())
    }
}

/// The first made of the projects living in a session (ids rise with time),
/// whatever order they come in: a session has one, and where a move or an
/// earlier version left it two, all work with the first.
pub fn first_project<T>(living: &[T], id: impl Fn(&T) -> &str) -> Option<&T> {
    living.iter().min_by(|a, b| id(a).cmp(id(b)))
}

#[cfg(test)]
#[path = "tests/model.rs"]
mod tests;
