//! Workflow service protocol, on this machine or over ssh. Called only from
//! the background executor.
use serde_json::Value;

#[cfg(unix)]
mod bridge;
#[cfg(all(test, unix))]
mod bridge_tests;

#[cfg(test)]
use gentle_core::workflows::bridge::SshTarget;
pub use gentle_core::workflows::bridge::{Failure, NoTarget, Target};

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
    let Target::Ssh(_login) = target else {
        return call(method, params);
    };
    #[cfg(test)]
    if let Some(answer) = fake::answer_at(_login, method, &params) {
        return serde_json::from_value(answer?).map_err(|_| Error::Remote(Failure::Invalid));
    }
    #[cfg(unix)]
    return bridge::shared()
        .call_on(target, method, params)
        .map_err(Error::from);
    #[cfg(not(unix))]
    {
        let _ = (method, params);
        Err(Error::Unsupported)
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
    #[cfg(unix)]
    Offline,
    #[cfg(unix)]
    Version,
    #[cfg(unix)]
    Unsafe,
    #[cfg(unix)]
    Service(String),
    /// Another machine's service has no result.
    Remote(Failure),
    /// The machine has no service this app may reach.
    Place(NoTarget),
}

impl Error {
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

#[cfg(test)]
pub mod fake {
    use super::{Error, SshTarget, Value};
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
    }

    pub(super) fn answer_at(
        login: &SshTarget,
        method: &str,
        params: &Value,
    ) -> Option<Result<Value, Error>> {
        MACHINES.with_borrow_mut(|all| {
            let service = all.get_mut(login.destination())?;
            Some(service(method, params))
        })
    }

    pub fn set(service: impl FnMut(&str, &Value) -> Result<Value, Error> + 'static) {
        SERVICE.set(Some(Box::new(service)));
    }

    pub(super) fn answer(method: &str, params: &Value) -> Result<Value, Error> {
        SERVICE.with_borrow_mut(|service| match service {
            Some(service) => service(method, params),
            None => Err(Error::Invalid),
        })
    }
}

/// Whether a service takes a newer field: asked with a keyless request, which
/// can create nothing. A service that has the field refuses it for its key; an
/// older one does not know the field, or the method.
fn takes(target: &Target, method: &str, params: Value) -> bool {
    match call_on::<Value>(target, method, params) {
        #[cfg(unix)]
        Err(Error::Service(message)) => {
            message != "unknown method" && !message.starts_with("Unexpected field")
        }
        _ => false,
    }
}

/// Fix rounds, review branches and base commits came together.
pub fn offers_fixes(target: &Target) -> bool {
    takes(
        target,
        "implementation.create",
        serde_json::json!({"review":""}),
    )
}

/// A same-output command and checks kept on this machine came together.
pub fn offers_bench_extras(target: &Target) -> bool {
    takes(
        target,
        "optimization.create",
        serde_json::json!({"sameOutput":{}}),
    )
}

/// Implementation and fix rounds that can run their checks on an ssh host.
pub fn offers_check_host(target: &Target) -> bool {
    takes(
        target,
        "implementation.create",
        serde_json::json!({"checkHost":""}),
    )
}

/// Services that take `userExclude` with a review's preview and launch.
pub fn offers_user_exclude(target: &Target, run: &str) -> bool {
    // Older services ignore the field, so only its own complaint tells: a
    // preview with a wrong value changes nothing.
    let params = serde_json::json!({"id":run,"userExclude":""});
    match call_on::<Value>(target, "review.preview", params) {
        #[cfg(unix)]
        Err(Error::Service(message)) => message.starts_with("Expected userExclude"),
        _ => false,
    }
}

#[cfg(all(test, unix))]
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
        assert_eq!(offers_user_exclude(&Target::Local, "r"), offered, "{reply}");
    }
}

#[cfg(all(test, unix))]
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
        fake::set(move |method, params| {
            assert_eq!(method, "implementation.create");
            assert_eq!(params, &serde_json::json!({"checkHost":""}));
            Err(Error::Service(reply.into()))
        });
        assert_eq!(offers_check_host(&Target::Local), offered, "{reply}");
    }
}

#[cfg(all(test, unix))]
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
        fake::set(move |method, params| {
            // Without a request key nothing can be created.
            assert_eq!(method, "implementation.create");
            assert_eq!(params, &serde_json::json!({"review":""}));
            Err(Error::Service(reply.into()))
        });
        assert_eq!(offers_fixes(&Target::Local), offered, "{reply}");
    }
    fake::set(|_, _| Err(Error::Offline));
    assert!(!offers_fixes(&Target::Local));
}

/// Benchmark optimization: an older service does not know its methods.
pub fn offers_optimization(target: &Target) -> bool {
    match call_on::<Value>(target, "optimization.diff", serde_json::json!({})) {
        Ok(_) => true,
        #[cfg(unix)]
        Err(Error::Service(message)) => message != "unknown method",
        Err(_) => false,
    }
}

#[cfg(all(test, unix))]
#[test]
fn benchmark_optimization_is_offered_only_by_services_that_answer_for_it() {
    for (reply, offered) in [("Expected run ID", true), ("unknown method", false)] {
        fake::set(move |method, params| {
            assert_eq!(method, "optimization.diff");
            assert_eq!(params, &serde_json::json!({}));
            Err(Error::Service(reply.into()))
        });
        assert_eq!(offers_optimization(&Target::Local), offered, "{reply}");
    }
    fake::set(|_, _| Err(Error::Offline));
    assert!(!offers_optimization(&Target::Local));
}

#[cfg(all(test, unix))]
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
        fake::set(move |method, params| {
            // Without a request key nothing can be created.
            assert_eq!(method, "optimization.create");
            assert_eq!(params, &serde_json::json!({"sameOutput":{}}));
            Err(Error::Service(reply.into()))
        });
        assert_eq!(offers_bench_extras(&Target::Local), offered, "{reply}");
    }
}

/// Older services answer every `implementation.*` method with "unknown method".
pub fn offers_implementation(target: &Target) -> bool {
    match call_on::<Value>(target, "implementation.diff", serde_json::json!({})) {
        Ok(_) => true,
        #[cfg(unix)]
        Err(Error::Service(message)) => message != "unknown method",
        Err(_) => false,
    }
}

#[cfg(all(not(unix), not(test)))]
fn call<T>(_: &str, _: Value) -> Result<T, Error> {
    Err(Error::Unsupported)
}

#[cfg(all(unix, not(test)))]
fn call<T: serde::de::DeserializeOwned>(method: &str, params: Value) -> Result<T, Error> {
    let home = std::env::var_os("GENTLE_WORKFLOWS_HOME")
        .map(std::path::PathBuf::from)
        .or_else(|| dirs::home_dir().map(|p| p.join(".gentle-workflows")))
        .ok_or(Error::Offline)?;
    serde_json::from_value(unix::send(&home, method, params)?).map_err(|_| Error::Invalid)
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
    pub(super) fn patience(method: &str, params: &Value) -> Duration {
        let reads = method == "implementation.create"
            || method == "optimization.create"
            || method == "runs.create"
                && (params["base"].is_string() || params["baseCommit"].is_string());
        Duration::from_secs(if reads { 190 } else { 15 })
    }

    pub(super) fn send(home: &Path, method: &str, params: Value) -> Result<Value, Error> {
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
