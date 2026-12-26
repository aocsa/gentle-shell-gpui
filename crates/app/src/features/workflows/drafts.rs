//! Goals, answers and notes written and not sent yet, kept in a small file
//! of the app's folder that only its user reads, so that closing a tab or
//! the app loses none. Never logged.
use crate::shared::data_dir;
use gpui_kit::{App, Global, Task};
use std::path::{Path, PathBuf};
use std::time::Duration;

/// The most drafts kept, and of their text; the oldest go first.
const MOST: usize = 200;
const BYTES: usize = 256 * 1024;

/// The machine (empty: this computer), the run or the form, and what of it.
pub type Key = [String; 3];

#[derive(Default)]
struct Drafts {
    file: Option<PathBuf>,
    /// Oldest first.
    all: Vec<(Key, String)>,
    writing: Option<Task<()>>,
}

impl Global for Drafts {}

fn drafts(cx: &mut App) -> &mut Drafts {
    if !cx.has_global::<Drafts>() {
        let file = data_dir::app().map(|dir| dir.join("workflow-drafts.json"));
        open(file, cx);
    }
    cx.global_mut::<Drafts>()
}

/// Read the drafts of `file`, where they are kept from now on.
pub fn open(file: Option<PathBuf>, cx: &mut App) {
    let all = file
        .as_ref()
        .and_then(|file| std::fs::read(file).ok())
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default();
    let first = !cx.has_global::<Drafts>();
    cx.set_global(Drafts {
        file,
        all,
        writing: None,
    });
    if first {
        // What was typed last is written before the app ends.
        cx.on_app_quit(|cx| {
            let drafts = cx.global_mut::<Drafts>();
            drafts.writing = None;
            if let Some(file) = &drafts.file {
                _ = write(file, &drafts.all);
            }
            async {}
        })
        .detach();
    }
}

pub fn get(key: &Key, cx: &mut App) -> Option<String> {
    let found = drafts(cx).all.iter().find(|(at, _)| at == key);
    found.map(|(_, text)| text.clone())
}

/// Keep `text` for `key`; blank text keeps nothing.
pub fn set(key: Key, text: &str, cx: &mut App) {
    let drafts = drafts(cx);
    let before = drafts.all.len();
    drafts.all.retain(|(at, _)| at != &key);
    let blank = text.trim().is_empty();
    if blank && drafts.all.len() == before {
        return;
    }
    if !blank && text.len() <= BYTES {
        drafts.all.push((key, text.to_owned()));
    }
    let mut kept: usize = drafts.all.iter().map(|(_, text)| text.len()).sum();
    while drafts.all.len() > MOST || kept > BYTES {
        kept -= drafts.all.remove(0).1.len();
    }
    save(cx);
}

/// Forget the drafts of `run` for which `gone` says so.
pub fn forget(machine: &str, run: &str, gone: impl Fn(&str) -> bool, cx: &mut App) {
    let drafts = drafts(cx);
    let before = drafts.all.len();
    drafts
        .all
        .retain(|([m, r, what], _)| m != machine || r != run || !gone(what));
    if drafts.all.len() != before {
        save(cx);
    }
}

/// Written off the UI thread, once typing pauses.
fn save(cx: &mut App) {
    let drafts = cx.global::<Drafts>();
    let Some(file) = drafts.file.clone() else {
        return;
    };
    let all = drafts.all.clone();
    let executor = cx.background_executor().clone();
    let writing = cx.background_executor().spawn(async move {
        executor.timer(Duration::from_millis(300)).await;
        _ = write(&file, &all);
    });
    cx.global_mut::<Drafts>().writing = Some(writing);
}

/// Beside the file and renamed over it, private to the user.
fn write(file: &Path, all: &[(Key, String)]) -> std::io::Result<()> {
    use std::io::Write as _;
    if let Some(dir) = file.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let json = serde_json::to_vec(all).map_err(std::io::Error::other)?;
    let beside = file.with_extension("json.tmp");
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    options.open(&beside)?.write_all(&json)?;
    std::fs::rename(&beside, file)
}
