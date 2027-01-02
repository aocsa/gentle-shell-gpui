//! "Ask on the side": a question about a workflow the person is watching,
//! answered by one run of the bundled Pi CLI with no session, tools,
//! extensions or project files. It takes plain strings and returns plain
//! text: nothing here can reach a workflow, so an answer never approves,
//! rejects or submits anything.

use std::ffi::{OsStr, OsString};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::Duration;

use gentle_core::side_question;
use gpui_kit::{App, Task};
use pi_rpc::OneShot;

/// How long an answer may take: a model reply on a slow connection.
const TIMEOUT: Duration = Duration::from_secs(120);

/// Pi's one-shot run that can do nothing but answer: no session, tools,
/// extensions, MCP or anything read from the project.
const FLAGS: [&str; 13] = [
    "--print",
    // Pi would otherwise install packages its home lists but lacks.
    "--offline",
    "--no-session",
    "--no-tools",
    "--no-extensions",
    "--no-mcp",
    "--no-skills",
    "--no-prompt-templates",
    "--no-context-files",
    "--no-themes",
    "--no-approve",
    "--thinking",
    "off",
];

/// Why a side question has no answer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    /// No bundled Pi CLI: this computer's Gentle Shell is not a
    /// self-contained or managed install.
    Unavailable,
    EmptyQuestion,
    Cancelled,
    TimedOut,
    /// It could not run or exited with an error: the end of its stderr.
    Failed(String),
    EmptyAnswer,
}

impl Error {
    /// The catalog key of its message; [`Error::Failed`]'s has a
    /// `{detail}` for [`Error::detail`].
    pub fn key(&self) -> &'static str {
        match self {
            Self::Unavailable => "sideQuestion.unavailable",
            Self::EmptyQuestion => "sideQuestion.emptyQuestion",
            Self::Cancelled => "sideQuestion.cancelled",
            Self::TimedOut => "sideQuestion.timedOut",
            Self::Failed(_) => "sideQuestion.failed",
            Self::EmptyAnswer => "sideQuestion.emptyAnswer",
        }
    }

    /// What the CLI said about a failure, when it said something.
    pub fn detail(&self) -> Option<&str> {
        match self {
            Self::Failed(detail) if !detail.is_empty() => Some(detail),
            _ => None,
        }
    }
}

/// The bundled Pi CLI: its Node, its script and the environment its
/// install's launches add.
struct Cli {
    node: PathBuf,
    script: PathBuf,
    launch: Vec<(String, OsString)>,
}

/// What a run takes from this computer.
struct Host {
    cli: Option<Cli>,
    /// The Gentle Shell home (`PI_CODING_AGENT_DIR`).
    home: PathBuf,
    /// The app's environment.
    inherited: Vec<(OsString, OsString)>,
    timeout: Duration,
}

/// Whether there is a bundled Pi CLI to ask. Runs nothing.
pub fn available() -> bool {
    cli().is_some()
}

/// Ask `question` about `context`, with `model` (`provider/id`) or the
/// home's default. Setting `cancel` stops it. Blocking: run it on the
/// background executor.
pub fn ask(
    context: &str,
    question: &str,
    model: Option<&str>,
    cancel: &AtomicBool,
) -> Result<String, Error> {
    // The login PATH tabs get, read here, off the UI thread.
    pi_rpc::child_path();
    let host = Host {
        cli: cli(),
        home: pi_rpc::this_computer_homes().agent,
        inherited: std::env::vars_os().collect(),
        timeout: TIMEOUT,
    };
    host.ask(context, question, model, cancel)
}

/// [`available`], off the UI thread.
pub fn checked(cx: &App) -> Task<bool> {
    let check = async { available() };
    #[cfg(test)]
    let check = fake::available_instead(check);
    cx.background_executor().spawn(check)
}

/// [`ask`] with the home's default model, off the UI thread.
pub fn start(
    context: String,
    question: String,
    cancel: Arc<AtomicBool>,
    cx: &App,
) -> Task<Result<String, Error>> {
    #[cfg(test)]
    let (shown, asked, stop) = (context.clone(), question.clone(), cancel.clone());
    let run = async move { ask(&context, &question, None, &cancel) };
    #[cfg(test)]
    let run = fake::instead(run, shown, asked, stop);
    cx.background_executor().spawn(run)
}

/// The engine of the app's own tests: nothing runs, and each question waits
/// for the test to answer it.
#[cfg(test)]
pub mod fake {
    use super::*;
    use std::cell::{Cell, RefCell};

    pub struct Asked {
        pub context: String,
        pub question: String,
        pub cancel: Arc<AtomicBool>,
        pub reply: async_channel::Sender<Result<String, Error>>,
    }

    thread_local! {
        static ASKED: RefCell<Vec<Asked>> = const { RefCell::new(Vec::new()) };
        static UNAVAILABLE: Cell<bool> = const { Cell::new(false) };
    }

    /// Forget what was asked, and say whether this computer can ask.
    pub fn reset(available: bool) {
        ASKED.take();
        UNAVAILABLE.set(!available);
    }

    /// The questions asked since the last call.
    pub fn take() -> Vec<Asked> {
        ASKED.take()
    }

    pub(super) fn available_instead(
        _real: impl Future<Output = bool>,
    ) -> impl Future<Output = bool> {
        let available = !UNAVAILABLE.get();
        async move { available }
    }

    pub(super) fn instead(
        _real: impl Future<Output = Result<String, Error>>,
        context: String,
        question: String,
        cancel: Arc<AtomicBool>,
    ) -> impl Future<Output = Result<String, Error>> {
        let (reply, answer) = async_channel::bounded(1);
        ASKED.with_borrow_mut(|asked| {
            asked.push(Asked {
                context,
                question,
                cancel,
                reply,
            })
        });
        async move { answer.recv().await.unwrap_or(Err(Error::Cancelled)) }
    }
}

fn cli() -> Option<Cli> {
    let home = dirs::home_dir().unwrap_or_else(std::env::temp_dir);
    cli_of(pi_rpc::installed_backend(&home)?)
}

/// The CLI of a self-contained or managed install's launch: the script its
/// Pi package names `pi`, run by the install's own Node. Never the
/// `gentle-shell` launcher, which can set Gentle Shell up before it runs.
fn cli_of(spec: pi_rpc::LaunchSpec) -> Option<Cli> {
    let node = spec.bundled.as_ref()?.node.clone();
    let package = pi_rpc::pi_package(&spec).ok()?;
    let manifest = std::fs::read(package.join("package.json")).ok()?;
    let manifest: serde_json::Value = serde_json::from_slice(&manifest).ok()?;
    let script = manifest["bin"]["pi"]
        .as_str()?
        .split('/')
        .filter(|part| !part.is_empty() && *part != ".")
        .fold(package, |path, part| path.join(part));
    (node.is_file() && script.is_file()).then_some(Cli {
        node,
        script,
        launch: spec.env,
    })
}

/// Whether `name` is a variable of an agent session hosting this app, or one
/// only a host answers: a side question is neither.
fn hosting(name: &OsStr) -> bool {
    let name = name.to_string_lossy().to_ascii_uppercase();
    ["PI_", "GENTLE_PI_", "GENTLE_WORKFLOWS_"]
        .iter()
        .any(|prefix| name.starts_with(prefix))
        || matches!(
            name.as_str(),
            "GENTLE_SHELL_CHILD_PACKAGE_INJECTION" | "GENTLE_SHELL_INTERACTIVE_HOST"
        )
}

/// A new empty directory for one run, removed with it.
struct EmptyDir(PathBuf);

impl EmptyDir {
    fn new() -> std::io::Result<Self> {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let since = std::time::UNIX_EPOCH.elapsed().unwrap_or_default();
        let path = std::env::temp_dir().join(format!(
            "gentle-side-question-{}-{}-{}",
            std::process::id(),
            since.as_nanos(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        let builder = std::fs::DirBuilder::new();
        // Where there are modes, only this user may look into it.
        #[cfg(unix)]
        let builder = {
            use std::os::unix::fs::DirBuilderExt as _;
            let mut builder = builder;
            builder.mode(0o700);
            builder
        };
        builder.create(&path)?;
        Ok(Self(path))
    }
}

impl Drop for EmptyDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

impl Host {
    fn ask(
        &self,
        context: &str,
        question: &str,
        model: Option<&str>,
        cancel: &AtomicBool,
    ) -> Result<String, Error> {
        let prompt = side_question::prompt(context, question).ok_or(Error::EmptyQuestion)?;
        let cli = self.cli.as_ref().ok_or(Error::Unavailable)?;
        let failed = |error: std::io::Error| Error::Failed(error.to_string());
        let dir = EmptyDir::new().map_err(failed)?;
        let mut command = pi_rpc::command(&cli.node);
        command.arg(&cli.script).args(FLAGS);
        if let Some(model) = model {
            command.args(["--model", model]);
        }
        let launch = cli
            .launch
            .iter()
            .map(|(key, value)| (OsString::from(key), value.clone()));
        command
            .current_dir(&dir.0)
            .env_clear()
            .envs(
                self.inherited
                    .iter()
                    .cloned()
                    .chain(launch)
                    .filter(|(key, _)| !hosting(key)),
            )
            .env("PI_CODING_AGENT_DIR", &self.home);
        // The prompt goes on stdin, never an argument.
        match pi_rpc::run_once(&mut command, &prompt, self.timeout, cancel).map_err(failed)? {
            OneShot::Exited {
                success: true,
                stdout,
                ..
            } => side_question::reply(&stdout).ok_or(Error::EmptyAnswer),
            OneShot::Exited { stderr, .. } => Err(Error::Failed(stderr.trim().to_string())),
            OneShot::TimedOut => Err(Error::TimedOut),
            OneShot::Cancelled => Err(Error::Cancelled),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gentle_core::locale::Catalog;

    /// A temporary directory, removed when the test ends.
    struct Scratch(PathBuf);

    impl Scratch {
        fn new(name: &str) -> Self {
            let dir = std::env::temp_dir().join(format!(
                "gentle-side-question-test-{name}-{}",
                std::process::id()
            ));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            Self(dir)
        }

        #[cfg(unix)]
        fn read(&self, file: &str) -> String {
            std::fs::read_to_string(self.0.join(file)).unwrap()
        }

        fn write(&self, file: &str, text: &str) -> PathBuf {
            let path = self.0.join(file);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(&path, text).unwrap();
            path
        }

        /// A host whose "bundled CLI" is a shell script that records how it
        /// was run here, then does `then`.
        #[cfg(unix)]
        fn host(&self, then: &str) -> Host {
            let script = self.write(
                "cli.sh",
                &format!(
                    "printf '%s\\n' \"$@\" > \"$FAKE_OUT/argv\"\n\
                     pwd -P > \"$FAKE_OUT/cwd\"\n\
                     ls -A > \"$FAKE_OUT/listing\"\n\
                     cat > \"$FAKE_OUT/stdin\"\n\
                     env > \"$FAKE_OUT/env\"\n\
                     {then}\n"
                ),
            );
            let pair = |key: &str, value: &str| (OsString::from(key), OsString::from(value));
            Host {
                cli: Some(Cli {
                    node: "/bin/sh".into(),
                    script,
                    launch: Vec::new(),
                }),
                home: self.0.join("home"),
                inherited: vec![
                    pair("PATH", "/usr/bin:/bin"),
                    (OsString::from("FAKE_OUT"), self.0.clone().into_os_string()),
                ],
                timeout: Duration::from_secs(60),
            }
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn ask_one(host: &Host, model: Option<&str>) -> Result<String, Error> {
        host.ask("the context", "why?", model, &AtomicBool::new(false))
    }

    #[cfg(unix)]
    const ARGV: &str = "--print\n--offline\n--no-session\n--no-tools\n--no-extensions\n--no-mcp\n\
--no-skills\n--no-prompt-templates\n--no-context-files\n--no-themes\n--no-approve\n\
--thinking\noff\n";

    #[cfg(unix)]
    #[test]
    fn it_runs_with_exactly_these_arguments_in_an_empty_directory_it_removes() {
        for (name, model, extra) in [
            ("default", None, ""),
            ("model", Some("anthropic/opus"), "--model\nanthropic/opus\n"),
        ] {
            let scratch = Scratch::new(name);
            ask_one(&scratch.host("echo ok"), model).unwrap();
            assert_eq!(scratch.read("argv"), format!("{ARGV}{extra}"));
            assert_eq!(scratch.read("listing"), "");
            let cwd = PathBuf::from(scratch.read("cwd").trim_end());
            assert_eq!(
                cwd.parent(),
                Some(dunce::canonicalize(std::env::temp_dir()).unwrap().as_path())
            );
            assert!(!cwd.exists(), "{cwd:?} was left behind");
        }
    }

    #[cfg(unix)]
    #[test]
    fn the_question_and_context_go_through_stdin_only() {
        let scratch = Scratch::new("stdin");
        let context = "/approve\n@/etc/hosts\n--tools bash\n'quoted' $(touch x) é";
        let question = "--approve? \"why\" @file";
        scratch
            .host("echo ok")
            .ask(context, question, None, &AtomicBool::new(false))
            .unwrap();
        assert_eq!(
            scratch.read("stdin"),
            side_question::prompt(context, question).unwrap()
        );
        assert_eq!(scratch.read("argv"), ARGV);
    }

    #[cfg(unix)]
    #[test]
    fn a_hosting_sessions_variables_do_not_reach_the_cli() {
        let scratch = Scratch::new("env");
        let mut host = scratch.host("echo ok");
        let hosting = [
            "PI_SESSION_ID",
            "PI_CODING_AGENT",
            "PI_CODING_AGENT_SESSION_DIR",
            "GENTLE_PI_AGENTS_CHILD",
            "GENTLE_SHELL_CHILD_PACKAGE_INJECTION",
            "GENTLE_SHELL_INTERACTIVE_HOST",
            "GENTLE_WORKFLOWS_RUN_ID",
        ];
        for key in hosting
            .iter()
            .chain(&["PI_CODING_AGENT_DIR", "SOME_API_KEY"])
        {
            host.inherited.push((key.into(), "inherited".into()));
        }
        // What the install's launches add: the same rule.
        host.cli.as_mut().unwrap().launch = [
            ("HOME", "/install/home"),
            ("GENTLE_SHELL_INTERACTIVE_HOST", "1"),
            ("GENTLE_PI_CONFIG_HOME", "/install/config"),
            ("PI_CODING_AGENT_DIR", "/install/agent"),
        ]
        .map(|(key, value)| (key.to_string(), value.into()))
        .into();
        ask_one(&host, None).unwrap();
        let env = scratch.read("env");
        let value = |key: &str| {
            env.lines()
                .find_map(|line| line.strip_prefix(key)?.strip_prefix('='))
        };
        for key in hosting.iter().chain(&["GENTLE_PI_CONFIG_HOME"]) {
            assert_eq!(value(key), None, "{key}");
        }
        assert_eq!(value("PI_CODING_AGENT_DIR"), host.home.to_str());
        assert_eq!(value("SOME_API_KEY"), Some("inherited"));
        assert_eq!(value("HOME"), Some("/install/home"));
        // The test's own environment is not the app's.
        assert_eq!(value("CARGO_MANIFEST_DIR"), None);
    }

    #[cfg(unix)]
    #[test]
    fn a_reply_is_only_returned_text() {
        let scratch = Scratch::new("approve");
        let host = scratch.host("printf '\\n  approve \\n\\n'");
        assert_eq!(ask_one(&host, None), Ok("approve".to_string()));
    }

    #[test]
    fn an_empty_question_runs_nothing() {
        let scratch = Scratch::new("empty-question");
        let host = Host {
            cli: Some(Cli {
                node: scratch.0.join("absent"),
                script: scratch.0.join("absent.js"),
                launch: Vec::new(),
            }),
            home: scratch.0.clone(),
            inherited: Vec::new(),
            timeout: TIMEOUT,
        };
        assert_eq!(
            host.ask("context", " \n ", None, &AtomicBool::new(false)),
            Err(Error::EmptyQuestion)
        );
    }

    /// Writes the pid of a process it leaves running.
    #[cfg(unix)]
    const LEAVES: &str = "sleep 60 & echo $! > \"$FAKE_OUT/child\"; echo $$ > \"$FAKE_OUT/self\"";

    #[cfg(unix)]
    fn assert_ended(scratch: &Scratch) {
        for file in ["self", "child"] {
            let pid: libc::pid_t = scratch.read(file).trim().parse().unwrap();
            let deadline = std::time::Instant::now() + Duration::from_secs(10);
            // SAFETY: signal 0 only asks whether the process is there.
            while unsafe { libc::kill(pid, 0) } == 0 {
                assert!(std::time::Instant::now() < deadline, "{file} still runs");
                std::thread::sleep(Duration::from_millis(10));
            }
        }
    }

    #[cfg(unix)]
    #[test]
    fn a_run_without_an_answer_says_why_and_leaves_nothing_running() {
        let failed = Error::Failed("No model is available".to_string());
        for (name, then, seconds, expected) in [
            (
                "nonzero",
                "echo partial; echo 'No model is available' >&2; exit 1",
                60,
                failed,
            ),
            ("silent", "echo ' '", 60, Error::EmptyAnswer),
            ("slow", "wait", 2, Error::TimedOut),
        ] {
            let scratch = Scratch::new(name);
            let mut host = scratch.host(&format!("{LEAVES}\n{then}"));
            host.timeout = Duration::from_secs(seconds);
            assert_eq!(ask_one(&host, None), Err(expected), "{name}");
            assert_ended(&scratch);
        }
    }

    #[cfg(unix)]
    #[test]
    fn a_cancel_stops_the_run_and_what_it_started() {
        let scratch = Scratch::new("cancelled");
        let host = scratch.host(&format!("{LEAVES}\nwait"));
        let cancel = AtomicBool::new(false);
        std::thread::scope(|scope| {
            scope.spawn(|| {
                let deadline = std::time::Instant::now() + Duration::from_secs(20);
                while !std::fs::read_to_string(scratch.0.join("self"))
                    .is_ok_and(|text| text.ends_with('\n'))
                    && std::time::Instant::now() < deadline
                {
                    std::thread::sleep(Duration::from_millis(10));
                }
                cancel.store(true, Ordering::Relaxed);
            });
            assert_eq!(
                host.ask("context", "why?", None, &cancel),
                Err(Error::Cancelled)
            );
        });
        assert_ended(&scratch);
    }

    #[test]
    fn without_a_bundled_cli_it_is_unavailable() {
        let scratch = Scratch::new("unavailable");
        let host = Host {
            cli: None,
            home: scratch.0.clone(),
            inherited: Vec::new(),
            timeout: TIMEOUT,
        };
        assert_eq!(ask_one(&host, None), Err(Error::Unavailable));
    }

    #[test]
    fn the_cli_is_the_bundled_packages_own_pi_run_by_the_bundled_node() {
        let scratch = Scratch::new("cli");
        let node = scratch.write("runtime/node", "");
        let gentle = scratch.0.join("node_modules/gentle-pi");
        scratch.write("node_modules/gentle-pi/package.json", "{}");
        let pi = "node_modules/@earendil-works/pi-coding-agent";
        scratch.write(&format!("{pi}/dist/index.js"), "");
        scratch.write(
            &format!("{pi}/package.json"),
            r#"{"bin":{"pi":"dist/bundle/cli.js"}}"#,
        );
        let spec = |bundled: bool| pi_rpc::LaunchSpec {
            program: scratch.0.join("gentle-shell"),
            args: Vec::new(),
            cwd: scratch.0.clone(),
            env: vec![("HOME".to_string(), "/install/home".into())],
            launcher: scratch.0.join("gentle-shell"),
            bundled: bundled.then(|| pi_rpc::BundledInstall {
                in_backend: false,
                node: node.clone(),
                package: gentle.clone(),
                managed: false,
            }),
        };
        // The script the package names is not there yet.
        assert!(cli_of(spec(true)).is_none());
        let script = scratch.write(&format!("{pi}/dist/bundle/cli.js"), "");
        let cli = cli_of(spec(true)).unwrap();
        assert_eq!((cli.node, cli.script), (node.clone(), script));
        assert_eq!(cli.launch, spec(true).env);
        assert!(cli_of(spec(false)).is_none());
    }

    #[test]
    fn every_error_has_its_own_text() {
        let catalog = Catalog::builtin();
        let errors = [
            Error::Unavailable,
            Error::EmptyQuestion,
            Error::Cancelled,
            Error::TimedOut,
            Error::Failed("why".to_string()),
            Error::EmptyAnswer,
        ];
        let mut keys = std::collections::BTreeSet::new();
        for error in &errors {
            assert!(keys.insert(error.key()), "{error:?}");
            for language in ["en", "es"] {
                let key = error.key();
                let text = catalog.lookup(language, key).expect(key);
                assert_eq!(
                    text.contains("{detail}"),
                    matches!(error, Error::Failed(_)),
                    "{text}"
                );
            }
        }
        assert_eq!(Error::Failed("why".to_string()).detail(), Some("why"));
        assert_eq!(Error::Failed(String::new()).detail(), None);
        assert_eq!(Error::TimedOut.detail(), None);
    }
}
