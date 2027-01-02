//! `app-update.json`: the six-hour cache of the latest release (or of there
//! being none yet), the "Skip this version" choice and the version whose
//! archive was downloaded for its pseudoconsole, and the blocking check and
//! skip built on it. The file counts only for the repository that wrote it:
//! the original app kept the same file, with its own versions.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

use super::network::fetch_release;
use super::release::{Outcome, Release, decide};
use super::{CURRENT, Problem, REPO, Words};

/// A fresh answer is trusted for six hours.
const TTL_MS: u64 = 6 * 60 * 60 * 1000;

#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Store {
    /// The repository all of the below is about.
    #[serde(default)]
    repo: String,
    #[serde(default)]
    checked_at: u64,
    #[serde(default)]
    latest: Option<Release>,
    #[serde(default)]
    skipped: Option<String>,
    /// The version whose archive was last downloaded whole to bring its
    /// pseudoconsole, whatever came of it.
    #[serde(default)]
    conpty_downloaded: Option<String>,
}

pub(super) fn store_path() -> Option<PathBuf> {
    crate::shared::data_dir::app().map(|dir| dir.join("app-update.json"))
}

fn read_store(path: &Path) -> Store {
    fs::read_to_string(path)
        .ok()
        .and_then(|text| serde_json::from_str::<Store>(&text).ok())
        .filter(|store| store.repo == REPO)
        .unwrap_or_default()
}

fn write_store(path: &Path, store: &Store) -> io::Result<()> {
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir)?;
    }
    let tmp = path.with_extension("json.tmp");
    fs::write(&tmp, serde_json::to_string_pretty(store)? + "\n")?;
    fs::rename(&tmp, path)
}

/// Change what the file holds now: the startup check and the pseudoconsole's
/// repair both write it, at the same time.
fn update_store(path: &Path, change: impl FnOnce(&mut Store)) -> io::Result<()> {
    static WRITING: Mutex<()> = Mutex::new(());
    let _writing = WRITING.lock().unwrap_or_else(PoisonError::into_inner);
    let mut store = read_store(path);
    change(&mut store);
    store.repo = REPO.to_string();
    write_store(path, &store)
}

pub(super) fn conpty_downloaded(path: &Path, version: &str) -> bool {
    read_store(path).conpty_downloaded.as_deref() == Some(version)
}

/// Whether a download could be remembered at all.
pub(super) fn ensure_store_writable(path: &Path) -> io::Result<()> {
    update_store(path, |_| {})
}

pub(super) fn remember_conpty_download(path: &Path, version: &str) -> io::Result<()> {
    update_store(path, |store| {
        store.conpty_downloaded = Some(version.to_string());
    })
}

pub(super) fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

/// The fresh answer the file holds: the latest release, or that there is none.
fn cached(store: &Store, now: u64) -> Option<Option<&Release>> {
    (now.saturating_sub(store.checked_at) < TTL_MS).then_some(store.latest.as_ref())
}

/// Blocking: the startup (cached) or manual (fresh) answer.
pub(super) fn check_blocking(manual: bool, words: &Words) -> Result<Outcome, Problem> {
    check_at(store_path().as_deref(), manual, now_ms(), CURRENT, || {
        fetch_release(words)
    })
}

/// [`check_blocking`] over the file at `path`, asking `fetch` for the latest
/// release when the file can't answer. With none published there is no
/// update, which is remembered as a release is.
fn check_at(
    path: Option<&Path>,
    manual: bool,
    now: u64,
    current: &str,
    fetch: impl FnOnce() -> Result<Option<Release>, Problem>,
) -> Result<Outcome, Problem> {
    let store = path.map(read_store).unwrap_or_default();
    let release = match cached(&store, now).filter(|_| !manual) {
        Some(release) => release.cloned(),
        None => {
            let release = fetch()?;
            if let Some(path) = path {
                let _ = update_store(path, |store| {
                    store.latest = release.clone();
                    store.checked_at = now;
                });
            }
            release
        }
    };
    Ok(match release {
        Some(release) => decide(current, release, store.skipped.as_deref(), manual),
        None => Outcome::UpToDate,
    })
}

pub(super) fn skip_blocking(version: &str, words: &Words) -> io::Result<()> {
    let path = store_path().ok_or_else(|| io::Error::other(words.no_data_dir.clone()))?;
    update_store(&path, |store| store.skipped = Some(version.to_string()))
}

#[cfg(test)]
mod tests {
    use super::super::test_support::{release, temp_dir};
    use super::*;

    #[test]
    fn caches_for_six_hours() {
        let store = Store {
            repo: REPO.into(),
            checked_at: 1_000,
            latest: Some(release("0.2.0")),
            skipped: None,
            conpty_downloaded: None,
        };
        assert!(cached(&store, 1_000 + TTL_MS - 1).is_some());
        assert!(cached(&store, 1_000 + TTL_MS).is_none());
        let dir = temp_dir("store");
        let path = dir.join("app-update.json");
        write_store(&path, &store).unwrap();
        let read = read_store(&path);
        assert_eq!(read.latest, store.latest);
        assert_eq!(read.checked_at, 1_000);
        fs::remove_dir_all(&dir).unwrap();
    }

    const NOW: u64 = 10 * TTL_MS;

    /// A startup check at `NOW` on 0.2.1: its outcome, and whether it asked.
    fn startup(path: &Path, latest: Option<Release>) -> (Result<Outcome, Problem>, bool) {
        let mut asked = false;
        let outcome = check_at(Some(path), false, NOW, "0.2.1", || {
            asked = true;
            Ok(latest)
        });
        (outcome, asked)
    }

    #[test]
    fn no_release_offers_nothing_and_is_not_asked_again_for_six_hours() {
        let dir = temp_dir("store-none");
        let path = dir.join("app-update.json");
        assert_eq!(startup(&path, None), (Ok(Outcome::UpToDate), true));
        assert_eq!(startup(&path, None), (Ok(Outcome::UpToDate), false));
        // A manual check asks again, and is no error either.
        let manual = check_at(Some(&path), true, NOW, "0.2.1", || Ok(None));
        assert_eq!(manual, Ok(Outcome::UpToDate));
        fs::remove_dir_all(&dir).unwrap();
    }

    /// An install of the original app left its answer, skip and download here.
    #[test]
    fn a_cache_from_another_repository_is_ignored() {
        let dir = temp_dir("store-foreign");
        let path = dir.join("app-update.json");
        let latest = serde_json::to_string(&release("9.0.0")).unwrap();
        let fields = format!(
            r#""checkedAt":{NOW},"latest":{latest},"skipped":"9.0.0","conptyDownloaded":"0.2.1""#
        );
        for repo in [
            String::new(),
            r#""repo":"Gentleman-Programming/gentle-shell-gpui","#.to_string(),
        ] {
            let foreign = format!("{{{repo}{fields}}}");
            fs::write(&path, &foreign).unwrap();
            assert!(!conpty_downloaded(&path, "0.2.1"), "{foreign}");
            assert_eq!(
                startup(&path, None),
                (Ok(Outcome::UpToDate), true),
                "{foreign}"
            );
            // Its skip doesn't hide the fork's release of the same version.
            fs::write(&path, &foreign).unwrap();
            assert_eq!(
                startup(&path, Some(release("9.0.0"))),
                (Ok(Outcome::Available(release("9.0.0"))), true),
                "{foreign}"
            );
            // What is saved over it is this repository's.
            assert_eq!(
                startup(&path, None),
                (Ok(Outcome::Available(release("9.0.0"))), false),
                "{foreign}"
            );
        }
        fs::remove_dir_all(&dir).unwrap();
    }

    /// The file of a version from before the download was remembered loads
    /// whole, and remembering one keeps the rest of it.
    #[test]
    fn remembering_a_download_keeps_what_an_older_version_saved() {
        let dir = temp_dir("store-older");
        let path = dir.join("app-update.json");
        let latest = serde_json::to_string(&release("0.2.0")).unwrap();
        let older = format!(
            r#"{{"repo":"aocsa/gentle-shell-gpui","checkedAt":1000,"latest":{latest},"skipped":"0.2.0"}}"#
        );
        fs::write(&path, older).unwrap();
        assert!(!conpty_downloaded(&path, "0.1.41"));
        remember_conpty_download(&path, "0.1.41").unwrap();
        assert!(conpty_downloaded(&path, "0.1.41"));
        let store = read_store(&path);
        assert_eq!(store.checked_at, 1_000);
        assert_eq!(store.latest, Some(release("0.2.0")));
        assert_eq!(store.skipped.as_deref(), Some("0.2.0"));
        fs::remove_dir_all(&dir).unwrap();
    }
}
