//! The workflow service of this machine, when nobody started it: `gw install`
//! leaves a program that starts it, and a request that found nothing to talk
//! to runs that program once. Called only from the background executor.
use super::Error;
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, mpsc};
use std::time::{Duration, Instant};

/// What this app needs the service to offer (its `service.status` `api`).
const NEEDED: u64 = 1;
/// After a start that failed, requests say why instead of trying again at once.
const AGAIN: Duration = Duration::from_secs(10);
/// The program itself gives up after 20 s.
const PATIENCE: Duration = Duration::from_secs(if cfg!(test) { 2 } else { 30 });

/// What the person is told about the service of this machine.
#[derive(Clone, Debug, PartialEq)]
pub enum Engine {
    Starting,
    /// Running, with the build it says it is.
    Ready(String),
    /// Running, but from before what this app needs.
    Older,
    /// Running, but its agents have no model: why, if that is known.
    SignedOut(String),
    /// Not reached: the failed request says why.
    Away,
}

/// How the service is, asking it, which starts it where it can be started.
#[cfg(not(test))]
pub fn engine() -> Engine {
    state(|method| super::call(method, json!({})))
}

/// Whether the next request will have to start the service, which takes a
/// moment.
#[cfg(not(test))]
pub fn asleep() -> bool {
    super::home().is_ok_and(|home| sleeps(&home))
}

fn sleeps(home: &Path) -> bool {
    !answers(home) && program().is_some_and(|file| file.is_file())
}

fn answers(home: &Path) -> bool {
    std::os::unix::net::UnixStream::connect(home.join("workflow.sock")).is_ok()
}

fn state(ask: impl Fn(&str) -> Result<Value, Error>) -> Engine {
    let build = match ask("service.status") {
        Ok(status) if status["api"].as_u64() >= Some(NEEDED) => {
            status["build"].as_str().unwrap_or_default().to_owned()
        }
        Ok(_) | Err(Error::Service(_)) => return Engine::Older,
        Err(_) => return Engine::Away,
    };
    match ask("models.list") {
        Ok(list) if list["models"].as_array().is_some_and(Vec::is_empty) => {
            Engine::SignedOut(String::new())
        }
        Err(Error::Service(why)) => Engine::SignedOut(why),
        // It answered a moment ago: what came after is no reason to worry anyone.
        _ => Engine::Ready(build),
    }
}

/// The program `gw install` writes.
#[cfg(not(test))]
fn program() -> Option<PathBuf> {
    let home = dirs::home_dir()?;
    Some(home.join(".local/share/gentle-workflows/engine"))
}

#[cfg(test)]
thread_local!(static PROGRAM: std::cell::RefCell<Option<PathBuf>> = const { std::cell::RefCell::new(None) });
#[cfg(test)]
fn program() -> Option<PathBuf> {
    PROGRAM.with_borrow(Clone::clone)
}

/// Start the service of `home`. Waiting requests share one start. `Offline`:
/// there is nothing here to start.
pub(super) fn start(home: &Path) -> Result<(), Error> {
    // When the last start of each home failed, and why.
    static FAILED: Mutex<BTreeMap<PathBuf, (Instant, String)>> = Mutex::new(BTreeMap::new());
    let program = program()
        .filter(|file| file.is_file())
        .ok_or(Error::Offline)?;
    let mut failed = FAILED.lock().unwrap_or_else(|e| e.into_inner());
    // Another request started it while this one waited.
    if answers(home) {
        return Ok(());
    }
    if let Some((at, why)) = failed.get(home)
        && at.elapsed() < AGAIN
    {
        return Err(Error::Start(why.clone()));
    }
    let mut command = std::process::Command::new(program);
    command
        .arg("start")
        // A window has a shorter PATH than the person's terminal.
        .env("PATH", pi_rpc::child_path())
        .env("GENTLE_WORKFLOWS_HOME", home)
        .stdin(std::process::Stdio::null());
    // Others wait for this one: it must end, whatever the program does.
    let (done, ended) = mpsc::channel();
    std::thread::spawn(move || _ = done.send(command.output()));
    let why = match ended.recv_timeout(PATIENCE) {
        Ok(Ok(out)) if out.status.success() => {
            failed.remove(home);
            return Ok(());
        }
        Ok(Ok(out)) => {
            let said = String::from_utf8_lossy(&out.stderr);
            match said.trim().lines().last() {
                Some(line) => line.to_owned(),
                None => out.status.to_string(),
            }
        }
        Ok(Err(error)) => error.to_string(),
        Err(_) => format!("no answer in {} s", PATIENCE.as_secs()),
    };
    failed.insert(home.to_owned(), (Instant::now(), why.clone()));
    Err(Error::Start(why))
}

#[cfg(test)]
mod tests {
    use super::super::unix::{send, send_all};
    use super::*;
    use std::io::{BufRead, BufReader, Write};
    use std::os::unix::{
        fs::{DirBuilderExt, PermissionsExt},
        net::UnixListener,
    };

    /// A private home, and a program there that runs `script`.
    fn place(name: &str, script: &str) -> crate::TestDir {
        let path = PathBuf::from(format!("/tmp/gwe-{name}-{}", std::process::id()));
        std::fs::DirBuilder::new()
            .mode(0o700)
            .create(&path)
            .unwrap();
        let program = path.join("engine");
        std::fs::write(&program, format!("#!/bin/sh\n{script}\n")).unwrap();
        std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
        PROGRAM.set(Some(program));
        crate::TestDir(path)
    }

    /// Answers every request with its method, from where the program puts the
    /// socket; the methods it was asked for.
    fn service(home: &Path) -> std::sync::Arc<Mutex<Vec<String>>> {
        let listener = UnixListener::bind(home.join("ready.sock")).unwrap();
        let heard = std::sync::Arc::new(Mutex::new(Vec::new()));
        let seen = heard.clone();
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let mut stream = stream.unwrap();
                let mut line = String::new();
                BufReader::new(stream.try_clone().unwrap())
                    .read_line(&mut line)
                    .unwrap();
                // Only looked whether somebody is there.
                let Ok(asked) = serde_json::from_str::<Value>(&line) else {
                    continue;
                };
                let method = asked["method"].as_str().unwrap().to_owned();
                let reply = json!({"jsonrpc":"2.0","v":1,"id":asked["id"],"result":method});
                seen.lock().unwrap().push(method);
                writeln!(stream, "{reply}").unwrap();
            }
        });
        heard
    }

    const STARTS: &str = r#"echo "$1" >> "$GENTLE_WORKFLOWS_HOME/starts"
mv "$GENTLE_WORKFLOWS_HOME/ready.sock" "$GENTLE_WORKFLOWS_HOME/workflow.sock""#;

    #[test]
    fn a_request_that_finds_nobody_starts_the_service_and_is_sent_once() {
        let dir = place("once", STARTS);
        let heard = service(&dir.0);
        assert_eq!(
            send(&dir.0, "runs.create", json!({})),
            Ok(json!("runs.create"))
        );
        assert_eq!(*heard.lock().unwrap(), ["runs.create"]);
        assert_eq!(
            std::fs::read_to_string(dir.0.join("starts")).unwrap(),
            "start\n"
        );
    }

    #[test]
    fn requests_asked_together_share_one_start() {
        let dir = place("batch", STARTS);
        service(&dir.0);
        let calls = ["runs.list", "runs.get", "runs.events"].map(|m| (m, json!({})));
        let said: Vec<_> = send_all(&dir.0, &calls).into_iter().flatten().collect();
        assert_eq!(said, ["runs.list", "runs.get", "runs.events"]);
        assert_eq!(
            std::fs::read_to_string(dir.0.join("starts")).unwrap(),
            "start\n"
        );
    }

    #[test]
    fn a_start_that_fails_says_why_and_is_not_repeated_at_once() {
        let dir = place(
            "fails",
            r#"echo x >> "$GENTLE_WORKFLOWS_HOME/starts"; echo "first" >&2; echo "no node here" >&2; exit 1"#,
        );
        for _ in 0..3 {
            assert_eq!(
                send(&dir.0, "runs.list", json!({})),
                Err(Error::Start("no node here".into()))
            );
        }
        assert_eq!(
            std::fs::read_to_string(dir.0.join("starts")).unwrap(),
            "x\n"
        );
    }

    #[test]
    fn a_start_always_ends_with_a_reason() {
        let why = |name: &str, script: &str| {
            let dir = place(name, script);
            send(&dir.0, "runs.list", json!({}))
        };
        let said = |why: &str| Err(Error::Start(why.into()));
        assert_eq!(why("hangs", "sleep 20"), said("no answer in 2 s"));
        assert_eq!(why("silent", "exit 3"), said("exit status: 3"));
        // It says it started, and nobody is there.
        assert_eq!(why("nobody", "exit 0"), said("nothing answers"));
    }

    #[test]
    fn it_sleeps_only_where_it_can_be_started_and_nobody_answers() {
        let dir = place("sleeps", STARTS);
        assert!(sleeps(&dir.0));
        let _listener = UnixListener::bind(dir.0.join("workflow.sock")).unwrap();
        assert!(!sleeps(&dir.0));
        std::fs::remove_file(dir.0.join("workflow.sock")).unwrap();
        PROGRAM.set(None);
        assert!(!sleeps(&dir.0));
    }

    #[test]
    fn a_lost_answer_neither_starts_anything_nor_is_asked_again() {
        let dir = place("lost", STARTS);
        let listener = UnixListener::bind(dir.0.join("workflow.sock")).unwrap();
        let heard = std::thread::spawn(move || {
            let (stream, _) = listener.accept().unwrap();
            let mut line = String::new();
            BufReader::new(stream).read_line(&mut line).unwrap();
            listener.set_nonblocking(true).unwrap();
            std::thread::sleep(Duration::from_millis(200));
            listener.accept().is_err()
        });
        assert_eq!(send(&dir.0, "runs.create", json!({})), Err(Error::Invalid));
        assert!(heard.join().unwrap(), "asked once");
        assert!(!dir.0.join("starts").exists());
    }

    #[test]
    fn what_the_service_answers_becomes_one_state() {
        let status = |api: u64| Ok(json!({"api":api,"build":"0.0.1-abc"}));
        let some = || Ok(json!({"models":[{"model":"a/b"}]}));
        let none = || Err(Error::Service("unknown method".into()));
        type Answer = Result<Value, Error>;
        let of = |status: Answer, models: Answer| {
            let (status, models) = (Mutex::new(Some(status)), Mutex::new(Some(models)));
            state(|method| match method {
                "service.status" => status.lock().unwrap().take().unwrap(),
                _ => models.lock().unwrap().take().unwrap(),
            })
        };
        assert_eq!(of(status(1), some()), Engine::Ready("0.0.1-abc".into()));
        assert_eq!(of(none(), some()), Engine::Older);
        assert_eq!(of(status(0), some()), Engine::Older);
        assert_eq!(of(Err(Error::Offline), some()), Engine::Away);
        assert_eq!(
            of(status(1), Ok(json!({"models":[]}))),
            Engine::SignedOut("".into())
        );
        let said = Err(Error::Service("Pi ended".into()));
        assert_eq!(of(status(1), said), Engine::SignedOut("Pi ended".into()));
    }
}
