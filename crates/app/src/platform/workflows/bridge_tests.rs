//! A script stands for ssh; nothing here reaches another machine.
use super::bridge::{Bridges, Limits};
use super::{CallError, Error, Failure, Target, call_on, fake};
use gentle_core::workflows::bridge::{BRIDGE_COMMAND, Note, SshTarget, ssh_arguments};
use pi_rpc::remote::Connection;
use pi_rpc::remote::relay::{self as wire, WorkflowsClosed};
use serde_json::{Value, json};
use std::cell::Cell;
use std::path::PathBuf;
use std::process::Command;
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

const PRELUDE: &str = r#"
printf '%s\n' "$@" > "$dir/args"
echo $$ >> "$dir/pids"
dest= previous=
for a; do [ "$previous" = -- ] && dest=$a; previous=$a; done
hello() { echo '{"bridge":1,"engine":"0.0.1","running":true}'; }
next() {
  IFS= read -r line || exit 0
  printf '%s\n' "$line" >> "$dir/requests"
  id=${line#'{"id":'}
  id=${id%%,*}
}
answer() { printf '{"id":%s,"response":{"jsonrpc":"2.0","v":1,"id":%s,%s}}\n' "$1" "$1" "$2"; }
"#;

/// Answers every request with the login it was started for.
const ECHO: &str = r#"hello; while :; do next; answer "$id" "\"result\":\"$dest\""; done"#;

struct Fake {
    dir: crate::TestDir,
    program: PathBuf,
}

impl Fake {
    fn new(body: &str) -> Self {
        use std::os::unix::fs::PermissionsExt;
        let dir = crate::TestDir::new();
        let program = dir.0.join("ssh");
        let script = format!(
            "#!/bin/sh\n[ \"$1\" = --probe ] && exit 0\ndir='{}'\n{PRELUDE}\n{body}\n",
            dir.0.display()
        );
        std::fs::write(&program, script).unwrap();
        std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o700)).unwrap();
        // Another test's fork may still hold the file open for writing.
        while let Err(error) = Command::new(&program).arg("--probe").status() {
            assert_eq!(error.kind(), std::io::ErrorKind::ExecutableFileBusy);
            std::thread::sleep(Duration::from_millis(10));
        }
        Self { dir, program }
    }

    fn bridges(&self, set: impl FnOnce(&mut Limits)) -> Bridges {
        let mut bridges = Bridges::new(Some(self.program.clone()));
        // A test that goes wrong ends soon.
        bridges.limits.hello = Duration::from_secs(10);
        bridges.limits.answer = Duration::from_secs(10);
        set(&mut bridges.limits);
        bridges
    }

    fn lines(&self, name: &str) -> Vec<String> {
        std::fs::read_to_string(self.dir.0.join(name))
            .unwrap_or_default()
            .lines()
            .map(String::from)
            .collect()
    }

    fn pids(&self) -> Vec<i32> {
        self.lines("pids")
            .iter()
            .map(|p| p.parse().unwrap())
            .collect()
    }

    fn requests(&self) -> usize {
        self.lines("requests").len()
    }
}

fn until(what: &str, done: impl Fn() -> bool) {
    let end = Instant::now() + Duration::from_secs(5);
    while !done() {
        assert!(Instant::now() < end, "never: {what}");
        std::thread::sleep(Duration::from_millis(10));
    }
}

/// Neither running nor a zombie.
fn gone(pid: i32) -> bool {
    // SAFETY: signal 0 only asks whether the process exists.
    unsafe { libc::kill(pid, 0) != 0 }
}

fn host(destination: &str) -> Target {
    Target::ssh(destination, None).unwrap()
}

fn get(bridges: &Bridges, target: &Target, method: &str) -> Result<Value, CallError> {
    bridges.call_on(target, method, json!({"id":"r"}))
}

fn remote(failure: Failure) -> Result<Value, CallError> {
    Err(CallError::Remote(failure))
}

#[test]
fn ssh_gets_the_targets_login_and_port_and_one_request() {
    let fake = Fake::new(r#"hello; next; answer "$id" '"result":7'; next"#);
    let target = Target::ssh("me@box", Some(2222)).unwrap();
    let bridges = fake.bridges(|_| {});
    assert_eq!(get(&bridges, &target, "runs.get"), Ok(json!(7)));
    let Target::Ssh(login) = &target else {
        panic!()
    };
    let login: &SshTarget = login;
    assert_eq!(fake.lines("args"), ssh_arguments(login));
    assert!(
        fake.lines("args")
            .windows(4)
            .any(|w| w == ["-p", "2222", "--", "me@box"])
    );
    let sent: Value = serde_json::from_str(&fake.lines("requests")[0]).unwrap();
    assert_eq!(sent["request"]["method"], "runs.get");
    assert_eq!(sent["request"]["params"], json!({"id":"r"}));
}

#[test]
fn concurrent_calls_share_one_bridge_and_each_gets_its_own_answer() {
    let fake = Fake::new(
        r#"hello; next; a=$id; one=$line; next; b=$id; two=$line
name() { r=${1#*'"id":"'}; printf '%s' "${r%%'"'*}"; }
answer "$b" "\"result\":\"$(name "$two")\""
answer "$a" "\"result\":\"$(name "$one")\""
next"#,
    );
    let bridges = fake.bridges(|_| {});
    let target = host("box");
    std::thread::scope(|scope| {
        let calls = ["first", "second"].map(|run| {
            let (bridges, target) = (&bridges, &target);
            let call = move || bridges.call_on::<String>(target, "runs.get", json!({"id":run}));
            (run, scope.spawn(call))
        });
        for (run, call) in calls {
            assert_eq!(call.join().unwrap(), Ok(run.into()));
        }
    });
    assert_eq!((fake.pids().len(), fake.requests()), (1, 2));
}

#[test]
fn machines_with_the_same_run_are_kept_apart() {
    let fake = Fake::new(ECHO);
    let bridges = fake.bridges(|_| {});
    let other_port = Target::ssh("alpha", Some(2200)).unwrap();
    for (target, answered) in [
        (host("alpha"), "alpha"),
        (host("beta"), "beta"),
        (other_port, "alpha"),
        (host("alpha"), "alpha"),
        (host("beta"), "beta"),
    ] {
        assert_eq!(get(&bridges, &target, "runs.get"), Ok(json!(answered)));
    }
    assert_eq!(fake.pids().len(), 3);
}

#[test]
fn login_noise_before_the_hello_is_skipped_within_a_bound() {
    let fake = Fake::new(
        r#"echo Welcome; echo '{"motd":1}'; echo '{broken'; hello
next; echo 'noise'; answer "$id" '"result":1'; next"#,
    );
    let bridges = fake.bridges(|_| {});
    assert_eq!(get(&bridges, &host("box"), "runs.get"), Ok(json!(1)));
    for noisy in [
        "i=0; while [ $i -lt 100 ]; do echo 'a line of noise'; i=$((i+1)); done; hello; next",
        "printf '%02000d' 0; next",
    ] {
        let fake = Fake::new(noisy);
        let bridges = fake.bridges(|limits| limits.noise = 1024);
        let got = get(&bridges, &host("box"), "runs.get");
        assert_eq!(got, remote(Failure::Incompatible(None)));
        assert_eq!(fake.requests(), 0);
        until("noisy ssh ended", || fake.pids().iter().all(|p| gone(*p)));
    }
}

#[test]
fn another_protocol_is_refused_before_anything_is_sent() {
    let fake = Fake::new(r#"echo '{"bridge":2,"engine":"9","running":true}'; next; next"#);
    let bridges = fake.bridges(|_| {});
    let got = get(&bridges, &host("box"), "runs.resume");
    assert_eq!(got, remote(Failure::Incompatible(Some(2))));
    assert_eq!(fake.requests(), 0);
    until("refused ssh ended", || fake.pids().iter().all(|p| gone(*p)));
}

#[test]
fn a_machine_without_the_engine_or_out_of_reach_says_which() {
    let refused = "ssh: connect to host box port 22: Connection refused";
    for (body, failure) in [
        (
            "echo gw-not-installed >&2; exit 127".to_string(),
            Failure::NotInstalled,
        ),
        (
            format!("echo '{refused}' >&2; exit 255"),
            Failure::Unreachable(refused.into()),
        ),
        ("exit 255".to_string(), Failure::Unreachable(String::new())),
    ] {
        let fake = Fake::new(&body);
        let bridges = fake.bridges(|_| {});
        let got = get(&bridges, &host("box"), "runs.list");
        assert_eq!(got, remote(failure), "{body}");
    }
    // No hello in time.
    let fake = Fake::new("next");
    let bridges = fake.bridges(|limits| limits.hello = Duration::from_millis(300));
    let got = get(&bridges, &host("box"), "runs.list");
    assert_eq!(got, remote(Failure::Unreachable(String::new())));
    until("silent ssh ended", || fake.pids().iter().all(|p| gone(*p)));
    let missing = Bridges::new(Some(fake.dir.0.join("no-ssh")));
    assert!(matches!(
        get(&missing, &host("box"), "runs.list"),
        Err(CallError::Remote(Failure::Unreachable(why))) if why.starts_with("ssh could not be started")
    ));
}

#[test]
fn the_remote_command_reports_a_missing_install() {
    let home = crate::TestDir::new();
    // What the remote login shell does with it, here with an empty home.
    let out = Command::new("/bin/sh")
        .args(["-c", BRIDGE_COMMAND])
        .env_clear()
        .env("HOME", &home.0)
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(127));
    assert_eq!(out.stderr, b"gw-not-installed\n");
    assert_eq!(out.stdout, b"");
}

#[test]
fn a_flood_on_stderr_blocks_nothing_and_its_end_is_kept() {
    let fake = Fake::new(
        r#"head -c 1000000 /dev/zero >&2; hello; head -c 1000000 /dev/zero >&2
next; answer "$id" '"result":1'; next"#,
    );
    let bridges = fake.bridges(|_| {});
    assert_eq!(get(&bridges, &host("box"), "runs.get"), Ok(json!(1)));
    let fake =
        Fake::new("head -c 1000000 /dev/zero >&2; echo >&2; echo gw-not-installed >&2; exit 127");
    let bridges = fake.bridges(|_| {});
    let got = get(&bridges, &host("box"), "runs.get");
    assert_eq!(got, remote(Failure::NotInstalled));
}

#[test]
fn each_refusal_keeps_its_kind_and_the_bridge_stays() {
    let fake = Fake::new(
        r#"hello; while :; do next
case $line in
  *'"method":"stopped"'*) answer "$id" '"error":{"code":-32001,"message":"no service socket"}';;
  *'"method":"silent"'*) answer "$id" '"error":{"code":-32002,"message":"no answer"}';;
  *'"method":"large"'*) answer "$id" '"error":{"code":-32003,"message":"request too large"}';;
  *'"method":"odd"'*) answer "$id" '"result":{}';;
  *) answer "$id" '"error":{"code":-32000,"message":"unknown method"}';;
esac
done"#,
    );
    let bridges = fake.bridges(|_| {});
    let target = host("box");
    for (method, failure) in [
        ("stopped", Failure::NotRunning("no service socket".into())),
        ("silent", Failure::Lost),
        ("large", Failure::TooLarge),
        ("runs.get", Failure::Service("unknown method".into())),
    ] {
        assert_eq!(get(&bridges, &target, method), remote(failure), "{method}");
    }
    let odd = bridges.call_on::<u64>(&target, "odd", json!({}));
    assert_eq!(odd, Err(CallError::Remote(Failure::Invalid)));
    assert_eq!((fake.pids().len(), fake.requests()), (1, 5));
}

#[test]
fn a_request_over_the_limit_is_never_sent() {
    let fake = Fake::new(ECHO);
    let bridges = fake.bridges(|_| {});
    let params = json!({"x":"a".repeat(128 * 1024)});
    let got = bridges.call_on::<Value>(&host("box"), "review.launch", params);
    assert_eq!(got, remote(Failure::TooLarge));
    assert_eq!(fake.pids(), Vec::<i32>::new());
}

#[test]
fn a_connection_dropped_after_the_write_is_lost_and_never_sent_again() {
    let fake = Fake::new(
        r#"hello; next
[ -e "$dir/dropped" ] || { : > "$dir/dropped"; exit 255; }
answer "$id" '"result":2'; next"#,
    );
    let bridges = fake.bridges(|_| {});
    let target = host("box");
    let got = get(&bridges, &target, "implementation.approve");
    assert_eq!(got, remote(Failure::Lost));
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!((fake.pids().len(), fake.requests()), (1, 1));
    // Only a later call connects again, and sends only its own request.
    assert_eq!(get(&bridges, &target, "runs.get"), Ok(json!(2)));
    assert_eq!((fake.pids().len(), fake.requests()), (2, 2));
}

#[test]
fn an_ended_ssh_whose_output_stays_open_is_noticed() {
    let fake = Fake::new("hello; next; sleep 4 & exit 0");
    let bridges = fake.bridges(|_| {});
    let start = Instant::now();
    let got = get(&bridges, &host("box"), "runs.resume");
    assert_eq!(got, remote(Failure::Lost));
    assert!(start.elapsed() < Duration::from_secs(3));
}

#[test]
fn an_answer_over_the_line_bound_ends_the_connection() {
    let fake =
        Fake::new(r#"hello; next; answer "$id" "\"result\":\"$(printf '%05000d' 0)\""; next"#);
    let bridges = fake.bridges(|limits| limits.line = 4096);
    let got = get(&bridges, &host("box"), "runs.get");
    assert_eq!(got, remote(Failure::Lost));
    until("ssh ended", || fake.pids().iter().all(|p| gone(*p)));
}

#[test]
fn requests_wait_as_long_as_local_ones() {
    let bridges = Bridges::new(None);
    for (method, seconds) in [("implementation.create", 190), ("runs.get", 15)] {
        assert_eq!(bridges.wait(method, &json!({})).as_secs(), seconds);
    }
}

#[test]
fn no_answer_in_time_is_lost_and_a_silent_link_is_dropped() {
    let fake = Fake::new("hello; next; next");
    let bridges = fake.bridges(|limits| limits.answer = Duration::from_millis(1_500));
    let got = get(&bridges, &host("box"), "runs.resume");
    assert_eq!(got, remote(Failure::Lost));
    assert_eq!(fake.requests(), 1);
    until("silent ssh ended", || fake.pids().iter().all(|p| gone(*p)));
}

#[test]
fn too_many_waiting_requests_are_refused_unsent() {
    let fake = Fake::new("hello; next; next");
    let bridges = fake.bridges(|limits| limits.waiting = 1);
    let target = host("box");
    std::thread::scope(|scope| {
        let first = scope.spawn(|| get(&bridges, &target, "runs.resume"));
        until("first sent", || fake.requests() == 1);
        assert_eq!(get(&bridges, &target, "runs.get"), remote(Failure::Busy));
        bridges.close();
        assert_eq!(first.join().unwrap(), remote(Failure::Lost));
    });
    assert_eq!(fake.requests(), 1);
}

#[test]
fn calls_waiting_for_one_connection_share_its_failure() {
    let fake = Fake::new("sleep 1; echo gw-not-installed >&2; exit 127");
    let bridges = fake.bridges(|_| {});
    let target = host("box");
    std::thread::scope(|scope| {
        let first = scope.spawn(|| get(&bridges, &target, "runs.list"));
        until("connecting", || fake.pids().len() == 1);
        let second = scope.spawn(|| get(&bridges, &target, "runs.list"));
        for call in [first, second] {
            assert_eq!(call.join().unwrap(), remote(Failure::NotInstalled));
        }
    });
    assert_eq!(fake.pids().len(), 1);
}

#[test]
fn the_child_ends_with_its_owner() {
    let fake = Fake::new(ECHO);
    let bridges = fake.bridges(|_| {});
    assert!(get(&bridges, &host("box"), "runs.get").is_ok());
    let pid = fake.pids()[0];
    assert!(!gone(pid));
    drop(bridges);
    assert!(gone(pid));
    // Closing also ends a connection still being made.
    let fake = Fake::new("next");
    let bridges = fake.bridges(|_| {});
    let start = Instant::now();
    std::thread::scope(|scope| {
        let call = scope.spawn(|| get(&bridges, &host("box"), "runs.get"));
        until("connecting", || fake.pids().len() == 1);
        bridges.close();
        let got = call.join().unwrap();
        assert_eq!(got, remote(Failure::Unreachable(String::new())));
    });
    assert!(start.elapsed() < Duration::from_secs(5));
    assert!(gone(fake.pids()[0]));
}

#[test]
fn an_unused_child_is_ended_but_not_one_still_awaited() {
    let fake = Fake::new(r#"hello; while :; do next; sleep 1; answer "$id" '"result":1'; done"#);
    let bridges = fake.bridges(|limits| limits.idle = Duration::from_millis(300));
    let target = host("box");
    // The answer takes longer than the idle time.
    assert_eq!(get(&bridges, &target, "runs.get"), Ok(json!(1)));
    let pid = fake.pids()[0];
    until("idle ssh ended", || gone(pid));
    assert_eq!(get(&bridges, &target, "runs.get"), Ok(json!(1)));
    assert_eq!(fake.pids().len(), 2);
}

#[test]
fn a_failing_ssh_never_reaches_this_machines_service() {
    let asked = Rc::new(Cell::new(0));
    let count = asked.clone();
    fake::set(move |_, _| {
        count.set(count.get() + 1);
        Err(Error::Service("local".into()))
    });
    let fake = Fake::new("exit 255");
    let bridges = fake.bridges(|_| {});
    let got = get(&bridges, &host("box"), "runs.list");
    assert_eq!(got, remote(Failure::Unreachable(String::new())));
    // Nor does the app's own entry, whose ssh reaches nothing in tests.
    assert!(matches!(
        call_on::<Value>(&host("box"), "runs.list", json!({})),
        Err(Error::Remote(Failure::Unreachable(_)))
    ));
    assert_eq!(asked.get(), 0);
    // A local target is the local call, its errors unchanged.
    assert_eq!(
        call_on::<Value>(&Target::Local, "runs.list", json!({})),
        Err(Error::Service("local".into()))
    );
    assert_eq!(asked.get(), 1);
}

fn run(bridges: &Bridges, target: &Target, method: &str, run: &str) -> Result<Value, CallError> {
    bridges.call_on(target, method, json!({"id":run}))
}

/// Larger than a pipe holds, so writing it blocks on a silent bridge.
fn big(bridges: &Bridges, target: &Target) -> Result<Value, CallError> {
    bridges.call_on(
        target,
        "templates.publish",
        json!({"x":"a".repeat(400 * 1024)}),
    )
}

#[test]
fn an_answer_after_the_timeout_reaches_nobody_else() {
    let fake = Fake::new(
        r#"hello; next; a=$id; echo noise; sleep 1.5; answer "$a" '"result":"late-a"'; next; answer "$id" '"result":"b"'; next"#,
    );
    let bridges = fake.bridges(|l| l.answer = Duration::from_secs(1));
    let target = host("box");
    assert_eq!(
        run(&bridges, &target, "runs.resume", "a"),
        remote(Failure::Lost)
    );
    assert_eq!(run(&bridges, &target, "runs.get", "b"), Ok(json!("b")));
    assert_eq!((fake.pids().len(), fake.requests()), (1, 2));
}

#[test]
fn a_blocked_write_is_lost_and_the_queued_one_is_not_sent() {
    let fake = Fake::new("hello; exec sleep 30");
    let bridges = fake.bridges(|l| l.answer = Duration::from_secs(2));
    let target = host("box");
    std::thread::scope(|scope| {
        let a = scope.spawn(|| big(&bridges, &target));
        std::thread::sleep(Duration::from_millis(400));
        let b = scope.spawn(|| run(&bridges, &target, "runs.get", "b"));
        assert_eq!(a.join().unwrap(), remote(Failure::Lost));
        assert_eq!(
            b.join().unwrap(),
            remote(Failure::Unreachable(String::new()))
        );
    });
    assert_eq!(fake.pids().len(), 1);
    until("stuck ssh ended", || gone(fake.pids()[0]));
}

#[test]
fn closing_during_a_blocked_write_does_not_deadlock() {
    let fake = Fake::new("hello; exec sleep 30");
    let bridges = fake.bridges(|_| {});
    let target = host("box");
    let start = Instant::now();
    std::thread::scope(|scope| {
        let a = scope.spawn(|| big(&bridges, &target));
        std::thread::sleep(Duration::from_millis(400));
        let b = scope.spawn(|| run(&bridges, &target, "implementation.approve", "b"));
        std::thread::sleep(Duration::from_millis(400));
        bridges.close();
        assert_eq!(a.join().unwrap(), remote(Failure::Lost));
        assert_eq!(
            b.join().unwrap(),
            remote(Failure::Unreachable(String::new()))
        );
    });
    assert!(start.elapsed() < Duration::from_secs(4));
    assert!(gone(fake.pids()[0]));
}

#[test]
fn a_partial_write_is_lost_and_not_resent() {
    let fake = Fake::new(r#"hello; head -c 10 > "$dir/partial"; exit 255"#);
    let bridges = fake.bridges(|_| {});
    assert_eq!(big(&bridges, &host("box")), remote(Failure::Lost));
    std::thread::sleep(Duration::from_millis(700));
    assert_eq!(fake.pids().len(), 1);
}

/// A bridge that greets and then never answers is replaced even while calls
/// keep overlapping, as one-second polls do.
#[test]
fn a_silent_bridge_is_replaced_while_calls_overlap() {
    // The second ssh answers; the first one only reads.
    let fake = Fake::new(&format!(
        r#"if [ ! -e "$dir/second" ]; then : > "$dir/second"; hello; while :; do next; done; fi; {ECHO}"#
    ));
    let bridges = fake.bridges(|l| l.answer = Duration::from_millis(600));
    let target = host("box");
    std::thread::scope(|scope| {
        let first = scope.spawn(|| get(&bridges, &target, "runs.get"));
        until("first sent", || fake.requests() == 1);
        std::thread::sleep(Duration::from_millis(300));
        let second = scope.spawn(|| get(&bridges, &target, "runs.list"));
        assert_eq!(first.join().unwrap(), remote(Failure::Lost));
        // The next call does not join the silent link the second still waits on.
        assert_eq!(get(&bridges, &target, "runs.get"), Ok(json!("box")));
        assert_eq!(second.join().unwrap(), remote(Failure::Lost));
    });
    assert_eq!(fake.pids().len(), 2);
}

#[test]
fn nothing_starts_once_the_bridges_are_closed() {
    let fake = Fake::new(ECHO);
    let bridges = fake.bridges(|_| {});
    bridges.close();
    let got = get(&bridges, &host("box"), "runs.get");
    assert_eq!(got, remote(Failure::Unreachable(String::new())));
    assert_eq!((fake.pids().len(), fake.requests()), (0, 0));
}

#[test]
fn connecting_counts_in_a_requests_patience() {
    let fake = Fake::new(r#"sleep 1; hello; next; sleep 1; answer "$id" '"result":1'; next"#);
    let bridges = fake.bridges(|l| l.answer = Duration::from_millis(1600));
    let start = Instant::now();
    let got = get(&bridges, &host("box"), "runs.get");
    // Each part fits the patience; both together do not.
    assert_eq!(got, remote(Failure::Lost));
    assert!(start.elapsed() < Duration::from_millis(1950));
    // A login slower than the patience: nothing is sent.
    let fake = Fake::new(r#"sleep 1; hello; next; next"#);
    let bridges = fake.bridges(|l| l.answer = Duration::from_millis(300));
    let got = get(&bridges, &host("box"), "runs.get");
    assert_eq!(got, remote(Failure::Unreachable(String::new())));
    assert_eq!(fake.requests(), 0);
}

#[test]
fn requests_asked_together_are_all_sent_before_any_is_answered() {
    let fake = Fake::new(
        r#"hello; next; a=$id; next; b=$id; next; c=$id
answer "$c" '"result":3'; answer "$b" '"result":2'; answer "$a" '"result":1'; next"#,
    );
    let bridges = fake.bridges(|_| {});
    let calls = ["runs.get", "runs.events", "runs.list"].map(|m| (m, json!({})));
    assert_eq!(
        bridges.call_all(&host("box"), &calls),
        [Ok(json!(1)), Ok(json!(2)), Ok(json!(3))]
    );
    assert_eq!((fake.pids().len(), fake.requests()), (1, 3));
}

#[test]
fn a_long_list_of_requests_never_crowds_the_connection_out() {
    let fake = Fake::new(ECHO);
    // Fewer than are asked for, and as many as go at once.
    let bridges = fake.bridges(|limits| limits.waiting = 16);
    let calls = vec![("runs.get", json!({})); 50];
    let answers = bridges.call_all(&host("box"), &calls);
    assert_eq!(answers, vec![Ok(json!("box")); 50]);
}

#[test]
fn a_machine_that_cannot_be_reached_is_tried_once_for_a_whole_list() {
    let fake = Fake::new("echo nope >&2; exit 1");
    let bridges = fake.bridges(|_| {});
    let calls = vec![("runs.get", json!({})); 3];
    let down = Err(Failure::Unreachable("nope".into()));
    assert_eq!(bridges.call_all(&host("box"), &calls), vec![down; 3]);
    assert_eq!(fake.pids().len(), 1);
}

#[test]
fn a_connection_replaced_is_told_apart() {
    let fake = Fake::new(r#"hello; next; answer "$id" '"result":1'"#);
    let bridges = fake.bridges(|_| {});
    assert_eq!(bridges.connection(&host("box")), 0);
    assert_eq!(get(&bridges, &host("box"), "runs.get"), Ok(json!(1)));
    assert_eq!(bridges.connection(&host("box")), 1);
    until("the script ended", || gone(fake.pids()[0]));
    assert_eq!(get(&bridges, &host("box"), "runs.get"), Ok(json!(1)));
    assert_eq!(bridges.connection(&host("box")), 2);
}

/// A bridge that watches: hello, then the watch answered, notes and one
/// answer for each request. `$1` of `say` is the watch's id.
const WATCHING: &str = r#"
watched() { answer "$1" '"result":{"watching":true}'; }
say() { printf '{"id":%s,"event":%s}\n' "$1" "$2"; }
asked() { case $line in *'"runs.watch"'*) return 0;; esac; return 1; }
"#;

fn watching(body: &str) -> Fake {
    Fake::new(&format!(
        "{WATCHING}\necho '{{\"bridge\":1,\"watch\":1}}'\n{body}"
    ))
}

/// The next note, within a few seconds.
fn heard(notes: &async_channel::Receiver<Note>) -> Note {
    let mut note = None;
    let end = Instant::now() + Duration::from_secs(5);
    while note.is_none() {
        assert!(Instant::now() < end, "no note");
        note = notes.try_recv().ok();
        std::thread::sleep(Duration::from_millis(5));
    }
    note.unwrap()
}

fn watches(fake: &Fake) -> usize {
    let lines = fake.lines("requests");
    lines
        .iter()
        .filter(|l| l.contains("\"runs.watch\""))
        .count()
}

#[test]
fn a_bridge_that_watches_is_asked_once_and_its_notes_reach_every_view() {
    let fake = watching(
        r#"next; watched "$id"; w=$id; next
say "$w" '{"run":"a","seq":7,"kind":"state"}'
say "$w" '{"run":"b","seq":2,"kind":"activity"}'
answer "$id" '"result":1'; next; answer "$id" '"result":2'; next"#,
    );
    let bridges = fake.bridges(|_| {});
    let box_ = host("box");
    let one = bridges.subscribe(&box_);
    let two = bridges.subscribe(&box_);
    assert!(!bridges.watching(&box_));
    assert_eq!(get(&bridges, &host("box"), "runs.get"), Ok(json!(1)));
    for notes in [&one, &two] {
        assert_eq!(heard(notes), Note::Watching);
        let changed = |run: &str, activity| Note::Changed {
            run: run.into(),
            activity,
        };
        assert_eq!(heard(notes), changed("a", false));
        assert_eq!(heard(notes), changed("b", true));
    }
    assert!(bridges.watching(&box_));
    assert_eq!(get(&bridges, &host("box"), "runs.get"), Ok(json!(2)));
    // One watch for the link, asked before anything else, with no params.
    assert_eq!(watches(&fake), 1);
    let first: Value = serde_json::from_str(&fake.lines("requests")[0]).unwrap();
    assert_eq!(first["request"]["method"], "runs.watch");
    assert_eq!(first["request"]["params"], json!({}));
    assert_eq!(first["id"], first["request"]["id"]);
}

#[test]
fn after_the_watch_ended_it_is_asked_again_once_a_request_succeeds() {
    let fake = watching(
        r#"next; watched "$id"; w=$id; next
say "$w" '{"kind":"ended"}'
answer "$id" '"error":{"code":-32001,"message":"down"}'
next; answer "$id" '"result":1'
next; watched "$id"; next"#,
    );
    let bridges = fake.bridges(|_| {});
    let box_ = host("box");
    let notes = bridges.subscribe(&box_);
    let down = remote(Failure::NotRunning("down".into()));
    assert_eq!(get(&bridges, &host("box"), "runs.get"), down);
    assert_eq!(heard(&notes), Note::Watching);
    assert_eq!(heard(&notes), Note::Ended);
    assert!(!bridges.watching(&box_));
    assert_eq!(watches(&fake), 1);
    assert_eq!(get(&bridges, &host("box"), "runs.get"), Ok(json!(1)));
    assert_eq!(heard(&notes), Note::Watching);
    assert_eq!(watches(&fake), 2);
}

#[test]
fn a_service_that_was_down_when_the_link_opened_is_watched_once_it_answers() {
    let fake = watching(
        r#"next; answer "$id" '"error":{"code":-32001,"message":"workflow service is not running"}'
next; answer "$id" '"result":1'
next; watched "$id"; next"#,
    );
    let bridges = fake.bridges(|_| {});
    let box_ = host("box");
    let _notes = bridges.subscribe(&box_);
    assert_eq!(get(&bridges, &box_, "runs.get"), Ok(json!(1)));
    until("watched", || bridges.watching(&box_));
    assert_eq!(watches(&fake), 2);
}

#[test]
fn a_bridge_that_does_not_offer_or_refuses_a_watch_is_only_asked() {
    // No "watch" in its hello.
    let fake = Fake::new(r#"hello; next; answer "$id" '"result":1'; next"#);
    let bridges = fake.bridges(|_| {});
    let notes = bridges.subscribe(&host("box"));
    assert_eq!(get(&bridges, &host("box"), "runs.get"), Ok(json!(1)));
    assert_eq!(watches(&fake), 0);
    assert!(notes.try_recv().is_err());

    let fake = watching(
        r#"next; answer "$id" '"error":{"code":-32601,"message":"unknown method"}'
next; answer "$id" '"result":1'; next; answer "$id" '"result":2'; next"#,
    );
    let bridges = fake.bridges(|_| {});
    let box_ = host("box");
    let notes = bridges.subscribe(&box_);
    for result in [1, 2] {
        assert_eq!(get(&bridges, &host("box"), "runs.get"), Ok(json!(result)));
    }
    assert_eq!(watches(&fake), 1);
    assert!(!bridges.watching(&box_));
    assert!(notes.try_recv().is_err());
}

#[test]
fn notes_are_no_sign_of_life_for_a_request_without_an_answer() {
    let fake = watching(
        r#"next; watched "$id"; w=$id
while IFS= read -r line; do
  printf '%s\n' "$line" >> "$dir/requests"
  while :; do say "$w" '{"run":"a","seq":1,"kind":"activity"}' || exit; sleep 0.05; done
done"#,
    );
    let bridges = fake.bridges(|limits| limits.answer = Duration::from_millis(600));
    let box_ = host("box");
    let _notes = bridges.subscribe(&box_);
    let lost = remote(Failure::Lost);
    assert_eq!(get(&bridges, &host("box"), "runs.get"), lost);
    until("the link was dropped", || gone(fake.pids()[0]));
    assert!(!bridges.watching(&box_));
    assert_eq!(get(&bridges, &host("box"), "runs.get"), lost);
    assert_eq!(fake.pids().len(), 2);
}

#[test]
fn a_watched_link_stays_while_a_view_needs_it_and_no_longer() {
    let fake = watching(r#"next; watched "$id"; next; answer "$id" '"result":1'; next"#);
    let bridges = fake.bridges(|limits| limits.idle = Duration::from_millis(100));
    let box_ = host("box");
    let notes = bridges.subscribe(&box_);
    assert_eq!(get(&bridges, &host("box"), "runs.get"), Ok(json!(1)));
    assert_eq!(heard(&notes), Note::Watching);
    std::thread::sleep(Duration::from_millis(800));
    assert!(!gone(fake.pids()[0]), "closed while watched");
    drop(notes);
    until("the unused link was closed", || gone(fake.pids()[0]));
}

#[test]
fn a_lost_link_ends_the_watch() {
    let fake = watching(r#"next; watched "$id"; next; answer "$id" '"result":1'; sleep 0.3"#);
    let bridges = fake.bridges(|_| {});
    let box_ = host("box");
    let notes = bridges.subscribe(&box_);
    assert_eq!(get(&bridges, &host("box"), "runs.get"), Ok(json!(1)));
    assert_eq!(heard(&notes), Note::Watching);
    assert_eq!(heard(&notes), Note::Ended);
    assert!(!bridges.watching(&box_));
}

/// A machine's server, as the app is connected to it: the route offered over
/// that connection, and the server's end of it.
struct Served {
    far: Connection,
    _near: Arc<Connection>,
}

impl Served {
    fn offered(bridges: &Bridges, key: &str) -> Self {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let near = std::net::TcpStream::connect(listener.local_addr().unwrap()).unwrap();
        let (far, _) = listener.accept().unwrap();
        let connection = |socket, name: &str| {
            Connection::plain(pi_rpc::remote::Stream::Tcp(socket), name.into()).unwrap()
        };
        let near = Arc::new(connection(near, "server"));
        let far = connection(far, "app");
        let route = bridges.offer(key, &near);
        let incoming = near.incoming();
        // The app's reader of that connection.
        std::thread::spawn(move || {
            while let Ok(message) = incoming.recv_blocking() {
                route.deliver(&message);
            }
        });
        Self { far, _near: near }
    }

    /// The next message the app sends, of `kind`.
    fn sent(&self, kind: &str) -> Value {
        let message = pi_rpc::remote::plain::first_message(&self.far, Duration::from_secs(5));
        let message = message.expect("a message");
        assert_eq!(message["type"], kind, "{message}");
        message
    }

    fn say(&self, id: &str, line: &str) {
        let output = wire::workflows_output(id, line.into()).unwrap();
        self.far.send(&output).unwrap();
    }

    /// The app opens a stream, and its bridge says `hello`.
    fn opened(&self, hello: &str) -> String {
        let id = self.sent("workflows_open")["id"]
            .as_str()
            .unwrap()
            .to_owned();
        self.far.send(&wire::workflows_opened(&id)).unwrap();
        self.say(&id, hello);
        id
    }

    /// The next request line, and its id.
    fn request(&self) -> (u64, Value) {
        let message = self.sent("workflows_input");
        let line: Value = serde_json::from_str(message["line"].as_str().unwrap()).unwrap();
        (line["id"].as_u64().unwrap(), line["request"].clone())
    }

    fn answer(&self, stream: &str, id: u64, result: Value) {
        let response = json!({"jsonrpc":"2.0","v":1,"id":id,"result":result});
        self.say(stream, &json!({"id":id,"response":response}).to_string());
    }

    fn not_installed(&self, stream: &str) {
        let closed = WorkflowsClosed {
            not_installed: true,
            ..WorkflowsClosed::new("gentle-workflows is not installed on this machine")
        };
        self.far
            .send(&wire::workflows_closed(stream, &closed))
            .unwrap();
    }
}

const HELLO: &str = r#"{"bridge":1,"engine":"0.0.1","running":true}"#;

#[test]
fn an_offered_server_carries_the_bridge_and_ssh_is_not_run() {
    let fake = Fake::new(ECHO);
    let bridges = fake.bridges(|_| {});
    let served = Served::offered(&bridges, "ssh://box");
    std::thread::scope(|scope| {
        let call = scope.spawn(|| get(&bridges, &host("box"), "runs.get"));
        let stream = served.opened(HELLO);
        let (id, request) = served.request();
        assert_eq!(request["method"], "runs.get");
        served.answer(&stream, id, json!("there"));
        assert_eq!(call.join().unwrap(), Ok(json!("there")));
    });
    assert_eq!(fake.pids(), [0; 0]);
}

#[test]
fn a_server_without_the_engine_or_too_slow_leaves_it_to_ssh() {
    let fake = Fake::new(ECHO);
    let bridges = fake.bridges(|limits| limits.server = Duration::from_millis(300));
    let served = Served::offered(&bridges, "ssh://box");
    std::thread::scope(|scope| {
        let call = scope.spawn(|| get(&bridges, &host("box"), "runs.get"));
        let id = served.sent("workflows_open")["id"]
            .as_str()
            .unwrap()
            .to_owned();
        served.far.send(&wire::workflows_opened(&id)).unwrap();
        served.not_installed(&id);
        assert_eq!(call.join().unwrap(), Ok(json!("box")));
    });
    // One that never answers is waited for only that long.
    let _wedged = Served::offered(&bridges, "ssh://other");
    let asked = Instant::now();
    assert_eq!(
        get(&bridges, &host("other"), "runs.get"),
        Ok(json!("other"))
    );
    assert!(asked.elapsed() < Duration::from_secs(5));
}

#[test]
fn a_machine_only_a_server_reaches_says_when_it_cannot() {
    let fake = Fake::new(ECHO);
    let bridges = fake.bridges(|_| {});
    let paired = Target::Server("SHA256:abc".into());
    let none = remote(Failure::NoServer);
    assert_eq!(get(&bridges, &paired, "runs.get"), none);
    let served = Served::offered(&bridges, "SHA256:abc");
    std::thread::scope(|scope| {
        let call = scope.spawn(|| get(&bridges, &paired, "runs.get"));
        let id = served.sent("workflows_open")["id"]
            .as_str()
            .unwrap()
            .to_owned();
        served.far.send(&wire::workflows_opened(&id)).unwrap();
        served.not_installed(&id);
        assert_eq!(call.join().unwrap(), remote(Failure::NotInstalled));
    });
    assert_eq!(fake.pids(), [0; 0]);
}

#[test]
fn a_link_in_use_is_never_moved_to_another_path() {
    let fake = Fake::new(ECHO);
    let bridges = fake.bridges(|_| {});
    assert_eq!(get(&bridges, &host("box"), "runs.get"), Ok(json!("box")));
    let served = Served::offered(&bridges, "ssh://box");
    assert_eq!(get(&bridges, &host("box"), "runs.get"), Ok(json!("box")));
    assert!(served.far.incoming().try_recv().is_err());
}

#[test]
fn a_request_sent_through_the_server_is_never_sent_again_over_ssh() {
    let fake = Fake::new(ECHO);
    let bridges = fake.bridges(|_| {});
    let served = Served::offered(&bridges, "ssh://box");
    std::thread::scope(|scope| {
        let call = scope.spawn(|| get(&bridges, &host("box"), "approvals.respond"));
        served.opened(HELLO);
        served.request();
        served.far.finish();
        drop(served);
        assert_eq!(call.join().unwrap(), remote(Failure::Lost));
    });
    assert_eq!(fake.requests(), 0);
}

#[test]
fn a_watch_and_its_notes_go_through_the_server_too() {
    let fake = Fake::new(ECHO);
    let bridges = fake.bridges(|_| {});
    let served = Served::offered(&bridges, "SHA256:abc");
    let paired = Target::Server("SHA256:abc".into());
    let notes = bridges.subscribe(&paired);
    std::thread::scope(|scope| {
        let call = scope.spawn(|| get(&bridges, &paired, "runs.get"));
        let stream = served.opened(r#"{"bridge":1,"watch":1}"#);
        let (watch, request) = served.request();
        assert_eq!(request["method"], "runs.watch");
        served.answer(&stream, watch, json!({"watching":true}));
        let (id, _) = served.request();
        served.answer(&stream, id, json!(1));
        assert_eq!(call.join().unwrap(), Ok(json!(1)));
        assert_eq!(heard(&notes), Note::Watching);
    });
}
