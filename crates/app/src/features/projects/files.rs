//! Where a project's file is read and opened. In a project's data, machine
//! `local` ([`super::HOME`]) is the project's own machine: this computer's
//! path for a project of this computer, else the project's machine, read
//! over its link and opened read there as the Files panel opens one. A file
//! of yet another machine (an old project's thread elsewhere) is only named.

use std::path::{Path, PathBuf};

use gpui_kit::*;

use super::previews::{Look, Said};
use crate::features::backend::Folder;
use crate::features::remote::{self, Runner};
use crate::shared::language;

/// Where a project's file is read.
#[derive(Clone)]
pub(crate) enum Source {
    /// This computer: its own path.
    Here,
    /// The project's machine, over its link.
    There(Runner),
    /// Another machine than the project's: named, never read or opened.
    Elsewhere,
}

impl Source {
    /// Whether the file is read and opened: on this computer or the
    /// project's machine.
    pub(crate) fn shows(&self) -> bool {
        !matches!(self, Source::Elsewhere)
    }
}

/// Where the file `project` says is at `machine` is read.
pub(crate) fn source(project: &str, machine: &str, cx: &App) -> Source {
    if super::is_here(project, machine, cx) {
        return Source::Here;
    }
    if machine != super::HOME {
        return Source::Elsewhere;
    }
    super::get(cx)
        .and_then(|projects| projects.machine_of(project))
        .and_then(|key| remote::machine_folder(key, "/", cx))
        .and_then(|folder| folder.machine().cloned())
        .map_or(Source::Elsewhere, Source::There)
}

/// Why nothing is added to `project` now: its machine can't be reached.
pub(crate) fn unreached(project: &str, cx: &App) -> String {
    let name = super::get(cx)
        .and_then(|projects| projects.machine_of(project))
        .map(|machine| remote::machine_name(machine, cx))
        .unwrap_or_default();
    language::text(cx, "workspace.machines.not_connected").replace("{}", &name)
}

/// Open `path`, a file of `project`'s machine that `runner` reaches, in its
/// own tab, read there: from the project's folder, as the Files panel opens
/// one.
pub(crate) fn open_there(
    runner: &Runner,
    project: &str,
    path: &str,
    window: &mut Window,
    cx: &mut App,
) {
    let folder = super::get(cx)
        .and_then(|projects| projects.view(project))
        .map(|view| view.folder.clone())
        .filter(|folder| !folder.is_empty())
        .or_else(|| Some(Path::new(path).parent()?.to_string_lossy().into_owned()))
        .unwrap_or_default();
    let open = remote::OpenFile {
        root: Folder::on(runner.clone(), folder),
        path: PathBuf::from(path),
    };
    window.dispatch_action(Box::new(open), cx);
}

/// What is said of `look`, read where `from` says, in words with its
/// machine's name: offline, a read that didn't work, too large. None while
/// it shows as it is, and for this computer's files.
pub(crate) fn said(from: &Source, look: Option<&Look>, cx: &App) -> Option<String> {
    words(from, look?.said?, cx)
}

/// `said` of a file read where `from` says, in words with its machine's
/// name; none for this computer's files.
pub(crate) fn words(from: &Source, said: Said, cx: &App) -> Option<String> {
    let Source::There(runner) = from else {
        return None;
    };
    let key = match said {
        Said::Offline => "projects.file_offline",
        Said::Failed => "projects.file_failed",
        Said::TooLarge => "projects.file_too_large",
    };
    Some(language::text(cx, key).replace("{}", runner.name()))
}
