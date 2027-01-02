//! Following the pull requests threads open (`docs/projects.md`), ported
//! from the original's `src/pull-requests/pulls.ts` and `watch.ts`, and the
//! pull requests part of its `server.ts` (MIT, Ben Vinegar). The rules are
//! `gentle_core::projects::pulls` and the record's (`Project::pull_look`,
//! `settle_look`, `refresh_due`…); here is what runs `gh` and when.

use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

use gentle_core::projects::model::News;
use gentle_core::projects::pulls::{
    GH_AT_ONCE, GH_OUTPUT_MAX, GH_PLACES, GH_TIMEOUT_MS, MAY_WRITE_KEPT, MAY_WRITE_MS, PullNow,
    WATCH_EVERY_MS, WRITERS_ASKED, Word, is_missed, may_write, missed_after, news_request_id,
    news_text, permission_args, permission_path, pull_now, pull_view_args, signed_in,
    signed_in_args, unknown_pull,
};
use pi_rpc::remote::relay::Exec;

use super::runs::{ENGINE, send};
use super::store::{Delivery, From, Input, Kind};
use super::{Projects, apart, engine, now};
use crate::host::Server;

/// Where `gh` is looked for, in order.
pub struct Gh {
    places: Vec<String>,
}

impl Gh {
    /// As the server finds programs: on the login PATH (so a test puts its
    /// own first there), then where installers put it.
    pub fn found() -> Self {
        Self {
            places: GH_PLACES.iter().map(|place| place.to_string()).collect(),
        }
    }

    /// At `program` alone, for a test (they run a script, on Unix only).
    #[cfg(all(test, unix))]
    pub fn at(program: &std::path::Path) -> Self {
        Self {
            places: vec![program.display().to_string()],
        }
    }
}

/// What the watch keeps while the server runs; a restart begins anew.
#[derive(Default)]
pub(crate) struct Watching {
    /// How many looks in a row found nothing of a followed pull request, by
    /// project and address.
    missed: Mutex<HashMap<(String, String), u32>>,
    /// The projects being refreshed because someone looks, and those being
    /// looked at by the watch: once at a time for each.
    refreshing: Mutex<HashSet<String>>,
    looking: Mutex<HashSet<String>>,
    /// What GitHub said of who may write where, the oldest first: path,
    /// whether they may, and until when that holds.
    may_write: Mutex<Vec<(String, bool, i64)>>,
    /// The watch runs.
    started: AtomicBool,
}

/// How many `gh` run now, for all projects together: each is a program
/// started and a request to GitHub.
static RUNNING: Mutex<usize> = Mutex::new(0);
static FREED: Condvar = Condvar::new();

/// A place among the [`GH_AT_ONCE`] that run: it goes to the next in line
/// when dropped.
struct Slot;

impl Slot {
    fn take() -> Self {
        let mut running = RUNNING.lock().unwrap();
        while *running >= GH_AT_ONCE {
            running = FREED.wait(running).unwrap();
        }
        *running += 1;
        Slot
    }
}

impl Drop for Slot {
    fn drop(&mut self) {
        *RUNNING.lock().unwrap() -= 1;
        FREED.notify_one();
    }
}

/// What `gh` prints for `args`, within `timeout_ms`; none where it is
/// missing or fails, prints too much, or runs past its time.
pub fn run_gh(gh: &Gh, args: &[String], timeout_ms: u64) -> Option<String> {
    let _slot = Slot::take();
    let cwd = std::env::temp_dir();
    for program in &gh.places {
        let exec = Exec {
            cwd: cwd.display().to_string(),
            argv: std::iter::once(program).chain(args).cloned().collect(),
            // Never a question nobody can answer.
            env: vec![("GH_PROMPT_DISABLED".into(), "1".into())],
            timeout_ms: Some(timeout_ms),
        };
        match crate::exec::run(&exec, || false) {
            Err(error) if error.starts_with("program not found") => continue,
            Ok(ran)
                if ran.code == Some(0) && !ran.truncated && ran.stdout.len() <= GH_OUTPUT_MAX =>
            {
                return Some(ran.stdout);
            }
            _ => return None,
        }
    }
    None
}

/// The address of the pull request of the branch checked out in `cwd`, as
/// GitHub says it: for a `gh pr create` a kill cut before its answer was
/// kept anywhere.
pub fn branch_pull(cwd: &std::path::Path) -> Option<String> {
    let gh = Gh::found();
    let _slot = Slot::take();
    let args = ["pr", "view", "--json", "url"];
    for program in &gh.places {
        let exec = Exec {
            cwd: cwd.display().to_string(),
            argv: std::iter::once(program.as_str())
                .chain(args)
                .map(str::to_string)
                .collect(),
            env: vec![("GH_PROMPT_DISABLED".into(), "1".into())],
            timeout_ms: Some(GH_TIMEOUT_MS),
        };
        match crate::exec::run(&exec, || false) {
            Err(error) if error.starts_with("program not found") => continue,
            Ok(ran) if ran.code == Some(0) && !ran.truncated => {
                let answer: serde_json::Value = serde_json::from_str(&ran.stdout).ok()?;
                return answer["url"]
                    .as_str()
                    .and_then(gentle_core::projects::pulls::pull_address);
            }
            _ => return None,
        }
    }
    None
}

fn gh_answer(gh: &Gh, args: &[String]) -> Option<String> {
    run_gh(gh, args, GH_TIMEOUT_MS)
}

/// The states of the pull requests at `urls`: unknown for any the reader
/// didn't write or can't read, and none at all while nobody is signed in or
/// GitHub is out of reach.
pub fn read_pulls(gh: &Gh, urls: &[String]) -> Vec<(String, PullNow)> {
    if urls.is_empty() {
        return Vec::new();
    }
    let Some(reader) = gh_answer(gh, &signed_in_args())
        .as_deref()
        .and_then(signed_in)
    else {
        return Vec::new();
    };
    std::thread::scope(|scope| {
        let reading: Vec<_> = urls
            .iter()
            .map(|url| {
                let reader = &reader;
                scope.spawn(move || {
                    let answer = gh_answer(gh, &pull_view_args(url));
                    let now = answer.map_or_else(unknown_pull, |text| pull_now(&text, reader));
                    (url.clone(), now)
                })
            })
            .collect();
        reading
            .into_iter()
            .filter_map(|read| read.join().ok())
            .collect()
    })
}

/// The newest of `words` on the pull request at `url` by someone who can
/// write to its repository. GitHub tells that only someone who can write
/// there too, so there is none in a repository where the reader can't.
fn word_of_writer(watching: &Watching, gh: &Gh, url: &str, words: &[Word]) -> Option<Word> {
    for word in words.iter().take(WRITERS_ASKED) {
        let path = permission_path(url, &word.by)?;
        let known = watching
            .may_write
            .lock()
            .unwrap()
            .iter()
            .find(|(one, _, until)| *one == path && *until >= now())
            .map(|(_, may, _)| *may);
        let may = match known {
            Some(may) => may,
            None => {
                // What GitHub said is kept; a failed question is asked again.
                let Some(answer) = gh_answer(gh, &permission_args(&path)) else {
                    continue;
                };
                let may = may_write(Some(&answer));
                let mut cache = watching.may_write.lock().unwrap();
                cache.retain(|(one, ..)| *one != path);
                cache.push((path, may, now() + MAY_WRITE_MS));
                let over = cache.len().saturating_sub(MAY_WRITE_KEPT);
                cache.drain(..over);
                may
            }
        };
        if may {
            return Some(word.clone());
        }
    }
    None
}

/// One look at project `id`'s followed pull requests: what is news to their
/// threads, and whether what is known of them changed.
fn look(engine: &Projects, gh: &Gh, id: &str) -> (Vec<News>, bool) {
    let look = {
        let inner = engine.inner.lock().unwrap();
        let Some(at) = inner.project(id) else {
            return (Vec::new(), false);
        };
        inner.projects[at].record.pull_look()
    };
    let Some(look) = look else {
        return (Vec::new(), false);
    };
    let read = read_pulls(gh, &look.ask);
    let at = now();
    let changed = {
        let mut inner = engine.inner.lock().unwrap();
        let Some(project) = inner.project(id) else {
            return (Vec::new(), false);
        };
        let before = inner.projects[project].record.clone();
        let mut missed = engine.pulls.missed.lock().unwrap();
        let mut counted = |url: &str, is: &gentle_core::projects::model::PullState| {
            let key = (id.to_string(), url.to_string());
            let times = missed_after(missed.get(&key).copied().unwrap_or(0), is);
            if times == 0 {
                missed.remove(&key);
            } else {
                missed.insert(key, times);
            }
            is_missed(times)
        };
        let over = inner.projects[project]
            .record
            .settle_look(&look, &read, &mut counted, at);
        for url in over {
            missed.remove(&(id.to_string(), url));
        }
        drop(missed);
        let changed = inner.projects[project].record != before;
        if changed {
            inner.touch(project, true);
        }
        changed
    };
    if changed {
        engine.persist(id);
    }
    let mut news = Vec::new();
    // Following turned off while GitHub was read: what it found wakes nobody.
    let reacts = {
        let inner = engine.inner.lock().unwrap();
        inner
            .project(id)
            .is_some_and(|at| inner.projects[at].record.reacts)
    };
    if !reacts {
        return (news, changed);
    }
    for (url, now) in &read {
        let words = {
            let inner = engine.inner.lock().unwrap();
            let Some(at) = inner.project(id) else {
                break;
            };
            inner.projects[at].record.words_to_weigh(url, now)
        };
        let said = word_of_writer(&engine.pulls, gh, url, &words);
        let inner = engine.inner.lock().unwrap();
        let Some(at) = inner.project(id) else {
            break;
        };
        news.extend(
            inner.projects[at]
                .record
                .pull_news_for(url, now, said.as_ref()),
        );
    }
    (news, changed)
}

/// What a look finds of project `id`'s followed pull requests that is news
/// to their threads (the original's `pullNews`).
#[cfg(all(test, unix))]
pub fn pull_news(engine: &Projects, gh: &Gh, id: &str) -> Vec<News> {
    look(engine, gh, id).0
}

/// Notes that the thread of `news` in project `id` is told it (the
/// original's `newsTold`): a `pull` delivery, saved with it, that starts a
/// turn and comes into its run; a resolved thread is left alone. The
/// delivery's id is the news' own, so the same news again is taken once.
/// The session it goes to.
pub fn news_told(engine: &Projects, id: &str, news: &News) -> Option<String> {
    let mut inner = engine.inner.lock().unwrap();
    let at = inner.project(id)?;
    let project = &mut inner.projects[at];
    // Nobody hears of pull requests while following is off.
    if !project.record.reacts {
        return None;
    }
    let open = project
        .threads
        .iter()
        .any(|thread| thread.session == news.conversation && !thread.archived);
    let mut new = false;
    let told = open.then(|| {
        let delivery = news_request_id(news);
        if !project.deliveries.iter().any(|one| one.id == delivery) {
            new = true;
            let text = news_text(news);
            let thread = project
                .member_mut(&news.conversation)
                .expect("a thread of it");
            thread.came_in(Input::Words {
                from: From::Engine,
                words: text.clone(),
            });
            project.deliveries.push(Delivery {
                id: delivery,
                to: news.conversation.clone(),
                kind: Kind::Pull,
                from: ENGINE.into(),
                session: Some(news.conversation.clone()),
                text,
                outcome: None,
                turn: true,
            });
        }
        news.conversation.clone()
    });
    project.record.news_told(news);
    if new {
        inner.came(&news.conversation);
    }
    inner.touch(at, true);
    told
}

/// [`news_told`], saved, and sent.
fn tell(server: &Arc<Server>, id: &str, news: &News) {
    let to = news_told(&server.projects, id, news);
    server.projects.persist(id);
    engine::changed(server, id);
    if let Some(to) = to {
        send(server, &to, false);
    }
}

/// Reads the states of project `id`'s pull requests due again (the
/// original's `refreshPulls`): false when a refresh of it runs already, or
/// none is due.
pub fn refresh_now(engine: &Projects, gh: &Gh, id: &str) -> bool {
    if !engine
        .pulls
        .refreshing
        .lock()
        .unwrap()
        .insert(id.to_string())
    {
        return false;
    }
    let read = refreshed(engine, gh, id);
    engine.pulls.refreshing.lock().unwrap().remove(id);
    read
}

fn refreshed(engine: &Projects, gh: &Gh, id: &str) -> bool {
    let at = now();
    let due = {
        let inner = engine.inner.lock().unwrap();
        let Some(project) = inner.project(id) else {
            return false;
        };
        inner.projects[project].record.refresh_due(at)
    };
    if due.is_empty() {
        return false;
    }
    let read = read_pulls(gh, &due);
    {
        let mut inner = engine.inner.lock().unwrap();
        let Some(project) = inner.project(id) else {
            return false;
        };
        inner.projects[project].record.record_refresh(&read, at);
        inner.touch(project, true);
    }
    engine.persist(id);
    true
}

/// One look at every project's pull requests, each on a thread of its own:
/// a slow one delays no other, and one still looked at is left until the
/// next pass.
pub fn pass(server: &Arc<Server>, gh: &Arc<Gh>) {
    let ids: Vec<String> = {
        let inner = server.projects.inner.lock().unwrap();
        inner
            .projects
            .iter()
            .filter(|project| project.record.pull_look().is_some())
            .map(|project| project.id.clone())
            .collect()
    };
    for id in ids {
        if !server
            .projects
            .pulls
            .looking
            .lock()
            .unwrap()
            .insert(id.clone())
        {
            continue;
        }
        let (server, gh) = (server.clone(), gh.clone());
        apart("project-pulls-look", move || {
            let (news, changed) = look(&server.projects, &gh, &id);
            for one in &news {
                tell(&server, &id, one);
            }
            if changed && news.is_empty() {
                engine::changed(&server, &id);
            }
            server.projects.pulls.looking.lock().unwrap().remove(&id);
        });
    }
}

/// How often GitHub is asked: `GENTLE_PROJECTS_WATCH_MS`, for tests.
fn every() -> Duration {
    let ms = std::env::var("GENTLE_PROJECTS_WATCH_MS")
        .ok()
        .and_then(|ms| ms.parse::<u64>().ok())
        .filter(|ms| *ms > 0)
        .unwrap_or(WATCH_EVERY_MS as u64);
    Duration::from_millis(ms)
}

/// Pull requests `urls` a thread of project `project` opened, followed from
/// here on (`Project::add_pulls`): the watch asks `gh` whether the
/// signed-in account wrote them at its next look, as the original does.
pub fn follow_later(server: &Arc<Server>, _project: &str, _urls: &[String]) {
    watch(server);
}

/// `project_refresh_pulls`: read the pull requests of project `project`
/// again now, on a thread of its own; who asked is told of the change.
pub fn refresh(server: &Arc<Server>, project: &str) -> Result<(), String> {
    let (server, id) = (server.clone(), project.to_string());
    apart("project-pulls-refresh", move || {
        if refresh_now(&server.projects, &Gh::found(), &id) {
            engine::changed(&server, &id);
        }
    });
    Ok(())
}

/// Watches the pull requests threads opened, every [`WATCH_EVERY_MS`],
/// whether or not anyone looks, on a thread of its own; once.
pub fn watch(server: &Arc<Server>) {
    if server.projects.pulls.started.swap(true, Ordering::SeqCst) {
        return;
    }
    let server = Arc::downgrade(server);
    let every = every();
    apart("project-pulls", move || {
        let gh = Arc::new(Gh::found());
        loop {
            std::thread::sleep(every);
            let Some(server) = server.upgrade() else {
                return;
            };
            pass(&server, &gh);
        }
    });
}

#[cfg(all(test, unix))]
#[path = "tests/pulls.rs"]
mod tests;
