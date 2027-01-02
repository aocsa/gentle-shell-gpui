use super::*;
use crate::remote::{
    Stream,
    relay::projects::{QuestionView, ThreadView, project_answer, projects_answer},
};
use std::net::{TcpListener, TcpStream};

fn pair() -> Result<(Connection, Connection)> {
    let listener = TcpListener::bind("127.0.0.1:0")?;
    let client = TcpStream::connect(listener.local_addr()?)?;
    let (server, _) = listener.accept()?;
    Ok((
        Connection::plain(Stream::Tcp(client), "client".into())?,
        Connection::plain(Stream::Tcp(server), "server".into())?,
    ))
}

#[test]
fn a_list_uses_the_latest_snapshot_and_excludes_every_project_member() -> Result<()> {
    let (client, server) = pair()?;
    let peer = std::thread::spawn(move || -> Result<()> {
        let incoming = server.incoming();
        assert_eq!(incoming.recv_blocking()?["type"], "list");
        let get = incoming.recv_blocking()?;
        assert_eq!(get["type"], "project_list");
        let project = ProjectSummary {
            session: "aaaaaaaaaaaaaaaa".into(),
            sessions: vec!["bbbbbbbbbbbbbbbb".into()],
            threads: 0, // The resolved thread still belongs to its project.
            ..Default::default()
        };
        server.send(&json!({"type":"sessions","sessions":[]}))?;
        server.send(&projects_answer("unrelated", &[], &[]))?;
        server.send(&json!({"type":"sessions","sessions":[
            {"id":"aaaaaaaaaaaaaaaa","title":"orchestrator"},
            {"id":"bbbbbbbbbbbbbbbb","title":"resolved"},
            {"id":"cccccccccccccccc","title":"closed","closed":true},
            {"id":"dddddddddddddddd","title":"sleeping","hibernated":true},
            {"id":"ephemeral","title":"unsaved"}
        ]}))?;
        server.send(&projects_answer(
            get["id"].as_str().unwrap(),
            &[project],
            &[],
        ))?;
        server.finish();
        Ok(())
    });
    let sessions = list(&client, &json!({"version":1,"projects":1}))?;
    peer.join().unwrap()?;
    assert_eq!(sessions.len(), 1);
    assert_eq!(sessions[0].id, "dddddddddddddddd");
    assert!(sessions[0].hibernated);
    Ok(())
}

#[test]
fn incomplete_membership_never_exposes_project_threads() {
    let sessions = json!({"sessions":[{"id":"aaaaaaaaaaaaaaaa","title":"unknown"}]});
    let project = ProjectSummary {
        threads: 1,
        ..Default::default()
    };
    assert!(ordinary(&sessions, &projects_answer("p", &[project], &[])).is_err());
    assert!(ordinary(&sessions, &json!({"type":"error"})).is_err());
}

#[test]
fn a_remote_member_can_be_stopped_but_cannot_be_prompted_here() -> Result<()> {
    let (client, server) = pair()?;
    let peer = std::thread::spawn(move || -> Result<()> {
        let view = ProjectView {
            id: "project".into(),
            machine: "here".into(),
            session: "main".into(),
            threads: vec![ThreadView {
                session: "worker".into(),
                machine: "there".into(),
                ..Default::default()
            }],
            ..Default::default()
        };
        for _ in 0..3 {
            let packet = server.incoming().recv_blocking()?;
            assert_eq!(packet["type"], "project_get");
            server.send(&project_answer(packet["id"].as_str().unwrap(), &view))?;
        }
        server.finish();
        Ok(())
    });
    project_member(&client, "project", "worker", Action::Stop)?;
    assert!(project_member(&client, "project", "worker", Action::Prompt).is_err());
    assert!(project_member(&client, "project", "unknown", Action::Stop).is_err());
    peer.join().unwrap()?;
    Ok(())
}

#[test]
fn prompts_require_an_idle_snapshot_with_no_open_dialogs() {
    assert!(can_prompt(&json!({"state":{}, "questions":[]})));
    for snapshot in [
        json!({}),
        json!({"state":{"isStreaming": true}}),
        json!({"state":{"isCompacting": true}}),
        json!({"state":{"pendingMessageCount": 1}}),
        json!({"state":{},"questions":[{"id":"dialog"}]}),
    ] {
        assert!(!can_prompt(&snapshot), "{snapshot}");
    }
}

#[test]
fn answers_require_the_matching_dialog_and_session() -> Result<()> {
    let (client, server) = pair()?;
    server.send(&json!({"id":"other","type":"resolved","session":"ours"}))?;
    server.send(&json!({"id":"dialog","type":"resolved","session":"other"}))?;
    assert!(answer(&client, "ours", "dialog", &UiAnswer::Cancelled).is_err());
    Ok(())
}

#[test]
fn project_questions_and_unavailable_workers_block_writes() {
    let mut view = ProjectView::default();
    let mut thread = ThreadView::default();
    assert!(writable(&view, Some(&thread)).is_ok());
    thread.archived = true;
    assert!(writable(&view, Some(&thread)).is_err());
    thread.archived = false;
    thread.offline = Some("disconnected".into());
    assert!(writable(&view, Some(&thread)).is_err());
    thread.offline = None;
    thread.question = Some(QuestionView::default());
    assert!(writable(&view, Some(&thread)).is_err());
    thread.questions.push(thread.question.take().unwrap());
    assert!(writable(&view, Some(&thread)).is_err());
    view.questions.push(QuestionView::default());
    assert!(writable(&view, None).is_err());
}

#[test]
fn compaction_errors_are_matched_by_session() -> Result<()> {
    let (client, server) = pair()?;
    let failed = json!({"type":"compaction_end","errorMessage":"Summary failed."});
    server.send(&relay::event("other", failed.clone()))?;
    server.send(&relay::response("main", "ours", json!({"success":true})))?;
    assert_eq!(
        compact_reply(&client, "main", "ours")?["record"]["success"],
        true
    );
    server.send(&relay::event("main", failed))?;
    assert!(
        compact_reply(&client, "main", "second")
            .unwrap_err()
            .to_string()
            .contains("Summary failed.")
    );
    Ok(())
}

#[test]
fn only_a_legacy_greeting_can_skip_project_membership() -> Result<()> {
    let (client, server) = pair()?;
    for hello in [
        json!({"version":2}),
        json!({"version":1,"projects":false}),
        json!({"version":1,"projects":0}),
    ] {
        assert!(list(&client, &hello).is_err());
    }
    assert!(server.incoming().try_recv().is_err());
    let peer = std::thread::spawn(move || -> Result<()> {
        for _ in 0..3 {
            assert_eq!(server.incoming().recv_blocking()?["type"], "list");
            server.send(
                &json!({"type":"sessions","sessions":[{"id":"aaaaaaaaaaaaaaaa",
                "title":"old","state":"waiting","cwd":"/work"}]}),
            )?;
        }
        server.finish();
        Ok(())
    });
    let hello = json!({"version":1});
    assert_eq!(list(&client, &hello)?[0].id, "aaaaaaaaaaaaaaaa");
    let info = session_for_action(&client, &hello, "aaaaaaaaaaaaaaaa", Action::History)?;
    assert_eq!(info.cwd.as_deref(), Some("/work"));
    let err = check_session(&client, &hello, "aaaaaaaaaaaaaaaa", Action::Answer).unwrap_err();
    assert!(
        err.to_string()
            .contains("Answer this question in Gentle Shell")
    );
    peer.join().unwrap()?;
    Ok(())
}

#[test]
fn preview_keeps_early_text_and_ends_at_the_first_assistant_boundary() -> Result<()> {
    let (client, server) = pair()?;
    let peer = std::thread::spawn(move || -> Result<()> {
        let request = server.incoming().recv_blocking()?;
        let send = |session, kind, delta| {
            let record = json!({"type":"message_update",
                "assistantMessageEvent":{"type":kind,"delta":delta}});
            server.send(&relay::event(session, record))
        };
        send("other", "text_delta", "unrelated")?;
        send("main", "thinking_delta", "hidden")?;
        send("main", "text_delta", "Hello")?;
        server.send(&relay::response(
            "main",
            request["id"].as_str().unwrap(),
            json!({"success":true}),
        ))?;
        send("main", "text_delta", " world")?;
        server.send(&relay::event(
            "main",
            json!({"type":"message_end","message":{"role":"assistant"}}),
        ))?;
        send("main", "text_delta", "another turn")?;
        server.finish();
        Ok(())
    });
    let preview = prompt_preview(client, "main", json!({"type":"prompt","message":"test"}))?;
    let mut updates = vec![];
    preview.follow(|s| updates.push(s.to_string()));
    peer.join().unwrap()?;
    assert_eq!(updates, ["Hello", " world"]);
    Ok(())
}

#[test]
fn refused_prompts_do_not_expose_previews() -> Result<()> {
    let (client, server) = pair()?;
    let peer = std::thread::spawn(move || -> Result<()> {
        let request = server.incoming().recv_blocking()?;
        server.send(&relay::event(
            "main",
            json!({"type":"message_update",
            "assistantMessageEvent":{"type":"text_delta","delta":"wrong"}}),
        ))?;
        server.send(&relay::response(
            "main",
            request["id"].as_str().unwrap(),
            json!({"success":false,"error":"busy"}),
        ))?;
        server.finish();
        Ok(())
    });
    let result = prompt_preview(client, "main", json!({"type":"prompt","message":"hello"}));
    peer.join().unwrap()?;
    assert!(result.err().unwrap().to_string().contains("busy"));
    Ok(())
}

#[test]
fn handled_commands_do_not_preview_another_turn() -> Result<()> {
    let (client, server) = pair()?;
    let peer = std::thread::spawn(move || -> Result<()> {
        let request = server.incoming().recv_blocking()?;
        let record = json!({"type":"message_update",
            "assistantMessageEvent":{"type":"text_delta","delta":"another turn"}});
        server.send(&relay::event("main", record.clone()))?;
        server.send(&relay::response(
            "main",
            request["id"].as_str().unwrap(),
            json!({"success":true, "data":{"disposition":"handled"}}),
        ))?;
        server.send(&relay::event("main", record))?;
        server.finish();
        Ok(())
    });
    let preview = prompt_preview(client, "main", json!({"type":"prompt","message":"/help"}))?;
    preview.follow(|_| panic!("command did not start a turn"));
    peer.join().unwrap()?;
    Ok(())
}

#[test]
fn preview_stops_at_worker_changes_and_before_exceeding_the_byte_budget() {
    let mut text = PreviewText::default();
    assert!(text.record(&json!({"type":"agent_replaced"})));
    text.body.push_str(&"a".repeat(256 * 1024 - 1));
    let record = json!({"type":"message_update",
        "assistantMessageEvent":{"type":"text_delta","delta":"é"}});
    assert!(text.record(&relay::event("main", record)));
    assert_eq!(text.body.len(), 256 * 1024 - 1);
}

#[test]
fn preview_separates_text_blocks_like_saved_history() {
    let mut text = PreviewText::default();
    for (index, delta) in [(0, "ret"), (0, "urn"), (2, "42")] {
        let record = json!({"type":"message_update",
            "assistantMessageEvent":{"type":"text_delta","contentIndex":index,"delta":delta}});
        assert!(!text.record(&relay::event("main", record)));
    }
    assert_eq!(text.body, "return\n42");
}

#[test]
fn activity_keeps_the_attachment_but_only_previews_the_first_message() -> Result<()> {
    let (client, server) = pair()?;
    let peer = std::thread::spawn(move || -> Result<()> {
        let request = server.incoming().recv_blocking()?;
        let event = |record| server.send(&relay::event("main", record));
        let text = |delta| {
            event(json!({"type":"message_update",
            "assistantMessageEvent":{"type":"text_delta","delta":delta}}))
        };
        text("Starting")?;
        event(json!({"type":"message_end","message":{"role":"assistant",
            "content":[{"type":"toolCall","id":"tool-1"}]}}))?;
        event(json!({"type":"agent_end","willRetry":true}))?;
        event(json!({"type":"agent_start"}))?;
        server.send(&relay::response(
            "main",
            request["id"].as_str().unwrap(),
            json!({"success":true}),
        ))?;
        server.send(&relay::event("other", json!({"type":"agent_end"})))?;
        server.send(&relay::event(
            "other",
            json!({"type":"tool_execution_start"}),
        ))?;
        event(json!({"type":"tool_execution_start","args":{"command":"private"}}))?;
        event(json!({"type":"tool_execution_update","partialResult":"hidden"}))?;
        event(json!({"type":"agent_end","willRetry":true}))?;
        event(json!({"type":"agent_start"}))?;
        event(json!({"type":"tool_execution_end","result":"private"}))?;
        event(json!({"type":"message_end","message":{"role":"toolResult"}}))?;
        text("Use saved history")?;
        event(json!({"type":"agent_settled"}))?;
        event(json!({"type":"tool_execution_start"}))?;
        server.finish();
        Ok(())
    });
    let stream = prompt_preview(client, "main", json!({"type":"prompt","message":"go"}))?;
    let mut text = vec![];
    let mut changes = 0;
    stream.follow_with_activity(|piece| text.push(piece.map(str::to_owned)), || changes += 1);
    peer.join().unwrap()?;
    assert_eq!(text, [Some("Starting".into()), None]);
    assert_eq!(changes, 4);
    Ok(())
}

#[test]
fn a_tool_turn_that_ended_before_acceptance_cannot_follow_another_turn() -> Result<()> {
    let (client, server) = pair()?;
    let peer = std::thread::spawn(move || -> Result<()> {
        let request = server.incoming().recv_blocking()?;
        let event = |kind| server.send(&relay::event("main", json!({"type":kind})));
        event("tool_execution_start")?;
        event("agent_end")?;
        server.send(&relay::response(
            "main",
            request["id"].as_str().unwrap(),
            json!({"success":true}),
        ))?;
        event("tool_execution_end")?;
        server.finish();
        Ok(())
    });
    let stream = prompt_preview(client, "main", json!({"type":"prompt","message":"go"}))?;
    let mut ended = 0;
    stream.follow_with_activity(
        |piece| {
            assert!(piece.is_none());
            ended += 1;
        },
        || panic!("followed a later turn"),
    );
    peer.join().unwrap()?;
    assert_eq!(ended, 1);
    Ok(())
}
