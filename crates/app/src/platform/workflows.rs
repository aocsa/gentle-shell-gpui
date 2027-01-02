//! Workflow service protocol, on this machine or over ssh. Called only from
//! the background executor.
use serde_json::Value;
use std::collections::HashMap;
use std::time::{Duration, Instant};

/// The most requests of one batch waiting at once, well under what a bridge
/// takes.
#[cfg(unix)]
const AT_ONCE: usize = 16;

#[cfg(unix)]
mod bridge;
#[cfg(all(test, unix))]
mod bridge_tests;
#[cfg(unix)]
mod engine;
#[cfg(unix)]
pub use engine::Engine;
#[cfg(all(unix, not(test)))]
pub use engine::{asleep, engine};
#[cfg(all(unix, test))]
pub use fake::{asleep, engine};

pub use gentle_core::workflows::bridge::{Failure, NoTarget, Note, Target};

/// Why [`bridge::Bridges::call_on`] has no result.
#[cfg(unix)]
#[derive(Debug, PartialEq)]
pub enum CallError {
    /// This machine's service, as [`call`] reports it.
    Local(Error),
    /// Another machine's: never [`Error::Service`] unless its service said so.
    Remote(Failure),
}

/// Ask the workflow service of `target`, never another: the one way to reach
/// a service, so that every caller names where.
pub fn call_on<T: serde::de::DeserializeOwned>(
    target: &Target,
    method: &str,
    params: Value,
) -> Result<T, Error> {
    #[cfg(test)]
    fake::sent(vec![method.into()]);
    let answer = ask(target, method, params);
    heard(target, &answer);
    decode(target, answer)
}

/// [`call_on`] for several requests that need no earlier answer: all are sent
/// before any answer is waited for, [`AT_ONCE`] at most. The answers are in
/// the order asked.
pub fn call_all(target: &Target, calls: &[(&str, Value)]) -> Vec<Result<Value, Error>> {
    if calls.is_empty() {
        return Vec::new();
    }
    #[cfg(test)]
    fake::sent(calls.iter().map(|(method, _)| (*method).into()).collect());
    let answers = ask_all(target, calls);
    answers.iter().for_each(|answer| heard(target, answer));
    answers
}

/// What a method answered, as the type it returns.
pub fn decode<T: serde::de::DeserializeOwned>(
    target: &Target,
    answer: Result<Value, Error>,
) -> Result<T, Error> {
    serde_json::from_value(answer?).map_err(|_| match target {
        Target::Local => Error::Invalid,
        _ => Error::Remote(Failure::Invalid),
    })
}

fn ask(target: &Target, method: &str, params: Value) -> Result<Value, Error> {
    if *target == Target::Local {
        return call(method, params);
    }
    #[cfg(test)]
    if let Some(answer) = fake::answer_at(target, method, &params) {
        return answer;
    }
    #[cfg(unix)]
    return bridges()
        .call_on(target, method, params)
        .map_err(Error::from);
    #[cfg(not(unix))]
    {
        let _ = (method, params);
        Err(Error::Unsupported)
    }
}

fn ask_all(target: &Target, calls: &[(&str, Value)]) -> Vec<Result<Value, Error>> {
    #[cfg(all(unix, not(test)))]
    if *target == Target::Local {
        return match home() {
            Ok(home) => unix::send_all(&home, calls),
            Err(_) => calls.iter().map(|_| Err(Error::Offline)).collect(),
        };
    }
    #[cfg(unix)]
    if *target != Target::Local {
        #[cfg(test)]
        if fake::stands_for(target) {
            return one_by_one(target, calls);
        }
        let remote = |failure| Error::from(CallError::Remote(failure));
        let answers = bridges().call_all(target, calls).into_iter();
        return answers.map(|answer| answer.map_err(remote)).collect();
    }
    one_by_one(target, calls)
}

/// Where nothing is sent together: a scripted service, or no transport.
fn one_by_one(target: &Target, calls: &[(&str, Value)]) -> Vec<Result<Value, Error>> {
    calls
        .iter()
        .map(|(method, params)| ask(target, method, params.clone()))
        .collect()
}

#[cfg(unix)]
fn bridges() -> std::sync::Arc<bridge::Bridges> {
    #[cfg(test)]
    if let Some(real) = fake::real() {
        return real;
    }
    bridge::shared()
}

/// The notes of `target`'s runs, while it watches them. `None`: this
/// computer's service is only asked.
pub fn subscribe(target: &Target) -> Option<async_channel::Receiver<Note>> {
    if *target == Target::Local {
        return None;
    }
    #[cfg(test)]
    if fake::stands_for(target) {
        return Some(fake::subscribe(target));
    }
    #[cfg(unix)]
    return Some(bridges().subscribe(target));
    #[cfg(not(unix))]
    None
}

/// Whether `target` tells of its changes now. It never waits on a connection.
pub fn watching(target: &Target) -> bool {
    if *target == Target::Local {
        return false;
    }
    #[cfg(test)]
    if fake::stands_for(target) {
        return fake::watching(target);
    }
    #[cfg(unix)]
    return bridges().watching(target);
    #[cfg(not(unix))]
    false
}

#[cfg(unix)]
pub use bridge::ServerRoute;

/// There is no bridge here to route.
#[cfg(not(unix))]
pub struct ServerRoute;

/// Letting it go means something, as where there is a bridge.
#[cfg(not(unix))]
impl Drop for ServerRoute {
    fn drop(&mut self) {}
}

#[cfg(not(unix))]
impl ServerRoute {
    pub fn deliver(&self, _: &Value) -> bool {
        false
    }
}

/// Let the workflows of the machine `machine` names in the list go over
/// `connection`, to its server, for as long as the route lives.
pub fn offer_server_route(
    machine: &str,
    connection: &std::sync::Arc<pi_rpc::remote::Connection>,
) -> Option<ServerRoute> {
    #[cfg(unix)]
    return Some(bridges().offer(machine, connection));
    #[cfg(not(unix))]
    {
        let _ = (machine, connection);
        None
    }
}

/// End every ssh bridge, for when the app quits: no other starts after.
pub fn close_bridges() {
    // Tests share one, which reaches nothing.
    #[cfg(unix)]
    if !cfg!(test) {
        bridge::shared().close();
    }
}

#[cfg(unix)]
impl From<CallError> for Error {
    fn from(error: CallError) -> Self {
        match error {
            CallError::Local(error) => error,
            // Only what the service itself said is a service error.
            CallError::Remote(Failure::Service(message)) => Self::Service(message),
            CallError::Remote(failure) => Self::Remote(failure),
        }
    }
}

#[derive(Debug, PartialEq)]
pub enum Error {
    Invalid,
    #[cfg(not(unix))]
    Unsupported,
    /// Nothing answers on this machine, and nothing here can start it.
    #[cfg(unix)]
    Offline,
    /// It could not be started: why.
    #[cfg(unix)]
    Start(String),
    #[cfg(unix)]
    Version,
    #[cfg(unix)]
    Unsafe,
    // Scripted services can refuse a request on every test platform.
    #[cfg(any(unix, test))]
    Service(String),
    /// Another machine's service has no result.
    Remote(Failure),
    /// The machine has no service this app may reach.
    Place(NoTarget),
}

impl Error {
    /// The service was not reached, or is not one this app can talk to: what
    /// it offered before may not be what answers next.
    fn disconnected(&self) -> bool {
        match self {
            #[cfg(unix)]
            Self::Offline | Self::Start(_) | Self::Version => true,
            Self::Remote(failure) => matches!(
                failure,
                Failure::Unreachable(_)
                    | Failure::NotInstalled
                    | Failure::NotRunning(_)
                    | Failure::Incompatible(_)
                    | Failure::Lost
            ),
            _ => false,
        }
    }

    /// The request may have been done: never send it again unasked.
    pub fn may_be_done(&self) -> bool {
        matches!(self, Self::Remote(failure) if failure.may_be_done())
    }
}

/// Unit tests never reach a service on this machine: they script its replies.
#[cfg(test)]
fn call<T: serde::de::DeserializeOwned>(method: &str, params: Value) -> Result<T, Error> {
    serde_json::from_value(fake::answer(method, &params)?).map_err(|_| Error::Invalid)
}

#[cfg(all(unix, not(test)))]
fn home() -> Result<std::path::PathBuf, Error> {
    std::env::var_os("GENTLE_WORKFLOWS_HOME")
        .map(std::path::PathBuf::from)
        .or_else(|| dirs::home_dir().map(|p| p.join(".gentle-workflows")))
        .ok_or(Error::Offline)
}

/// What a service supports beyond drafting text.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Offers {
    /// Implementation runs.
    pub implementation: bool,
    /// Fix rounds, review branches and base commits.
    pub fixes: bool,
    /// Setup and checks on an ssh host.
    pub check_host: bool,
    /// Benchmark optimization runs.
    pub optimization: bool,
    /// Their same-output command and checks kept on this machine.
    pub bench_extras: bool,
}

/// How long one connection's answers about what it offers hold.
const OFFERS_HOLD: Duration = Duration::from_secs(60);

struct Known {
    offers: Offers,
    connection: u64,
    at: Instant,
}

/// What each service said it offers. One machine's answers are never another's.
type Offered = HashMap<Target, Known>;

#[cfg(not(test))]
fn offered<R>(with: impl FnOnce(&mut Offered) -> R) -> R {
    static OFFERED: std::sync::LazyLock<std::sync::Mutex<Offered>> =
        std::sync::LazyLock::new(Default::default);
    with(&mut OFFERED.lock().unwrap())
}

/// One per test thread, as the scripted services are.
#[cfg(test)]
fn offered<R>(with: impl FnOnce(&mut Offered) -> R) -> R {
    fake::offers(with)
}

/// Which connection to `target` calls go on now; the local socket has one per
/// request, and only an error or time tells a replaced service.
fn connection(target: &Target) -> u64 {
    #[cfg(unix)]
    let made = bridges().connection(target);
    #[cfg(not(unix))]
    let made = {
        let _ = target;
        0
    };
    #[cfg(test)]
    let made = made + fake::replacements();
    made
}

/// A service that was not reached is asked again what it offers.
fn heard(target: &Target, answer: &Result<Value, Error>) {
    if answer.as_ref().is_err_and(Error::disconnected) {
        offered(|all| all.remove(target));
    }
}

/// What `target` said it offers, while that holds: on the same connection and
/// for a minute. `None`: send [`probes`] and [`field_probes`], and [`learn`]
/// their answers.
pub fn offers(target: &Target, now: Instant) -> Option<Offers> {
    let connection = connection(target);
    offered(|all| {
        let known = all.get(target)?;
        let holds =
            known.connection == connection && now.saturating_duration_since(known.at) < OFFERS_HOLD;
        holds.then_some(known.offers)
    })
}

/// What a service is first asked to learn what it offers: the kinds of run it
/// has. Older services answer every `implementation.*` method, and every
/// `optimization.*` one, with "unknown method".
pub fn probes() -> [(&'static str, Value); 2] {
    [
        ("implementation.diff", serde_json::json!({})),
        ("optimization.diff", serde_json::json!({})),
    ]
}

/// The newer fields to ask about, for the kinds the answers to [`probes`] say
/// it has. Each is asked with a keyless request, which can create nothing: a
/// service that has the field refuses it for its key; an older one does not
/// know the field.
pub fn field_probes(answers: &[Result<Value, Error>]) -> Vec<(&'static str, Value)> {
    let mut asked = Vec::new();
    if has_method(answers.first()) {
        // Fix rounds, review branches and base commits came together.
        asked.push(("implementation.create", serde_json::json!({"review":""})));
        // Setup and checks of Implementation and fix rounds on an ssh host.
        asked.push(("implementation.create", serde_json::json!({"checkHost":""})));
    }
    if has_method(answers.get(1)) {
        // A same-output command and checks kept on this machine came together.
        asked.push(("optimization.create", serde_json::json!({"sameOutput":{}})));
    }
    asked
}

fn has_method(answer: Option<&Result<Value, Error>>) -> bool {
    match answer {
        Some(Ok(_)) => true,
        #[cfg(any(unix, test))]
        Some(Err(Error::Service(message))) => message != "unknown method",
        _ => false,
    }
}

fn has_field(answer: Option<&Result<Value, Error>>) -> bool {
    match answer {
        #[cfg(any(unix, test))]
        Some(Err(Error::Service(message))) => {
            message != "unknown method" && !message.starts_with("Unexpected field")
        }
        _ => false,
    }
}

/// What the answers to [`probes`], followed by those to their
/// [`field_probes`], say: remembered when each is the service's own.
pub fn learn(target: &Target, now: Instant, answers: &[Result<Value, Error>]) -> Offers {
    let implementation = has_method(answers.first());
    let optimization = has_method(answers.get(1));
    let mut fields = answers.iter().skip(2);
    let mut field = |asked: bool| asked && has_field(fields.next());
    let offers = Offers {
        implementation,
        fixes: field(implementation),
        check_host: field(implementation),
        optimization,
        bench_extras: field(optimization),
    };
    let answered = |answer: &Result<Value, Error>| match answer {
        Ok(_) => true,
        #[cfg(any(unix, test))]
        Err(Error::Service(_)) => true,
        Err(_) => false,
    };
    if answers.iter().all(answered) {
        let known = Known {
            offers,
            connection: connection(target),
            at: now,
        };
        offered(|all| all.insert(target.clone(), known));
    }
    offers
}

/// Asked with a review's run: a preview with a wrong value changes nothing.
pub fn user_exclude_probe(run: &str) -> (&'static str, Value) {
    let params = serde_json::json!({"id":run,"userExclude":""});
    ("review.preview", params)
}

/// Services that take `userExclude` with a review's preview and launch. Older
/// services ignore the field, so only its own complaint tells.
pub fn takes_user_exclude(answer: &Result<Value, Error>) -> bool {
    match answer {
        #[cfg(any(unix, test))]
        Err(Error::Service(message)) => message.starts_with("Expected userExclude"),
        _ => false,
    }
}

#[cfg(test)]
#[test]
fn user_exclusions_are_offered_only_by_services_that_check_them() {
    for (reply, offered) in [
        ("Expected userExclude as a list of paths", true),
        // Older services ignore the field and complain about something else.
        ("Choose 1\u{2013}16 reviewers", false),
        ("Choose reviewers first", false),
        ("Unexpected field \"userExclude\"", false),
        ("unknown method", false),
    ] {
        fake::set(move |method, params| {
            // A preview changes nothing.
            assert_eq!(method, "review.preview");
            assert_eq!(params, &serde_json::json!({"id":"r","userExclude":""}));
            Err(Error::Service(reply.into()))
        });
        let (method, params) = user_exclude_probe("r");
        let answer = call_on::<Value>(&Target::Local, method, params);
        assert_eq!(takes_user_exclude(&answer), offered, "{reply}");
    }
}

/// What a service answering as `service` is learned to offer.
#[cfg(test)]
fn learned(service: impl FnMut(&str, &Value) -> Result<Value, Error> + 'static) -> Offers {
    fake::set(service);
    let mut answers = call_all(&Target::Local, &probes());
    answers.extend(call_all(&Target::Local, &field_probes(&answers)));
    learn(&Target::Local, Instant::now(), &answers)
}

#[cfg(test)]
#[test]
fn a_check_host_is_offered_only_by_services_that_take_it() {
    for (reply, offered) in [
        ("Expected a request key", true),
        (
            "Unexpected field \"checkHost\" in implementation.create",
            false,
        ),
        ("unknown method", false),
    ] {
        let offers = learned(move |method, params| match method {
            "implementation.create" if params["checkHost"] == "" => {
                // Without a request key nothing can be created.
                assert_eq!(params, &serde_json::json!({"checkHost":""}));
                Err(Error::Service(reply.into()))
            }
            "implementation.diff" => Err(Error::Service("Expected run ID".into())),
            _ => Err(Error::Service("unknown method".into())),
        });
        assert_eq!(offers.check_host, offered, "{reply}");
    }
}

#[cfg(test)]
#[test]
fn fix_rounds_are_offered_only_by_services_that_know_them() {
    for (reply, offered) in [
        ("Expected a request key", true),
        (
            "Unexpected field \"review\" in implementation.create",
            false,
        ),
        ("unknown method", false),
    ] {
        let offers = learned(move |method, params| match method {
            "implementation.create" if params["review"] == "" => {
                // Without a request key nothing can be created.
                assert_eq!(params, &serde_json::json!({"review":""}));
                Err(Error::Service(reply.into()))
            }
            "implementation.diff" => Err(Error::Service("Expected run ID".into())),
            _ => Err(Error::Service("unknown method".into())),
        });
        assert_eq!(offers.fixes, offered, "{reply}");
    }
}

#[cfg(test)]
#[test]
fn benchmark_optimization_is_offered_only_by_services_that_answer_for_it() {
    for (reply, offered) in [("Expected run ID", true), ("unknown method", false)] {
        let offers = learned(move |method, params| {
            if method == "optimization.diff" {
                assert_eq!(params, &serde_json::json!({}));
            }
            Err(Error::Service(reply.into()))
        });
        assert_eq!(offers.optimization, offered, "{reply}");
    }
}

#[test]
fn an_unavailable_service_offers_neither_fixes_nor_optimization() {
    let offers = learned(|_, _| {
        #[cfg(unix)]
        return Err(Error::Offline);
        #[cfg(not(unix))]
        return Err(Error::Unsupported);
    });
    assert!(!offers.fixes);
    assert!(!offers.optimization);
}

#[cfg(test)]
#[test]
fn newer_benchmark_fields_are_offered_only_by_services_that_take_them() {
    for (reply, offered) in [
        ("Expected a request key", true),
        (
            "Unexpected field \"sameOutput\" in optimization.create",
            false,
        ),
        ("unknown method", false),
    ] {
        let offers = learned(move |method, params| match method {
            "optimization.create" => {
                // Without a request key nothing can be created.
                assert_eq!(params, &serde_json::json!({"sameOutput":{}}));
                Err(Error::Service(reply.into()))
            }
            "optimization.diff" => Err(Error::Service("Expected run ID".into())),
            _ => Err(Error::Service("unknown method".into())),
        });
        assert_eq!(offers.bench_extras, offered, "{reply}");
    }
}

#[cfg(all(not(unix), not(test)))]
fn call<T>(_: &str, _: Value) -> Result<T, Error> {
    Err(Error::Unsupported)
}

#[cfg(all(unix, not(test)))]
fn call<T: serde::de::DeserializeOwned>(method: &str, params: Value) -> Result<T, Error> {
    serde_json::from_value(unix::send(&home()?, method, params)?).map_err(|_| Error::Invalid)
}

#[cfg(unix)]
mod unix {
    use super::*;
    use serde_json::json;
    use std::io::{BufRead, BufReader, Read, Write};
    use std::os::unix::{
        fs::{FileTypeExt, MetadataExt},
        net::UnixStream,
    };
    use std::path::Path;
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::time::Duration;

    impl From<std::io::Error> for Error {
        fn from(err: std::io::Error) -> Self {
            use std::io::ErrorKind::*;
            match err.kind() {
                NotFound | ConnectionRefused => Self::Offline,
                _ => Self::Invalid,
            }
        }
    }

    /// Creating an Implementation run reads the whole commit before it answers,
    /// and a Local review (named by its base branch or commit) its whole branch.
    /// The models are listed by the agents' program, which the service gives 20 s.
    pub(super) fn patience(method: &str, params: &Value) -> Duration {
        let reads = method == "implementation.create"
            || method == "optimization.create"
            || method == "runs.create"
                && (params["base"].is_string() || params["baseCommit"].is_string());
        Duration::from_secs(match method {
            _ if reads => 190,
            "models.list" => 30,
            _ => 15,
        })
    }

    /// Several requests of this machine's service, each on its own connection:
    /// every request of a batch of [`AT_ONCE`] is written before any answer
    /// is read.
    pub(super) fn send_all(home: &Path, calls: &[(&str, Value)]) -> Vec<Result<Value, Error>> {
        calls
            .chunks(AT_ONCE)
            .flat_map(|batch| {
                let asked: Vec<_> = batch
                    .iter()
                    .map(|(method, params)| reach(home, method, params))
                    .collect();
                asked.into_iter().map(|asked| asked.and_then(reply))
            })
            .collect()
    }

    pub(super) fn send(home: &Path, method: &str, params: Value) -> Result<Value, Error> {
        reach(home, method, &params).and_then(reply)
    }

    /// [`ask`], after starting the service if nobody was there to take the
    /// request: then, and only then, it was not sent.
    fn reach(home: &Path, method: &str, params: &Value) -> Result<(UnixStream, u64), Error> {
        match ask(home, method, params.clone()) {
            Err(Error::Offline) => {
                engine::start(home)?;
                ask(home, method, params.clone()).map_err(|error| match error {
                    // Installed, or it would not have been started.
                    Error::Offline => Error::Start("nothing answers".into()),
                    error => error,
                })
            }
            asked => asked,
        }
    }

    /// Writes one request: its connection and id, to read the answer from.
    fn ask(home: &Path, method: &str, params: Value) -> Result<(UnixStream, u64), Error> {
        static ID: AtomicU64 = AtomicU64::new(1);
        let id = ID.fetch_add(1, Ordering::Relaxed);
        let request = json!({"jsonrpc":"2.0","v":1,"id":id,"method":method,"params":params});
        let line = format!("{request}\n");
        if line.len() > 128 * 1024 {
            return Err(Error::Invalid);
        }
        // SAFETY: geteuid takes no arguments and has no preconditions.
        let uid = unsafe { libc::geteuid() };
        let dir = home.symlink_metadata()?;
        if !dir.is_dir() || dir.uid() != uid || dir.mode() & 0o7777 != 0o700 {
            return Err(Error::Unsafe);
        }
        let path = home.join("workflow.sock");
        let socket = path.symlink_metadata()?;
        if !socket.file_type().is_socket() || socket.uid() != uid {
            return Err(Error::Unsafe);
        }
        let mut stream = UnixStream::connect(path)?;
        let timeout = Some(patience(method, &request["params"]));
        stream.set_write_timeout(timeout)?;
        stream.set_read_timeout(timeout)?;
        stream.write_all(line.as_bytes())?;
        Ok((stream, id))
    }

    fn reply((stream, id): (UnixStream, u64)) -> Result<Value, Error> {
        let mut bytes = Vec::new();
        BufReader::new(stream)
            .take(64 << 20)
            .read_until(b'\n', &mut bytes)?;
        if bytes.last() != Some(&b'\n') {
            return Err(Error::Invalid);
        }
        let mut reply: Value = serde_json::from_slice(&bytes).map_err(|_| Error::Invalid)?;
        if reply["v"] != 1 || reply["jsonrpc"] != "2.0" || reply["error"]["code"] == -32600 {
            return Err(Error::Version);
        }
        if reply["id"] != id {
            return Err(Error::Invalid);
        }
        if let Some(message) = reply["error"]["message"].as_str() {
            return Err(Error::Service(message.into()));
        }
        reply
            .get_mut("result")
            .map(Value::take)
            .ok_or(Error::Invalid)
    }

    #[cfg(test)]
    mod tests {
        use super::*;
        use std::os::unix::{fs::PermissionsExt, net::UnixListener};

        #[test]
        fn only_creations_that_read_a_repository_wait_long() {
            let none = json!({});
            assert_eq!(patience("implementation.create", &none).as_secs(), 190);
            assert_eq!(patience("optimization.create", &none).as_secs(), 190);
            // A base branch or commit means a Local review.
            let local = json!({"base":"main"});
            assert_eq!(patience("runs.create", &local).as_secs(), 190);
            let commit = json!({"baseCommit":"abc"});
            assert_eq!(patience("runs.create", &commit).as_secs(), 190);
            // The service itself gives the agents' program 20 s to list them.
            assert_eq!(patience("models.list", &none).as_secs(), 30);
            for (method, params) in [
                ("runs.create", &none),
                ("runs.get", &local),
                ("implementation.approve", &none),
            ] {
                assert_eq!(patience(method, params).as_secs(), 15, "{method}");
            }
        }

        #[test]
        fn a_request_over_the_services_limit_is_never_sent() {
            let home = Path::new("/nonexistent-gw-home");
            let send = |bytes: usize| send(home, "review.launch", json!({"x":"a".repeat(bytes)}));
            // Within the limit it gets as far as looking for the service.
            assert_eq!(send(1024), Err(Error::Offline));
            assert_eq!(send(128 * 1024), Err(Error::Invalid));
        }

        #[test]
        fn requests_asked_together_are_all_sent_before_any_is_answered() {
            use std::os::unix::fs::DirBuilderExt;
            let path = std::path::PathBuf::from(format!("/tmp/gwa-{}", std::process::id()));
            std::fs::DirBuilder::new()
                .mode(0o700)
                .create(&path)
                .unwrap();
            let dir = crate::TestDir(path);
            let listener = UnixListener::bind(dir.0.join("workflow.sock")).unwrap();
            let server = std::thread::spawn(move || {
                let asked: Vec<_> = (0..3)
                    .map(|_| {
                        let (stream, _) = listener.accept().unwrap();
                        let mut line = String::new();
                        BufReader::new(&stream).read_line(&mut line).unwrap();
                        let request: Value = serde_json::from_str(&line).unwrap();
                        (stream, request)
                    })
                    .collect();
                for (mut stream, request) in asked.into_iter().rev() {
                    let (id, result) = (&request["id"], &request["method"]);
                    writeln!(
                        stream,
                        "{}",
                        json!({"jsonrpc":"2.0","v":1,"id":id,"result":result})
                    )
                    .unwrap();
                }
            });
            let calls = ["runs.get", "runs.events", "runs.list"].map(|m| (m, json!({})));
            assert_eq!(
                send_all(&dir.0, &calls),
                [
                    Ok(json!("runs.get")),
                    Ok(json!("runs.events")),
                    Ok(json!("runs.list"))
                ]
            );
            server.join().unwrap();
        }

        #[test]
        fn private_socket_checks_framing_id_and_version() {
            use std::os::unix::fs::DirBuilderExt;
            let path = std::path::PathBuf::from(format!("/tmp/gw-{}", std::process::id()));
            std::fs::DirBuilder::new()
                .mode(0o700)
                .create(&path)
                .unwrap();
            let dir = crate::TestDir(path);
            let socket = dir.0.join("workflow.sock");
            let listener = UnixListener::bind(&socket).unwrap();
            let server = std::thread::spawn(move || {
                for (version, delta) in [(1, 0), (2, 0), (1, 1)] {
                    let (mut stream, _) = listener.accept().unwrap();
                    let mut line = String::new();
                    BufReader::new(&stream).read_line(&mut line).unwrap();
                    let request: Value = serde_json::from_str(&line).unwrap();
                    let id = request["id"].as_u64().unwrap();
                    assert_eq!(
                        request,
                        json!({"jsonrpc":"2.0","v":1,"id":id,"method":"runs.list","params":{}})
                    );
                    writeln!(
                        stream,
                        "{}",
                        json!({"jsonrpc":"2.0","v":version,"id":id+delta,"result":[]})
                    )
                    .unwrap();
                }
            });
            let call = || send(&dir.0, "runs.list", json!({}));
            assert_eq!(call(), Ok(json!([])));
            assert_eq!(call(), Err(Error::Version));
            assert_eq!(call(), Err(Error::Invalid));
            server.join().unwrap();
            std::fs::set_permissions(&dir.0, std::fs::Permissions::from_mode(0o755)).unwrap();
            assert_eq!(call(), Err(Error::Unsafe));
        }
    }
}
type Files = std::collections::BTreeMap<String, String>;

#[cfg(all(test, unix))]
#[test]
fn save_refuses_links_and_existing_targets() {
    use std::os::unix::fs::symlink;
    let dir = crate::TestDir::new();
    let root = dir.0.canonicalize().unwrap();
    let files = Files::from([
        ("proposal/sections/01-plan.md".into(), "plan".into()),
        ("request.md".into(), "goal".into()),
    ]);
    symlink(&root, root.join("alias")).unwrap();
    assert!(save(&root.join("alias"), files.clone()).is_err());
    assert!(!root.join("request.md").exists());
    save(&root, files.clone()).unwrap();
    assert!(save(&root, files).is_err());
    assert_eq!(
        std::fs::read_to_string(root.join("proposal/sections/01-plan.md")).unwrap(),
        "plan"
    );
}

#[cfg(not(unix))]
pub fn save(_: &std::path::Path, _: Files) -> std::io::Result<()> {
    Err(std::io::ErrorKind::Unsupported.into())
}

// Pin every parent by descriptor. Never change the GUI process's working directory.
#[cfg(unix)]
pub fn save(path: &std::path::Path, files: Files) -> std::io::Result<()> {
    use std::{
        ffi::CString,
        fs::File,
        io::{Error, ErrorKind, Write},
        os::{
            fd::{AsRawFd, FromRawFd},
            unix::ffi::OsStrExt,
        },
        path::Component,
    };
    fn open(parent: &File, name: &CString, flags: i32) -> std::io::Result<File> {
        // SAFETY: live descriptor and NUL-terminated leaf; openat returns a fresh owned fd.
        let fd = unsafe {
            libc::openat(
                parent.as_raw_fd(),
                name.as_ptr(),
                flags | libc::O_NOFOLLOW | libc::O_CLOEXEC,
                0o600 as libc::c_int,
            )
        };
        if fd < 0 {
            return Err(Error::last_os_error());
        }
        // SAFETY: ownership is transferred exactly once.
        Ok(unsafe { File::from_raw_fd(fd) })
    }
    if !path.is_absolute() || !files.keys().all(|p| gentle_core::workflows::export_path(p)) {
        return Err(ErrorKind::InvalidInput.into());
    }
    let mut root = File::open("/")?;
    for part in path.components() {
        match part {
            Component::RootDir => continue,
            Component::Normal(name) => {
                root = open(&root, &CString::new(name.as_bytes())?, libc::O_DIRECTORY)?
            }
            _ => return Err(ErrorKind::InvalidInput.into()),
        }
    }
    for path in files.keys() {
        let name = CString::new(path.split('/').next().unwrap())?;
        let mut stat = std::mem::MaybeUninit::uninit();
        // SAFETY: valid parent, leaf and writable stat; never inspect uninitialized data.
        if unsafe {
            libc::fstatat(
                root.as_raw_fd(),
                name.as_ptr(),
                stat.as_mut_ptr(),
                libc::AT_SYMLINK_NOFOLLOW,
            )
        } == 0
        {
            return Err(ErrorKind::AlreadyExists.into());
        }
        let error = Error::last_os_error();
        if error.kind() != ErrorKind::NotFound {
            return Err(error);
        }
    }
    let mut dirs = std::collections::BTreeMap::new();
    for (path, body) in files {
        let (folder, leaf) = path.rsplit_once('/').unwrap_or(("", &path));
        if !folder.is_empty() && !dirs.contains_key(folder) {
            let mut dir = root.try_clone()?;
            for part in folder.split('/') {
                let name = CString::new(part)?;
                // SAFETY: valid descriptor and NUL-terminated allowlisted component.
                if unsafe { libc::mkdirat(dir.as_raw_fd(), name.as_ptr(), 0o700) } != 0 {
                    return Err(Error::last_os_error());
                }
                dir = open(&dir, &name, libc::O_DIRECTORY)?;
            }
            dirs.insert(folder.to_owned(), dir);
        }
        open(
            dirs.get(folder).unwrap_or(&root),
            &CString::new(leaf)?,
            libc::O_WRONLY | libc::O_CREAT | libc::O_EXCL,
        )?
        .write_all(body.as_bytes())?;
    }
    Ok(())
}

#[cfg(test)]
pub mod fake {
    use super::{Error, Target, Value};
    use std::cell::RefCell;
    use std::collections::HashMap;

    type Service = Box<dyn FnMut(&str, &Value) -> Result<Value, Error>>;
    thread_local!(static SERVICE: RefCell<Option<Service>> = const { RefCell::new(None) });
    thread_local!(static MACHINES: RefCell<HashMap<String, Service>> = Default::default());

    /// The service of the machine reached as `destination`.
    pub fn set_at(
        destination: &str,
        service: impl FnMut(&str, &Value) -> Result<Value, Error> + 'static,
    ) {
        MACHINES.with_borrow_mut(|all| all.insert(destination.into(), Box::new(service)));
        OFFERS.take();
        WATCHED.with_borrow_mut(|all| all.remove(destination));
    }

    /// What a scripted machine is set as: an ssh destination, or the key of
    /// one only a server reaches.
    fn named(target: &Target) -> String {
        match target {
            Target::Ssh(login) => login.destination().into(),
            Target::Server(key) => key.clone(),
            Target::Local => String::new(),
        }
    }

    pub fn stands_for(target: &Target) -> bool {
        MACHINES.with_borrow(|all| all.contains_key(&named(target)))
    }

    pub(super) fn answer_at(
        target: &Target,
        method: &str,
        params: &Value,
    ) -> Option<Result<Value, Error>> {
        MACHINES.with_borrow_mut(|all| {
            let service = all.get_mut(&named(target))?;
            Some(service(method, params))
        })
    }

    pub fn set(service: impl FnMut(&str, &Value) -> Result<Value, Error> + 'static) {
        SERVICE.set(Some(Box::new(service)));
        OFFERS.take();
    }

    #[cfg(unix)]
    thread_local!(static ENGINE: RefCell<super::Engine> = const { RefCell::new(super::Engine::Away) });
    /// What [`super::engine`] says from now on; until then, nothing.
    #[cfg(unix)]
    pub fn set_engine(engine: super::Engine) {
        ENGINE.set(engine);
    }
    #[cfg(unix)]
    thread_local!(static ASLEEP: std::cell::Cell<bool> = const { std::cell::Cell::new(false) });
    /// The next [`super::asleep`] says that it sleeps.
    #[cfg(unix)]
    pub fn sleep() {
        ASLEEP.set(true);
    }
    #[cfg(unix)]
    pub fn asleep() -> bool {
        ASLEEP.take()
    }
    #[cfg(unix)]
    pub fn engine() -> super::Engine {
        ENGINE.with_borrow(Clone::clone)
    }
    thread_local!(static OFFERS: RefCell<super::Offered> = Default::default());
    thread_local!(static REPLACED: std::cell::Cell<u64> = Default::default());

    pub(super) fn offers<R>(with: impl FnOnce(&mut super::Offered) -> R) -> R {
        OFFERS.with_borrow_mut(with)
    }

    pub(super) fn replacements() -> u64 {
        REPLACED.get()
    }

    #[cfg(unix)]
    thread_local!(static REAL: RefCell<Option<std::sync::Arc<super::bridge::Bridges>>> =
        Default::default());

    #[cfg(unix)]
    pub(super) fn real() -> Option<std::sync::Arc<super::bridge::Bridges>> {
        REAL.with_borrow(Clone::clone)
    }

    /// New connections over the system's ssh, for this thread's calls to
    /// machines no script stands for: only a measurement run by hand does this.
    #[cfg(unix)]
    pub fn reach_for_real() {
        let bridges = super::bridge::Bridges::new(None);
        REAL.set(Some(std::sync::Arc::new(bridges)));
        OFFERS.take();
    }

    thread_local!(static WAVES: RefCell<Vec<Vec<String>>> = Default::default());

    /// The requests made since the last look, those sent together in one list.
    #[cfg(unix)]
    pub fn waves() -> Vec<Vec<String>> {
        WAVES.take()
    }

    pub(super) fn sent(methods: Vec<String>) {
        WAVES.with_borrow_mut(|all| all.push(methods));
    }

    /// Whether each scripted machine watches, and who it tells.
    type Watched = (bool, Vec<async_channel::Sender<super::Note>>);
    thread_local!(static WATCHED: RefCell<HashMap<String, Watched>> = Default::default());

    pub(super) fn subscribe(target: &Target) -> async_channel::Receiver<super::Note> {
        let (view, notes) = async_channel::unbounded();
        WATCHED.with_borrow_mut(|all| {
            let watched = all.entry(named(target)).or_default();
            watched.1.push(view);
        });
        notes
    }

    pub(super) fn watching(target: &Target) -> bool {
        WATCHED.with_borrow(|all| all.get(&named(target)).is_some_and(|w| w.0))
    }

    /// The machine reached as `destination` says this by itself:
    /// [`super::Note::Watching`] starts its watch and `Ended` ends it.
    #[cfg(unix)]
    pub fn note(destination: &str, note: super::Note) {
        WATCHED.with_borrow_mut(|all| {
            let watched = all.entry(destination.into()).or_default();
            match note {
                super::Note::Watching => watched.0 = true,
                super::Note::Ended => watched.0 = false,
                super::Note::Changed { .. } => {}
            }
            watched.1.retain(|view| view.try_send(note.clone()).is_ok());
        });
    }

    /// Every connection was lost and made again, as when a service is replaced.
    #[cfg(unix)]
    pub fn replaced() {
        REPLACED.set(REPLACED.get() + 1);
    }

    pub(super) fn answer(method: &str, params: &Value) -> Result<Value, Error> {
        SERVICE.with_borrow_mut(|service| match service {
            Some(service) => service(method, params),
            None => Err(Error::Invalid),
        })
    }
}
