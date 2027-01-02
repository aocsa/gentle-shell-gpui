//! What of the projects is the person's own on this computer, saved in the
//! app's folder (`projects.json`), written to a sibling and renamed over so
//! a crash keeps the last whole file: when they last had each thread open,
//! which projects' panels opened once by themselves, the projects taken off
//! the list, the groups folded by hand, the tab each panel shows, and the
//! sessions of each project as the server last listed them.
//!
//! Only the engine changes a project (`docs/projects.md`); none of this is
//! told to it.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

/// The file, in the app's folder.
pub(super) const FILE: &str = "projects.json";

const VERSION: u32 = 1;

/// The tabs of the panel: the three of every project and the gear's page.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Tab {
    #[default]
    Threads,
    Context,
    Machines,
    Settings,
    /// A custom view: which one is [`Own::view`].
    View,
}

impl Tab {
    /// What the automation ids call it (`project-tab-<name>`).
    pub(crate) fn name(self) -> &'static str {
        match self {
            Tab::Threads => "threads",
            Tab::Context => "context",
            Tab::Machines => "machines",
            Tab::Settings => "settings",
            Tab::View => "view",
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct Own {
    version: u32,
    /// By project, then by thread session: its last activity when the person
    /// last had it open (Unix ms).
    seen: BTreeMap<String, BTreeMap<String, i64>>,
    /// The projects whose panel opened by itself once.
    opened: BTreeSet<String>,
    /// The projects taken off the list; their orchestrators list among the
    /// ordinary sessions.
    removed: BTreeSet<String>,
    /// By project, the groups folded or unfolded by hand; resolved threads
    /// and nothing else start folded.
    folds: BTreeMap<String, BTreeMap<String, bool>>,
    /// By project, the tab its panel shows, and the custom view shown.
    tabs: BTreeMap<String, Tab>,
    views: BTreeMap<String, String>,
    /// By project, each artifact as it was when the person last opened it
    /// (its version, else when it was added): "New" goes until it changes.
    artifacts: BTreeMap<String, BTreeMap<String, String>>,
    /// By project, the version of each page the person last had open in a
    /// view: a page changed since waits for a press.
    pages: BTreeMap<String, BTreeMap<String, String>>,
    /// By session, the project the server last listed it in: what keeps
    /// restored tabs of projects out of the workspaces' lists at the start,
    /// before the server lists its projects again.
    known: BTreeMap<String, Known>,
    /// By project of another machine, that machine's key; a project not
    /// here is this computer's.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    machines: BTreeMap<String, String>,
}

/// A session of a project, as last listed.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Known {
    pub(crate) project: String,
    /// Its orchestrator; else one of its threads.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub(crate) orchestrator: bool,
}

impl Own {
    /// What `path` holds; empty when there is none or it can't be read (the
    /// person loses only dots and folds, never work).
    pub(crate) fn read(path: &Path) -> Self {
        std::fs::read_to_string(path)
            .ok()
            .and_then(|text| serde_json::from_str::<Own>(&text).ok())
            .unwrap_or_default()
    }

    /// Written whole beside `path` and renamed over it.
    pub(crate) fn write(&self, path: &Path) -> std::io::Result<()> {
        use std::io::Write as _;
        let mut own = self.clone();
        own.version = VERSION;
        let text = serde_json::to_string_pretty(&own).map_err(std::io::Error::other)?;
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let tmp: PathBuf = path.with_extension("json.tmp");
        let mut options = std::fs::OpenOptions::new();
        options.write(true).create(true).truncate(true);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
        let written = options
            .open(&tmp)
            .and_then(|mut file| {
                file.write_all(text.as_bytes())?;
                file.sync_all()
            })
            .and_then(|()| std::fs::rename(&tmp, path));
        if written.is_err() {
            let _ = std::fs::remove_file(&tmp);
        }
        written
    }

    /// When the person last had the threads of `project` open.
    pub(crate) fn seen(&self, project: &str) -> HashMap<String, i64> {
        self.seen
            .get(project)
            .map(|seen| seen.iter().map(|(k, v)| (k.clone(), *v)).collect())
            .unwrap_or_default()
    }

    /// Notes `thread` of `project` as seen up to `at`; whether that changed.
    pub(crate) fn see(&mut self, project: &str, thread: &str, at: i64) -> bool {
        let seen = self.seen.entry(project.to_string()).or_default();
        if seen.get(thread).is_some_and(|was| *was >= at) {
            return false;
        }
        seen.insert(thread.to_string(), at);
        true
    }

    pub(crate) fn opened(&self, project: &str) -> bool {
        self.opened.contains(project)
    }

    /// Notes that the panel of `project` opened; whether it is the first time.
    pub(crate) fn open(&mut self, project: &str) -> bool {
        self.opened.insert(project.to_string())
    }

    pub(crate) fn removed(&self, project: &str) -> bool {
        self.removed.contains(project)
    }

    /// Takes `project` off the list, or puts it back; whether that changed.
    pub(crate) fn set_removed(&mut self, project: &str, removed: bool) -> bool {
        if removed {
            self.removed.insert(project.to_string())
        } else {
            self.removed.remove(project)
        }
    }

    /// Whether `group` of `project` is folded: as the person left it, else
    /// folded for resolved threads only.
    pub(crate) fn folded(&self, project: &str, group: &str) -> bool {
        self.folds
            .get(project)
            .and_then(|folds| folds.get(group))
            .copied()
            .unwrap_or(group == "resolved")
    }

    pub(crate) fn toggle_fold(&mut self, project: &str, group: &str) {
        let folded = !self.folded(project, group);
        self.folds
            .entry(project.to_string())
            .or_default()
            .insert(group.to_string(), folded);
    }

    pub(crate) fn tab(&self, project: &str) -> Tab {
        self.tabs.get(project).copied().unwrap_or_default()
    }

    pub(crate) fn set_tab(&mut self, project: &str, tab: Tab) -> bool {
        self.tabs.insert(project.to_string(), tab) != Some(tab)
    }

    /// The custom view the panel of `project` shows while on [`Tab::View`].
    pub(crate) fn view(&self, project: &str) -> Option<&str> {
        self.views.get(project).map(String::as_str)
    }

    /// Shows custom view `view` of `project`.
    pub(crate) fn show_view(&mut self, project: &str, view: &str) -> bool {
        let tab = self.set_tab(project, Tab::View);
        self.views
            .insert(project.to_string(), view.to_string())
            .as_deref()
            != Some(view)
            || tab
    }

    /// How artifact `id` of `project` was when last opened.
    pub(crate) fn artifact_seen(&self, project: &str, id: &str) -> Option<&str> {
        self.artifacts.get(project)?.get(id).map(String::as_str)
    }

    /// Notes artifact `id` of `project` opened as `mark`; whether that changed.
    pub(crate) fn see_artifact(&mut self, project: &str, id: &str, mark: &str) -> bool {
        let seen = self.artifacts.entry(project.to_string()).or_default();
        seen.insert(id.to_string(), mark.to_string()).as_deref() != Some(mark)
    }

    /// The version of page `id` of `project` last had open in a view.
    pub(crate) fn page_opened(&self, project: &str, id: &str) -> Option<&str> {
        self.pages.get(project)?.get(id).map(String::as_str)
    }

    pub(crate) fn open_page(&mut self, project: &str, id: &str, version: &str) -> bool {
        let pages = self.pages.entry(project.to_string()).or_default();
        pages.insert(id.to_string(), version.to_string()).as_deref() != Some(version)
    }

    /// The project session `session` was last listed in.
    pub(crate) fn known(&self, session: &str) -> Option<&Known> {
        self.known.get(session)
    }

    /// Every session of a project, as last listed.
    pub(crate) fn all_known(&self) -> &BTreeMap<String, Known> {
        &self.known
    }

    /// Keeps `known` as the sessions of the projects; whether that changed.
    pub(crate) fn set_known(&mut self, known: BTreeMap<String, Known>) -> bool {
        if self.known == known {
            return false;
        }
        self.known = known;
        true
    }

    /// The machine `project` is on, as last listed: `THIS_MACHINE` for this
    /// computer's.
    pub(crate) fn machine_of(&self, project: &str) -> &str {
        self.machines
            .get(project)
            .map_or(gentle_core::remote_machines::THIS_MACHINE, String::as_str)
    }

    /// Notes that `project` is on `machine`; whether that changed.
    pub(crate) fn set_machine(&mut self, project: &str, machine: &str) -> bool {
        if machine == gentle_core::remote_machines::THIS_MACHINE {
            self.machines.remove(project).is_some()
        } else {
            self.machines
                .insert(project.to_string(), machine.to_string())
                .as_deref()
                != Some(machine)
        }
    }

    /// Forgets what was kept of the projects of `machine` that are gone from
    /// its server; those of other machines stay.
    pub(crate) fn keep_only<'a>(
        &mut self,
        machine: &str,
        living: impl Iterator<Item = &'a str>,
    ) -> bool {
        let living: BTreeSet<&str> = living.collect();
        let before = self.clone();
        let keeps = |id: &str| living.contains(id) || before.machine_of(id) != machine;
        self.seen.retain(|id, _| keeps(id));
        self.opened.retain(|id| keeps(id));
        self.removed.retain(|id| keeps(id));
        self.folds.retain(|id, _| keeps(id));
        self.tabs.retain(|id, _| keeps(id));
        self.views.retain(|id, _| keeps(id));
        self.artifacts.retain(|id, _| keeps(id));
        self.pages.retain(|id, _| keeps(id));
        self.known.retain(|_, known| keeps(&known.project));
        self.machines.retain(|id, _| keeps(id));
        *self != before
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_reads_back_what_it_wrote_and_starts_empty_without_a_file() {
        let dir = crate::TestDir::new();
        let path = dir.0.join("projects.json");
        assert_eq!(Own::read(&path), Own::default());
        let mut own = Own::default();
        assert!(own.see("p1", "t1", 5));
        assert!(!own.see("p1", "t1", 4), "never back in time");
        assert!(own.open("p1"));
        assert!(!own.open("p1"));
        assert!(own.set_removed("p2", true));
        own.toggle_fold("p1", "working");
        own.toggle_fold("p1", "resolved");
        assert!(own.set_tab("p1", Tab::Context));
        own.write(&path).unwrap();
        let back = Own::read(&path);
        assert_eq!(back.seen("p1").get("t1"), Some(&5));
        assert!(back.opened("p1") && back.removed("p2"));
        assert!(back.folded("p1", "working"));
        assert!(!back.folded("p1", "resolved"));
        assert!(back.folded("p9", "resolved") && !back.folded("p9", "idle"));
        assert_eq!(back.tab("p1"), Tab::Context);
        assert!(!path.with_extension("json.tmp").exists());
    }

    /// A file without machines is this computer's; a machine's list
    /// forgets only that machine's projects.
    #[test]
    fn each_machine_forgets_only_its_own_projects() {
        let dir = crate::TestDir::new();
        let path = dir.0.join("projects.json");
        std::fs::write(&path, r#"{"version":1,"opened":["p1"]}"#).unwrap();
        let mut own = Own::read(&path);
        assert_eq!(
            own.machine_of("p1"),
            gentle_core::remote_machines::THIS_MACHINE
        );
        assert!(own.set_machine("p2", "ssh://far"));
        assert!(own.open("p2"));
        assert!(!own.keep_only("ssh://far", ["p2"].into_iter()));
        assert!(own.keep_only("ssh://far", std::iter::empty()));
        assert!(own.opened("p1") && !own.opened("p2"));
        assert!(own.open("p2") && own.set_machine("p2", "ssh://far"));
        assert!(own.keep_only(
            gentle_core::remote_machines::THIS_MACHINE,
            std::iter::empty()
        ));
        assert!(!own.opened("p1") && own.opened("p2"));
        own.write(&path).unwrap();
        assert_eq!(Own::read(&path).machine_of("p2"), "ssh://far");
    }

    #[test]
    fn a_broken_file_is_an_empty_start() {
        let dir = crate::TestDir::new();
        let path = dir.0.join("projects.json");
        std::fs::write(&path, "{not json").unwrap();
        assert_eq!(Own::read(&path), Own::default());
    }
}
