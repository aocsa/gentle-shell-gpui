use super::*;
use crate::remote::{Stream, plain};
use std::net::{TcpListener, TcpStream};
use std::sync::Arc;

const SESSION: &str = "0123456789abcdef";
const DEADLINE: Duration = Duration::from_secs(4);

fn read(conn: &Connection) -> Value {
    plain::first_message(conn, DEADLINE).expect("expected client message")
}

fn with_server(
    session: Option<&str>,
    serve: impl FnOnce(&Connection, &AtomicBool) + Send + 'static,
) -> Result<Option<Completed>> {
    let listener = TcpListener::bind("127.0.0.1:0")?;
    let client = TcpStream::connect(listener.local_addr()?)?;
    let (stream, _) = listener.accept()?;
    let cancel = Arc::new(AtomicBool::new(false));
    let stop = cancel.clone();
    let worker = std::thread::spawn(move || {
        let server = Connection::plain(Stream::Tcp(stream), "client".into()).unwrap();
        assert_eq!(read(&server), plain::hello());
        server.send(&plain::hello()).unwrap();
        serve(&server, &stop);
        server.finish();
    });
    let (conn, _) = plain::join(Stream::Tcp(client), "server", DEADLINE)?.unwrap();
    let prompt = Prompt {
        session,
        cwd: "/work",
        command: json!({"type":"prompt","message":"hello"}),
    };
    let result = run(conn, prompt, &cancel, |_, _| {});
    worker.join().unwrap();
    result
}

fn attach(server: &Connection, cwd: &str) {
    assert_eq!(read(server), relay::attach(SESSION));
    server
        .send(&relay::snapshot(
            SESSION,
            json!([]),
            json!({"cwd":cwd}),
            vec![],
        ))
        .unwrap();
}

fn start(server: &Connection) {
    attach(server, "/work");
    let request = read(server);
    let id = request["id"].as_str().unwrap();
    assert_eq!(
        request,
        relay::request(SESSION, id, json!({"type":"prompt","message":"hello"}))
    );
    server
        .send(&relay::response(SESSION, id, json!({"success":true})))
        .unwrap();
    server
        .send(&relay::event(SESSION, json!({"type":"agent_start"})))
        .unwrap();
}

#[test]
fn follows_only_the_new_session_through_a_retry() {
    let completed = with_server(None, |server, _| {
        let open = read(server);
        let id = open["id"].as_str().unwrap();
        assert_eq!(open, relay::open(id, "/work"));
        server.send(&relay::opened(id, SESSION)).unwrap();
        start(server);
        server.send(&relay::event("other", json!({"type":"agent_settled", "aborted":true}))).unwrap();
        for event in [
            json!({"type":"message_end","message":{"role":"assistant","content":"first","usage":{"input":10,"output":2}}}),
            json!({"type":"agent_end","willRetry":true}),
            json!({"type":"agent_start"}),
            json!({"type":"message_end","message":{"role":"assistant","content":"second","usage":{"input":11,"output":3}}}),
            json!({"type":"agent_end","willRetry":false}),
            json!({"type":"agent_settled","aborted":false}),
        ] {
            server.send(&relay::event(SESSION, event)).unwrap();
        }
        assert_eq!(read(server), relay::detach(SESSION));
    }).unwrap().unwrap();
    assert_eq!(completed.session, SESSION);
    assert_eq!((completed.input_tokens, completed.output_tokens), (21, 5));
    assert!(!completed.transcript.running);
}

#[test]
fn changed_directory_never_receives_the_prompt() {
    let result = with_server(Some(SESSION), |server, _| {
        attach(server, "/elsewhere");
        assert!(server.incoming().recv_blocking().is_err());
    });
    assert!(
        result
            .err()
            .unwrap()
            .to_string()
            .contains("changed folders")
    );
}

#[test]
fn cancelling_before_the_snapshot_does_not_abort_another_clients_work() {
    let result = with_server(Some(SESSION), |server, cancel| {
        assert_eq!(read(server), relay::attach(SESSION));
        cancel.store(true, Ordering::Relaxed);
        assert!(server.incoming().recv_blocking().is_err());
    });
    assert!(result.err().unwrap().to_string().contains("Stopped"));
}

#[test]
fn a_dialog_is_declined_before_aborting_and_detaching() {
    let result = with_server(Some(SESSION), |server, _| {
        start(server);
        server
            .send(&relay::event(
                SESSION,
                json!({"type":"extension_ui_request","method":"confirm","id":"ask"}),
            ))
            .unwrap();
        assert_eq!(
            read(server),
            relay::answer_to(SESSION, "ask", &UiAnswer::Cancelled)
        );
        assert_eq!(
            read(server),
            relay::request(SESSION, "stop", json!({"type":"abort"}))
        );
        assert_eq!(read(server), relay::detach(SESSION));
    });
    assert!(result.unwrap().is_none());
}
