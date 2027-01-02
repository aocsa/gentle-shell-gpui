use super::*;

struct Scratch(PathBuf);

impl Scratch {
    fn new() -> Self {
        use std::sync::atomic::AtomicUsize;
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        loop {
            let path = std::env::temp_dir().join(format!(
                "direct agent-{}-{}",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            ));
            match fs::create_dir(&path) {
                Ok(()) => return Self(path),
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
                Err(e) => panic!("{e}"),
            }
        }
    }

    fn request(&self, provider: Provider, permissions: Permissions) -> Request<'_> {
        Request {
            provider,
            permissions,
            cwd: &self.0,
            prompt: "hello",
            session_id: None,
            images: vec![],
            model: None,
            effort: None,
        }
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[cfg(unix)]
fn fixture(script: &str) -> Command {
    // An explicit executable avoids changing PATH for parallel test cases.
    let mut cmd = Command::new("/bin/sh");
    cmd.args(["-eu", "-c", script, "fixture"]);
    cmd
}

#[cfg(unix)]
#[test]
fn codex_resumes_with_stdin_prompt_and_deduplicates_completed_messages() {
    let dir = Scratch::new();
    let mut request = dir.request(Provider::Codex, Permissions::ReadOnly);
    request.session_id = Some("session-1");
    request.prompt = "a; echo hello";
    let mut events = Vec::new();
    let cmd = fixture(
        r#"
        test "$*" = 'exec --sandbox read-only --skip-git-repo-check --ignore-user-config --ignore-rules resume session-1 --json -'
        test "$(/bin/cat)" = 'a; echo hello'
        /bin/cat <<'EVENTS'
{"type":"thread.started","thread_id":"session-1"}
{"type":"item.started","item":{"id":"1","type":"command_execution","command":"ls"}}
{"type":"item.completed","item":{"id":"1","type":"command_execution","command":"ls"}}
{"type":"item.completed","item":{"id":"2","type":"agent_message","text":"Hi"}}
{"type":"item.completed","item":{"id":"2","type":"agent_message","text":"Hi"}}
{"type":"turn.completed","usage":{"input_tokens":9,"output_tokens":1}}
EVENTS
    "#,
    );
    let result = run(&request, cmd, &AtomicBool::new(false), |e| events.push(e)).unwrap();
    assert_eq!(result.text, "Hi");
    assert!(result.files.is_empty());
    assert_eq!(result.session_id.as_deref(), Some("session-1"));
    assert_eq!(
        result.usage,
        Some(json!({"input_tokens":9,"output_tokens":1}))
    );
    assert_eq!(
        events,
        [
            Event::Starting(Provider::Codex),
            Event::Tool {
                id: "1".into(),
                label: "ls".into(),
                status: ToolStatus::Running
            },
            Event::Tool {
                id: "1".into(),
                label: "ls".into(),
                status: ToolStatus::Done
            },
            Event::Text("Hi".into()),
        ]
    );
}

#[cfg(unix)]
#[test]
fn codex_lists_completed_outputs_once_and_ignores_failed_or_deleted_files() {
    let dir = Scratch::new();
    let request = dir.request(Provider::Codex, Permissions::WorkspaceWrite);
    let cmd = fixture(
        r#"
        case "$*" in *"--sandbox workspace-write"*) ;; *) exit 1;; esac
        /bin/cat <<'EVENTS'
{"type":"item.started","item":{"type":"file_change","id":"one","changes":[{"kind":"add","path":"aborted"}]}}
{"type":"item.completed","item":{"type":"file_change","id":"two","status":"failed","changes":[{"kind":"add","path":"failed"}]}}
{"type":"item.completed","item":{"type":"file_change","id":"three","changes":[{"kind":"add","path":"a.md"},{"kind":"delete","path":"b.md"},{"kind":"update","path":"./a.md"}]}}
{"type":"turn.completed"}
EVENTS
    "#,
    );
    let result = run(&request, cmd, &AtomicBool::new(false), |_| {}).unwrap();
    assert_eq!(result.files, [dir.0.join("a.md")]);
}

#[cfg(unix)]
#[test]
fn claude_streams_text_once_and_only_reports_successful_edits() {
    let dir = Scratch::new();
    let request = dir.request(Provider::Claude, Permissions::WorkspaceWrite);
    let mut events = Vec::new();
    let cmd = fixture(
        r#"
        case "$*" in *"--restricted --strict-mcp-config --tools Read,Grep,Glob,Edit,Write --permission-mode acceptEdits"*) ;; *) exit 1;; esac
        /bin/cat > input.json
        /bin/cat <<'EVENTS'
{"type":"assistant","message":{"content":[{"type":"tool_use","id":"b","name":"Write","input":{"file_path":"notes.md"}}]}}
{"type":"user","message":{"content":[{"type":"tool_result","tool_use_id":"b"}]}}
{"type":"assistant","message":{"content":[{"type":"tool_use","id":"c","name":"Edit","input":{"file_path":"failed.md"}}]}}
{"type":"user","message":{"content":[{"type":"tool_result","tool_use_id":"c","is_error":true}]}}
{"type":"stream_event","event":{"delta":{"type":"text_delta","text":"Done"}}}
{"type":"stream_event","event":{"delta":{"type":"text_delta","text":"!"}}}
{"type":"assistant","message":{"content":[{"type":"text","text":"Done!"}]}}
{"type":"result","session_id":"s","is_error":false,"result":"Done!"}
EVENTS
    "#,
    );
    let result = run(&request, cmd, &AtomicBool::new(false), |e| events.push(e)).unwrap();
    let input: Value =
        serde_json::from_slice(&fs::read(dir.0.join("input.json")).unwrap()).unwrap();
    assert_eq!(input["message"]["content"][0]["text"], "hello");
    assert_eq!(result.text, "Done!");
    assert_eq!(result.files, [dir.0.join("notes.md")]);
    assert_eq!(result.session_id.as_deref(), Some("s"));
    assert!(matches!(
        &events[4],
        Event::Tool {
            status: ToolStatus::Failed,
            ..
        }
    ));
    assert_eq!(
        &events[5..],
        [Event::Text("Done".into()), Event::Text("!".into())]
    );
}

#[cfg(unix)]
#[test]
fn failed_turn_returns_provider_error() {
    let dir = Scratch::new();
    let request = dir.request(Provider::Codex, Permissions::ReadOnly);
    let cmd =
        fixture(r#"echo '{"type":"turn.failed","error":{"message":"sign in again"}}'; exit 1"#);
    let err = run(&request, cmd, &AtomicBool::new(false), |_| {}).unwrap_err();
    assert_eq!(err.to_string(), "sign in again");
}

#[cfg(unix)]
#[test]
fn abort_stops_the_cli_and_its_tool_process_group() {
    let dir = Scratch::new();
    let request = dir.request(Provider::Codex, Permissions::ReadOnly);
    let cmd = fixture(
        r#"
        /bin/sleep 10 &
        echo "$!" > tool-pid
        echo '{"type":"item.started","item":{"id":"abc","type":"command_execution","command":"waiting"}}'
        wait
    "#,
    );
    let cancel = AtomicBool::new(false);
    let start = Instant::now();
    let err = run(&request, cmd, &cancel, |e| {
        if matches!(e, Event::Tool { .. }) {
            cancel.store(true, Ordering::Relaxed);
        }
    })
    .unwrap_err();
    assert_eq!(err.to_string(), "Stopped.");
    assert!(start.elapsed() < Duration::from_secs(5));
    let pid = fs::read_to_string(dir.0.join("tool-pid")).unwrap();
    let deadline = Instant::now() + Duration::from_secs(2);
    while Command::new("/bin/kill")
        .args(["-0", pid.trim()])
        .stderr(Stdio::null())
        .status()
        .unwrap()
        .success()
    {
        assert!(Instant::now() < deadline, "tool outlived its agent");
        thread::sleep(Duration::from_millis(15));
    }
}

#[test]
fn claude_read_only_embeds_images_and_omits_edit_tools() {
    let dir = Scratch::new();
    let path = dir.0.join("a.JPG");
    fs::write(&path, [0, 1, 2]).unwrap();
    let mut request = dir.request(Provider::Claude, Permissions::ReadOnly);
    request.images.push(&path);
    request.prompt = "";
    request.session_id = Some("session-1");
    let mut cmd = Provider::Claude.command();
    let payload = request.prepare(&mut cmd).unwrap();
    let input: Value = serde_json::from_slice(&payload).unwrap();
    assert_eq!(
        input["message"]["content"][0]["source"],
        json!({"type":"base64","media_type":"image/jpeg","data":"AAEC"})
    );
    let args = cmd
        .get_args()
        .map(|s| s.to_str().unwrap())
        .collect::<Vec<_>>();
    assert!(args.ends_with(&[
        "--resume",
        "session-1",
        "--restricted",
        "--strict-mcp-config",
        "--tools",
        "Read,Grep,Glob",
        "--permission-mode",
        "dontAsk"
    ]));
}

#[test]
fn identifiers_cannot_change_cli_options() {
    let dir = Scratch::new();
    for provider in [Provider::Codex, Provider::Claude] {
        let mut request = dir.request(provider, Permissions::ReadOnly);
        request.model = Some("--unsafe");
        assert!(request.prepare(&mut provider.command()).is_err());
        request.model = Some("provider/model-1.0");
        request.session_id = Some("session:1");
        request.effort = Some("high");
        let mut cmd = provider.command();
        request.prepare(&mut cmd).unwrap();
        let args = cmd
            .get_args()
            .map(|a| a.to_str().unwrap())
            .collect::<Vec<_>>();
        assert!(
            args.windows(4)
                .any(|a| a == ["--model", "provider/model-1.0", "--effort", "high"])
        );
        assert!(args.contains(&"session:1"));
    }
}

#[test]
fn claude_does_not_mix_child_messages_into_the_response_or_hide_errors() {
    let dir = Scratch::new();
    let mut turn = events::Turn::new(None);
    for packet in [
        json!({"type":"assistant","parent_tool_use_id":"child","message":{"content":[{"type":"text","text":"nested"}]}}),
        json!({"type":"result","is_error":true,"errors":["one",null,"two"]}),
    ] {
        turn.read(Provider::Claude, &dir.0, &packet, &mut |_| {
            panic!("unexpected output")
        });
    }
    assert_eq!(
        turn.finish(Provider::Claude, true, "")
            .unwrap_err()
            .to_string(),
        "one\ntwo"
    );
}
