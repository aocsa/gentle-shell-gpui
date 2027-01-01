use super::bridge::*;
use serde_json::{Value, json};

fn ssh(destination: &str, port: Option<u16>) -> SshTarget {
    match Target::ssh(destination, port) {
        Ok(Target::Ssh(target)) => target,
        other => panic!("{destination}: {other:?}"),
    }
}

/// The engine's installed bridge (`packages/cli/ssh.ts`), word for word.
const INSTALLED: &str = concat!(
    r#"exec /bin/sh -c 'r="$HOME/.local/share/gentle-workflows"; "#,
    r#"[ -x "$r/current/bin/gentle-workflows" ] || { echo gw-not-installed >&2; exit 127; }; "#,
    r#"unset GENTLE_WORKFLOWS_HOST; export GENTLE_WORKFLOWS_HOME="$HOME/.gentle-workflows" PATH="$r/current/node/bin:$PATH" NODE_NO_WARNINGS=1; "#,
    r#"exec "$r/current/bin/gentle-workflows" bridge'"#,
);

#[test]
fn ssh_gets_the_engines_options_then_the_destination_and_the_installed_bridge() {
    let options = [
        "-T",
        "-a",
        "-x",
        "-o",
        "BatchMode=yes",
        "-o",
        "ConnectTimeout=15",
        "-o",
        "ClearAllForwardings=yes",
        "-o",
        "ServerAliveInterval=10",
        "-o",
        "ServerAliveCountMax=3",
    ];
    let expected = |port: &[&str], destination: &str| -> Vec<String> {
        options
            .iter()
            .chain(port)
            .chain(&["--", destination, INSTALLED])
            .map(|s| s.to_string())
            .collect()
    };
    assert_eq!(
        ssh_arguments(&ssh("me@box", Some(2222))),
        expected(&["-p", "2222"], "me@box")
    );
    // Without a port ssh's own configuration chooses.
    assert_eq!(
        ssh_arguments(&ssh("zeno-01", None)),
        expected(&[], "zeno-01")
    );
}

#[test]
fn only_plain_logins_are_targets() {
    for destination in [
        "box",
        "zeno-01",
        "presto-286-gcn-01",
        "me@build.example.com",
        "first.last+ci@host_1",
        "me@192.0.2.7",
        "me@fd00::2",
        "fe80::1%en0",
    ] {
        assert_eq!(ssh(destination, None).destination(), destination);
    }
    assert_eq!(ssh("box", Some(2200)).port(), Some(2200));
    for destination in [
        "",
        "-oProxyCommand=touch x",
        "-box",
        "me@-box",
        "-me@box",
        "me@",
        "@box",
        "a@b@c",
        "box name",
        "box\nname",
        "box;id",
        "box|id",
        "box&id",
        "$(id)",
        "`id`",
        "box'",
        "box\"",
        "box\\x",
        "box<x",
        "box>x",
        "box(x)",
        "box*",
        "box?",
        "{a,b}",
        "box#x",
        "!box",
        "~box",
        "box/",
        "ssh://box",
        "[::1]",
        "bóx",
    ] {
        assert_eq!(
            Target::ssh(destination, None),
            Err(BadDestination),
            "{destination:?}"
        );
    }
    assert_eq!(Target::ssh("box", Some(0)), Err(BadDestination));
}

#[test]
fn a_request_is_wrapped_and_bounded_as_the_bridge_bounds_it() {
    let line = request_line(7, "runs.get", &json!({"id":"r"})).unwrap();
    assert!(line.starts_with(r#"{"id":7,"request":{"#), "{line}");
    assert!(line.ends_with("}\n") && line.matches('\n').count() == 1);
    assert_eq!(
        serde_json::from_str::<Value>(&line).unwrap(),
        json!({"id":7,"request":{"jsonrpc":"2.0","v":1,"id":7,"method":"runs.get","params":{"id":"r"}}})
    );
    let sized = |method: &str, bytes: usize| {
        request_line(1, method, &json!({"x":"a".repeat(bytes)})).map(|_| ())
    };
    assert_eq!(sized("review.launch", 127 * 1024), Ok(()));
    assert_eq!(sized("review.launch", 128 * 1024), Err(Failure::TooLarge));
    for method in [
        "templates.import",
        "templates.publish",
        "templates.validate",
    ] {
        assert_eq!(sized(method, 511 * 1024), Ok(()), "{method}");
        assert_eq!(
            sized(method, 512 * 1024),
            Err(Failure::TooLarge),
            "{method}"
        );
    }
}

#[test]
fn only_a_hello_greets_and_only_protocol_one_is_spoken() {
    for noise in [
        "Welcome to box",
        "{broken",
        "[1]",
        r#"{"motd":1}"#,
        r#"{"bridge":"1"}"#,
        "",
    ] {
        assert_eq!(greeting(noise.as_bytes()), None, "{noise}");
    }
    let hello = |line: &str| greeting(line.as_bytes());
    assert_eq!(
        hello("{\"bridge\":1,\"engine\":\"9.9.9\",\"running\":false}\r\n"),
        Some(Ok(()))
    );
    assert_eq!(
        hello(r#"{"bridge":2}"#),
        Some(Err(Failure::Incompatible(Some(2))))
    );
    assert_eq!(
        hello(r#"{"bridge":1.5}"#),
        Some(Err(Failure::Incompatible(None)))
    );
}

#[test]
fn each_answer_says_what_happened_to_its_request() {
    let read = |response: Value| answer(json!({"id":7,"response":response}).to_string().as_bytes());
    let reply = |fields: Value| {
        let mut response = json!({"jsonrpc":"2.0","v":1,"id":7});
        for (key, value) in fields.as_object().unwrap() {
            response[key] = value.clone();
        }
        read(response)
    };
    let error = |code: i64, message: &str| reply(json!({"error":{"code":code,"message":message}}));
    assert_eq!(reply(json!({"result":[1]})), Some((7, Ok(json!([1])))));
    for (code, failure) in [
        (
            -32001,
            Failure::NotRunning("why\u{1b}[2J\nnot".replace(['\u{1b}', '\n'], " ")),
        ),
        (-32002, Failure::Lost),
        (-32003, Failure::TooLarge),
        (-32600, Failure::Incompatible(None)),
        (-32000, Failure::Service("why\u{1b}[2J\nnot".into())),
        (-32601, Failure::Service("why\u{1b}[2J\nnot".into())),
    ] {
        assert_eq!(
            error(code, "why\u{1b}[2J\nnot"),
            Some((7, Err(failure))),
            "{code}"
        );
    }
    assert_eq!(
        read(json!({"jsonrpc":"2.0","v":2,"id":7,"result":[]})),
        Some((7, Err(Failure::Incompatible(None))))
    );
    // Whether it was done cannot be told from these.
    assert_eq!(
        read(json!({"jsonrpc":"2.0","v":1,"id":8,"result":[]})),
        Some((7, Err(Failure::Lost)))
    );
    assert_eq!(reply(json!({})), Some((7, Err(Failure::Lost))));
    for line in [
        "noise",
        r#"{"bridge":1}"#,
        r#"{"id":null,"response":{"error":{"code":-32700,"message":"invalid JSON"}}}"#,
        r#"{"id":7}"#,
    ] {
        assert_eq!(answer(line.as_bytes()), None, "{line}");
    }
}

#[test]
fn an_end_before_the_hello_is_a_missing_install_or_an_unreachable_machine() {
    assert_eq!(
        ended_before_greeting("Warning: added box\r\ngw-not-installed\r\n"),
        Failure::NotInstalled
    );
    for said in [
        "ssh: connect to host box port 22: Connection refused",
        "me@box: Permission denied (publickey).",
        "Host key verification failed.",
    ] {
        assert_eq!(
            ended_before_greeting(&format!("motd\n{said}\n\n")),
            Failure::Unreachable(said.into())
        );
    }
    assert_eq!(
        ended_before_greeting(""),
        Failure::Unreachable(String::new())
    );
    // Nothing that could rewrite a terminal or reorder the text, and bounded.
    let Failure::Unreachable(said) =
        ended_before_greeting(&format!("{}\u{1b}[31m\u{202e}end", "x".repeat(1000)))
    else {
        panic!()
    };
    assert!(said.ends_with(" [31m end"), "{said}");
    assert_eq!(said.chars().count(), 300);
}

#[test]
fn only_an_ssh_machine_key_names_a_remote_service() {
    assert_eq!(
        Target::machine("ssh://me@box:2222"),
        Target::ssh("me@box", Some(2222)).map_err(|_| NoTarget::Refused)
    );
    // Paired and tailnet machines have no SSH to reach, and none of them is
    // ever this computer.
    for key in [
        "SHA256:abc",
        "tailscale://box:47471",
        "local://this-machine",
        "box",
        "",
    ] {
        assert_eq!(Target::machine(key), Err(NoTarget::NotSsh), "{key:?}");
    }
    // Their server does reach those two.
    for key in ["SHA256:abc", "tailscale://box:47471"] {
        assert_eq!(
            Target::server(key),
            Some(Target::Server(key.into())),
            "{key:?}"
        );
    }
    for key in ["local://this-machine", "ssh://me@box", "box", ""] {
        assert_eq!(Target::server(key), None, "{key:?}");
    }
    // An address the machine list takes but no shell may read.
    for key in ["ssh://me@box(1)", "ssh://"] {
        assert_eq!(Target::machine(key), Err(NoTarget::Refused), "{key:?}");
    }
}

#[test]
fn only_answers_that_never_came_may_have_been_done() {
    for failure in [Failure::Lost, Failure::Invalid, Failure::Incompatible(None)] {
        assert!(failure.may_be_done(), "{failure:?}");
    }
    for failure in [
        Failure::Unreachable(String::new()),
        Failure::NotInstalled,
        Failure::NotRunning(String::new()),
        // The hello's number: refused before anything was sent.
        Failure::Incompatible(Some(2)),
        Failure::TooLarge,
        Failure::Busy,
        Failure::Service("no".into()),
    ] {
        assert!(!failure.may_be_done(), "{failure:?}");
    }
}

#[test]
fn folders_of_another_machine_compare_as_it_spells_them() {
    assert!(same_remote_folder("/srv/app", "/srv/app/"));
    assert!(same_remote_folder("/", "/"));
    for other in [
        "/srv/App",
        "/srv/app2",
        "/srv",
        "/srv/app/sub",
        "/srv/./app",
        "",
    ] {
        assert!(!same_remote_folder("/srv/app", other), "{other:?}");
    }
}

#[test]
fn a_hello_says_whether_it_watches_and_notes_say_what_changed() {
    assert!(offers_watch(br#"{"bridge":1,"watch":1}"#));
    for hello in [r#"{"bridge":1}"#, r#"{"bridge":1,"watch":2}"#, "motd"] {
        assert!(!offers_watch(hello.as_bytes()), "{hello}");
    }
    let note_of = |event: &str| note(format!(r#"{{"id":4,"event":{event}}}"#).as_bytes());
    let changed = |activity| Note::Changed {
        run: "a".into(),
        activity,
    };
    for (event, said) in [
        (
            r#"{"run":"a","seq":7,"kind":"state"}"#,
            Some(changed(false)),
        ),
        (
            r#"{"run":"a","seq":7,"kind":"activity"}"#,
            Some(changed(true)),
        ),
        // A kind from a newer engine may change anything.
        (
            r#"{"run":"a","seq":7,"kind":"other"}"#,
            Some(changed(false)),
        ),
        (r#"{"kind":"ended"}"#, Some(Note::Ended)),
        (r#"{"kind":"state"}"#, None),
    ] {
        assert_eq!(note_of(event), Some((4, said)), "{event}");
    }
    let answered = br#"{"id":4,"response":{"jsonrpc":"2.0","v":1,"id":4,"result":1}}"#;
    assert_eq!(note(answered), None);
    assert_eq!(note(b"motd"), None);
}

#[test]
fn a_target_names_its_machine_as_the_list_does() {
    for key in [
        "ssh://me@box",
        "ssh://me@box:2222",
        "SHA256:abc",
        "tailscale://box:47471",
    ] {
        let target = Target::server(key)
            .map_or_else(|| Target::machine(key), Ok)
            .unwrap();
        assert_eq!(target.machine_key().as_deref(), Some(key));
    }
    assert_eq!(Target::Local.machine_key(), None);
}
