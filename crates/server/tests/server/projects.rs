//! Projects (`docs/projects.md`): an orchestrator session whose threads are
//! sessions of their own, started, told and heard by the server's engine.
//!
//! The agent is [`PROJECT_AGENT`], which the stand-in runs in place of itself
//! in a session of a project (`GENTLE_PROJECT=1`). It keeps its conversation
//! in a file of its own, adds each delivery to it, calls `delivered`, and
//! runs on a task by what its words say: `fail-run` fails, `ask-first` asks
//! "Which color?" and answers with the choice, `ask-briefly` asks "Which
//! size?" for 400 ms and answers "Nobody chose" after, `hold-run` runs until
//! it is stopped or told `settle`, `slower-boot` begins its run 3 s after
//! it was given it, `note-it` sets its line first, `no-words`
//! answers without text, anything
//! else answers "Done: <task>"; told to go on after a crash, it does its last
//! task again. Its answers go to its conversation too, as Pi writes them. A report or a `heard` that starts a turn is
//! answered "Noted", unless it works already. `emit` writes the file `emit`
//! of its folder, as the other stand-in does; `die-at-start` in its folder
//! ends it as it starts, and `die` ends it at once. Everything it does goes to `project.log`, the
//! answers to its calls to `project.log.answers`, each with its file.

use super::*;

use std::time::Instant;

pub(super) const PROJECT_AGENT: &str = r#"#!/bin/sh
file= prev=
for arg; do [ "$prev" = --session ] && file=$arg; prev=$arg; done
[ -n "$file" ] || file="$PWD/conv-$$.jsonl"
: >> "$file"
log="$GENTLE_SHELL_SERVER_DIR/../project.log"
printf 'start %s env=%s args=%s\n' "$file" "$GENTLE_PROJECT" "$*" >> "$log"
if [ -f die-at-start ]; then exit 3; fi
n=0 running= asked=
call() {
  n=$((n+1))
  printf '{"type":"extension_ui_request","id":"call-%s-%s","method":"input","title":"gentle-projects:call","placeholder":"{\\"v\\":1,\\"op\\":\\"%s\\",\\"args\\":%s}"}\n' "$$" "$n" "$1" "$2"
}
start_run() { running=1; printf '{"type":"agent_start"}\n{"type":"turn_start"}\n'; }
end_run() { running=; printf '{"type":"agent_settled","aborted":%s}\n' "$1"; }
say() {
  printf '{"type":"message","message":{"role":"assistant","content":[{"type":"text","text":"%s"}],"stopReason":"stop"}}\n' "$1" >> "$file"
  printf '{"type":"message_end","message":{"role":"assistant","content":[{"type":"text","text":"%s"}],"stopReason":"stop"}}\n' "$1"
}
# Its answer; then, as Pi does, what came for after the run (`followUp`) in
# the same run, each read and answered "Noted".
answer_run() {
  say "$1"
  if [ -s "$file.later" ]; then
    while IFS= read -r _; do
      printf '{"type":"message_end","message":{"role":"custom","content":"later"}}\n{"type":"turn_start"}\n'
      say "Noted"
    done < "$file.later"
    : > "$file.later"
  fi
  end_run false
}
behave() {
  task=$1
  case "$task" in
    *"Go on where you stopped"*)
      task=$(cat "$file.task" 2>/dev/null)
      printf 'go-on %s %s\n' "$file" "$task" >> "$log" ;;
    *) printf '%s' "$task" > "$file.task" ;;
  esac
  case "$task" in
    *fail-run*) start_run
      printf '{"type":"message_end","message":{"role":"assistant","content":[],"stopReason":"error","errorMessage":"model exploded"}}\n'
      end_run false ;;
    *ask-first*) start_run; asked="q-$$"
      printf '{"type":"extension_ui_request","id":"%s","method":"select","title":"Which color?","options":["Red","Blue"]}\n' "$asked" ;;
    *ask-briefly*) start_run
      printf '{"type":"extension_ui_request","id":"b-%s","method":"select","title":"Which size?","options":["S","L"],"timeout":400}\n' "$$"
      ( sleep 1.5; answer_run "Nobody chose" ) & ;;
    *slow-boot*) sleep 1; start_run ;;
    *slower-boot*) sleep 3; start_run ;;
    *hold-run*) start_run ;;
    *no-words*) start_run
      printf '{"type":"message_end","message":{"role":"assistant","content":[],"stopReason":"stop"}}\n'
      end_run false ;;
    *note-it*) start_run
      call tool '{\"tool\":\"project_note\",\"input\":{\"line\":\"Halfway there\"},\"call\":\"c1\"}'
      answer_run "Noted it" ;;
    *) start_run; answer_run "Done: $task" ;;
  esac
}
while IFS= read -r line; do
  case "$line" in
    *extension_ui_response*)
      printf '%s %s\n' "$file" "$line" >> "$log.answers"
      if [ -n "$asked" ]; then
        case "$line" in
          *"\"id\":\"$asked\""*)
            asked=
            choice=$(printf '%s' "$line" | sed -n 's/.*"value":"\([^"]*\)".*/\1/p')
            answer_run "Chose ${choice:-nothing}" ;;
        esac
      fi
      continue ;;
  esac
  id=$(printf '%s' "$line" | sed -n 's/.*"id":"\([^"]*\)".*/\1/p')
  data='{}'
  case "$line" in
    *'"type":"get_state"'*)
      # Slow to say where it keeps its conversation while `state-late` is there.
      if [ -f state-late ]; then continue; fi
      data="{\"isStreaming\":false,\"sessionFile\":\"$file\"}" ;;
    *'"type":"get_messages"'*) data='{"messages":[]}' ;;
    *gentle-projects:deliver*)
      did=$(printf '%s' "$line" | sed -n 's/.*\\"id\\":\\"\([^\\]*\)\\".*/\1/p')
      kind=$(printf '%s' "$line" | sed -n 's/.*\\"kind\\":\\"\([a-z]*\)\\".*/\1/p')
      turn=$(printf '%s' "$line" | sed -n 's/.*\\"turn\\":\([a-z]*\).*/\1/p')
      text=$(printf '%s' "$line" | sed -n 's/.*\\"text\\":\\"\([^\\]*\).*/\1/p')
      if ! grep -q "\"id\":\"$did\"" "$file"; then
        printf '{"type":"custom_message","customType":"gentle-projects","details":{"id":"%s","kind":"%s"}}\n' "$did" "$kind" >> "$file"
        printf 'deliver %s %s %s %s\n' "$file" "$kind" "$turn" "$did" >> "$log"
        printf '%s %s\n' "$file" "$line" >> "$log.raw"
      fi
      printf '{"type":"response","id":"%s","command":"prompt","success":true,"data":{"disposition":"handled"}}\n' "$id"
      call delivered "{\\\"id\\\":\\\"$did\\\"}"
      when=$(printf '%s' "$line" | sed -n 's/.*\\"when\\":\\"\([a-zA-Z]*\)\\".*/\1/p')
      if [ "$turn" = true ] && [ -z "$running" ]; then
        case "$kind" in task) behave "$text" ;; *) start_run; answer_run "Noted" ;; esac
      elif [ -n "$running" ] && [ "$when" = followUp ]; then
        printf '%s\n' "$did" >> "$file.later"
      fi
      continue ;;
    *gentle:desktop*set_permission_mode*)
      mode=$(printf '%s' "$line" | sed -n 's/.*\\"mode\\":\\"\([^\\]*\)\\".*/\1/p')
      request=$(printf '%s' "$line" | sed -n 's/.*\\"requestId\\":\\"\([^\\]*\)\\".*/\1/p')
      printf 'mode %s %s\n' "$file" "$mode" >> "$log"
      printf '{"type":"extension_ui_request","id":"m","method":"setWidget","widgetKey":"gentle-desktop-rpc","widgetLines":["{\\"requestId\\":\\"%s\\",\\"ok\\":true,\\"data\\":{\\"mode\\":\\"%s\\",\\"persisted\\":false}}"]}\n' "$request" "$mode"
      printf '{"type":"response","id":"%s","command":"prompt","success":true,"data":{"disposition":"handled"}}\n' "$id"
      continue ;;
    *'"type":"set_model"'*)
      model=$(printf '%s' "$line" | sed -n 's/.*"provider":"\([^"]*\)".*"modelId":"\([^"]*\)".*/\1\/\2/p')
      printf 'set_model %s %s\n' "$file" "$model" >> "$log"
      if [ -f no-models ]; then
        printf '{"type":"response","id":"%s","command":"set_model","success":false,"error":"Model not found: %s"}\n' "$id" "$model"
        continue
      fi
      # As the real agent: it takes other commands while it changes its model,
      # and the change ends with the effort that is the model's default.
      ( sleep 0.4
        printf 'set_effort %s medium\n' "$file" >> "$log"
        printf '{"type":"response","id":"%s","command":"set_model","success":true,"data":{}}\n' "$id" ) &
      continue ;;
    *'"type":"set_thinking_level"'*)
      printf 'set_effort %s %s\n' "$file" "$(printf '%s' "$line" | sed -n 's/.*"level":"\([^"]*\)".*/\1/p')" >> "$log" ;;
    *'"type":"get_available_models"'*)
      if [ -f no-models ]; then data='{"models":[]}'; else data='{"models":[{"provider":"mock","id":"mock"}]}'; fi ;;
    *'"type":"emit"'*) cat emit ;;
    *'"type":"run"'*) start_run ;;
    *'"type":"settle"'*) answer_run "Settled" ;;
    *'"type":"die"'*) exit 3 ;;
    *'"type":"abort"'*)
      printf 'abort %s\n' "$file" >> "$log"
      if [ -n "$running" ]; then asked=; end_run true; fi ;;
    *'"type":"prompt"'*)
      words=$(printf '%s' "$line" | sed -n 's/.*"message":"\([^"]*\)".*/\1/p')
      printf 'prompt %s %s\n' "$file" "$words" >> "$log"
      how=$(printf '%s' "$line" | sed -n 's/.*"streamingBehavior":"\([a-zA-Z]*\)".*/\1/p')
      printf 'how %s %s\n' "$file" "$how" >> "$log"
      [ -n "$running" ] || behave "$words" ;;
  esac
  printf '{"type":"response","id":"%s","command":"x","success":true,"data":%s}\n' "$id" "$data"
done
"#;

/// A scratch whose sessions of a project run [`PROJECT_AGENT`].
pub(super) fn scratch(name: &str) -> Scratch {
    let scratch = Scratch::new(name);
    let agent = scratch.0.join("project-agent");
    std::fs::write(&agent, PROJECT_AGENT).unwrap();
    use std::os::unix::fs::PermissionsExt as _;
    std::fs::set_permissions(&agent, std::fs::Permissions::from_mode(0o755)).unwrap();
    scratch
}

pub(super) fn folder(scratch: &Scratch) -> String {
    scratch.0.join("project").display().to_string()
}

/// The answer to `message`, whatever else comes meanwhile.
pub(super) fn ask(client: &Connection, message: Value) -> Value {
    let id = message["id"].clone();
    client.send(&message).unwrap();
    loop {
        let reply = plain::first_message(client, Duration::from_secs(20)).expect("an answer");
        if reply["id"] == id && reply["type"] != "response" && reply["type"] != "sessions" {
            return reply;
        }
    }
}

/// A new project in the scratch's folder: its id and orchestrator.
pub(super) fn create(client: &Connection, scratch: &Scratch, name: &str) -> (String, String) {
    let created = ask(
        client,
        json!({"type": "project_create", "id": format!("c-{name}"), "name": name,
            "folder": folder(scratch)}),
    );
    assert_eq!(created["type"], "project_created", "{created}");
    (
        created["project"].as_str().unwrap().into(),
        created["session"].as_str().unwrap().into(),
    )
}

pub(super) fn attach(client: &Connection, session: &str) -> Value {
    client.send(&relay::attach(session)).unwrap();
    next(client, "snapshot")
}

/// The lines of `project.log` (or of its answers) so far.
pub(super) fn log(scratch: &Scratch, answers: bool) -> Vec<String> {
    let name = if answers {
        "project.log.answers"
    } else {
        "project.log"
    };
    std::fs::read_to_string(scratch.0.join(name))
        .unwrap_or_default()
        .lines()
        .map(str::to_string)
        .collect()
}

/// Waits up to 20 s for `holds`, else fails with `what`.
pub(super) fn wait(what: &str, mut holds: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(20);
    while !holds() {
        assert!(Instant::now() < deadline, "never: {what}");
        std::thread::sleep(Duration::from_millis(50));
    }
}

static CALLS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// The engine's answer to call `op` of the attached `session`, whose folder
/// is the scratch's: `{"ok":…}` as the extension reads it.
pub(super) fn call(
    client: &Connection,
    scratch: &Scratch,
    session: &str,
    op: &str,
    args: Value,
) -> Value {
    let id = format!(
        "t-{}",
        CALLS.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
    );
    let placeholder = json!({"v": 1, "op": op, "args": args}).to_string();
    let request = json!({"type": "extension_ui_request", "id": id, "method": "input",
        "title": "gentle-projects:call", "placeholder": placeholder});
    std::fs::write(scratch.0.join("project/emit"), format!("{request}\n")).unwrap();
    client
        .send(&relay::request(session, &id, json!({"type": "emit"})))
        .unwrap();
    let mut answer = None;
    wait(&format!("an answer to {op}"), || {
        answer = log(scratch, true).into_iter().find_map(|line| {
            let record: Value = serde_json::from_str(line.split_once(' ')?.1).ok()?;
            (record["id"] == id.as_str()).then_some(record)
        });
        answer.is_some()
    });
    let value = answer.unwrap()["value"].as_str().unwrap().to_string();
    serde_json::from_str(&value).unwrap()
}

/// [`call`] of a tool.
pub(super) fn tool(
    client: &Connection,
    scratch: &Scratch,
    session: &str,
    name: &str,
    input: Value,
) -> Value {
    call(
        client,
        scratch,
        session,
        "tool",
        json!({"tool": name, "input": input, "call": "x"}),
    )
}

/// The project as `project_get` answers it.
pub(super) fn view(client: &Connection, project: &str) -> Value {
    let id = format!(
        "g-{}",
        CALLS.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
    );
    let answer = ask(
        client,
        json!({"type": "project_get", "id": id, "project": project}),
    );
    assert_eq!(answer["type"], "project", "{answer}");
    answer["project"].clone()
}

/// The thread `name` of the project, once it is there.
pub(super) fn thread(client: &Connection, project: &str, name: &str) -> Value {
    let mut found = Value::Null;
    wait(&format!("thread {name}"), || {
        found = view(client, project)["threads"]
            .as_array()
            .unwrap()
            .iter()
            .find(|thread| thread["name"] == name)
            .cloned()
            .unwrap_or(Value::Null);
        !found.is_null()
    });
    found
}

/// The conversation file the server lists for `session`.
pub(super) fn file_of(client: &Connection, session: &str) -> String {
    let mut file = String::new();
    wait("its conversation file", || {
        client.send(&json!({"type": "list"})).unwrap();
        let listed = next(client, "sessions");
        let entry = listed["sessions"]
            .as_array()
            .unwrap()
            .iter()
            .find(|entry| entry["id"] == session)
            .cloned()
            .unwrap_or(Value::Null);
        file = entry["sessionFile"].as_str().unwrap_or_default().into();
        !file.is_empty()
    });
    file
}

/// What reached the conversation `file`, as the agent was given it: kind,
/// turn, id and text of each delivery, in order.
pub(super) fn delivered(scratch: &Scratch, file: &str) -> Vec<(String, String, String, String)> {
    let raw = std::fs::read_to_string(scratch.0.join("project.log.raw")).unwrap_or_default();
    raw.lines()
        .filter_map(|line| {
            let record: Value = serde_json::from_str(line.strip_prefix(file)?.trim_start()).ok()?;
            let message = record["message"].as_str()?;
            let json = message.strip_prefix("/gentle-projects:deliver ")?;
            let delivery: Value = serde_json::from_str(json).ok()?;
            let text = |field: &str| match &delivery[field] {
                Value::String(text) => text.clone(),
                other => other.to_string(),
            };
            Some((text("kind"), text("turn"), text("id"), text("text")))
        })
        .collect()
}

/// Starts thread `name` with `task` through the orchestrator's tool.
pub(super) fn start(
    client: &Connection,
    scratch: &Scratch,
    main: &str,
    name: &str,
    task: &str,
) -> Value {
    let answer = tool(
        client,
        scratch,
        main,
        "project_start_thread",
        json!({"name": name, "task": task}),
    );
    assert_eq!(answer["ok"], true, "{answer}");
    answer
}

/// Waits for `count` reports in the orchestrator's conversation `file`.
pub(super) fn reports(
    scratch: &Scratch,
    file: &str,
    count: usize,
) -> Vec<(String, String, String, String)> {
    let mut all = Vec::new();
    wait(&format!("{count} reports"), || {
        all = delivered(scratch, file);
        all.iter().filter(|one| one.0 == "report").count() >= count
    });
    all
}

#[test]
fn a_project_is_an_orchestrator_session_with_the_extension_saved_for_its_owner() {
    let scratch = scratch("proj-create");
    let (client, hello) = scratch.client_greeted();
    assert_eq!(hello["projects"], 1, "{hello}");
    let (project, main) = create(&client, &scratch, "Shop");
    wait("the orchestrator started", || {
        log(&scratch, false)
            .iter()
            .any(|line| line.starts_with("start ") && line.contains("env=1"))
    });
    let started = log(&scratch, false).join("\n");
    assert!(started.contains("--extension"), "{started}");
    assert!(
        scratch.0.join("state/extensions/projects.mjs").is_file(),
        "the extension is written"
    );
    let listed = ask(&client, json!({"type": "project_list", "id": "l"}));
    assert_eq!(listed["projects"][0]["id"], project.as_str(), "{listed}");
    assert_eq!(listed["projects"][0]["session"], main.as_str());
    assert_eq!(listed["projects"][0]["name"], "Shop");
    let file = scratch.0.join(format!("state/projects/{project}.json"));
    let saved: Value = serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
    assert_eq!(saved["version"], 1);
    assert_eq!(saved["orchestrator"]["session"], main.as_str());
    use std::os::unix::fs::PermissionsExt as _;
    let mode = std::fs::metadata(&file).unwrap().permissions().mode();
    assert_eq!(mode & 0o777, 0o600);
    let view = view(&client, &project);
    assert_eq!(view["session"], main.as_str());
    assert_eq!(view["settings"]["reacts"], true);
    // Its orchestrator is the project's role.
    attach(&client, &main);
    let hello = call(&client, &scratch, &main, "hello", json!({}));
    assert_eq!(hello["result"]["role"], "orchestrator", "{hello}");
    let tools = hello["result"]["tools"].as_array().unwrap();
    assert!(tools.contains(&json!("project_start_thread")));
    assert!(
        hello["result"]["off"]
            .as_array()
            .unwrap()
            .contains(&json!("orchestrator_*"))
    );
    // Adopted: a session that is one already, or a thread, is refused.
    let refused = ask(
        &client,
        json!({"type": "project_adopt", "id": "a", "session": main}),
    );
    assert_eq!(refused["type"], "error", "{refused}");
    assert_eq!(refused["id"], "a");
}

#[test]
fn an_ordinary_session_is_adopted_and_starts_again_with_the_extension() {
    let scratch = scratch("proj-adopt");
    let client = scratch.client();
    client.send(&relay::open("o", &folder(&scratch))).unwrap();
    let session = next(&client, "opened")["session"]
        .as_str()
        .unwrap()
        .to_string();
    let adopted = ask(
        &client,
        json!({"type": "project_adopt", "id": "a", "session": session, "name": "Kept"}),
    );
    assert_eq!(adopted["type"], "project_adopted", "{adopted}");
    assert_eq!(adopted["session"], session.as_str());
    wait("it starts again as a project", || {
        log(&scratch, false)
            .iter()
            .any(|line| line.contains("env=1"))
    });
    let view = view(&client, adopted["project"].as_str().unwrap());
    assert_eq!(view["name"], "Kept");
}

#[test]
fn three_threads_start_at_once_and_each_reports_once_in_order() {
    let scratch = scratch("proj-three");
    let client = scratch.client();
    let (project, main) = create(&client, &scratch, "Three");
    attach(&client, &main);
    let main_file = file_of(&client, &main);
    for name in ["Alpha", "Beta", "Gamma"] {
        let answer = start(&client, &scratch, &main, name, &format!("research {name}"));
        assert!(
            answer["result"]["text"].as_str().unwrap().contains(name),
            "{answer}"
        );
    }
    let all = reports(&scratch, &main_file, 3);
    let reported: Vec<_> = all.iter().filter(|one| one.0 == "report").collect();
    assert_eq!(reported.len(), 3, "{all:?}");
    for one in &reported {
        assert_eq!(one.1, "true", "a report starts a turn");
    }
    let mut ids: Vec<_> = all.iter().map(|one| one.2.clone()).collect();
    ids.sort();
    ids.dedup();
    assert_eq!(ids.len(), all.len(), "none twice: {all:?}");
    // Only the orchestrator's task came in: nothing heard besides.
    assert!(all.iter().all(|one| one.0 == "report"), "{all:?}");
    let threads = view(&client, &project)["threads"].clone();
    assert_eq!(threads.as_array().unwrap().len(), 3);
    for thread in threads.as_array().unwrap() {
        assert_eq!(thread["run"]["state"], "idle", "{thread}");
        assert!(
            thread["answer"]
                .as_str()
                .unwrap()
                .starts_with("Done: research")
        );
        let file = file_of(&client, thread["session"].as_str().unwrap());
        let tasks = delivered(&scratch, &file);
        assert_eq!(tasks.len(), 1, "{tasks:?}");
        assert_eq!((tasks[0].0.as_str(), tasks[0].1.as_str()), ("task", "true"));
    }
    // Nothing is left to deliver.
    let saved = std::fs::read_to_string(scratch.0.join(format!("state/projects/{project}.json")));
    wait("every delivery confirmed", || {
        let saved: Value = serde_json::from_str(
            &std::fs::read_to_string(scratch.0.join(format!("state/projects/{project}.json")))
                .unwrap(),
        )
        .unwrap();
        saved["deliveries"].as_array().is_some_and(Vec::is_empty)
    });
    drop(saved);
}

#[test]
fn a_report_reaches_a_busy_orchestrator_once() {
    let scratch = scratch("proj-busy");
    let client = scratch.client();
    let (_, main) = create(&client, &scratch, "Busy");
    attach(&client, &main);
    let main_file = file_of(&client, &main);
    client
        .send(&relay::request(&main, "run", json!({"type": "run"})))
        .unwrap();
    next(&client, "response");
    start(&client, &scratch, &main, "Docs", "write docs");
    let all = reports(&scratch, &main_file, 1);
    assert_eq!(all.len(), 1, "{all:?}");
    assert!(all[0].3.contains("Done: write docs"), "{all:?}");
    std::thread::sleep(Duration::from_millis(500));
    assert_eq!(delivered(&scratch, &main_file).len(), 1, "once");
}

#[test]
fn what_a_person_writes_in_a_thread_is_heard_before_its_report() {
    let scratch = scratch("proj-person");
    let client = scratch.client();
    let (project, main) = create(&client, &scratch, "Person");
    attach(&client, &main);
    let main_file = file_of(&client, &main);
    start(&client, &scratch, &main, "Docs", "write docs");
    reports(&scratch, &main_file, 1);
    let docs = thread(&client, &project, "Docs");
    let session = docs["session"].as_str().unwrap();
    attach(&client, session);
    client
        .send(&relay::request(
            session,
            "p",
            json!({"type": "prompt", "message": "also the readme"}),
        ))
        .unwrap();
    let all = reports(&scratch, &main_file, 2);
    let heard: Vec<_> = all.iter().filter(|one| one.0 == "heard").collect();
    assert_eq!(heard.len(), 1, "{all:?}");
    assert_eq!(heard[0].1, "false", "heard starts no turn");
    assert!(heard[0].3.contains("ran without you asking"), "{heard:?}");
    let at = |id: &str| all.iter().position(|one| one.2 == id).unwrap();
    let report = all.iter().rfind(|one| one.0 == "report").unwrap();
    assert!(
        at(&heard[0].2) < at(&report.2),
        "heard comes first: {all:?}"
    );
    assert!(heard[0].3.contains("\"also the readme\""), "{heard:?}");
    assert!(heard[0].3.contains("A person, "), "{heard:?}");
}

#[test]
fn a_question_answered_without_attaching_goes_on_and_is_heard() {
    let scratch = scratch("proj-question");
    let client = scratch.client();
    let (project, main) = create(&client, &scratch, "Ask");
    attach(&client, &main);
    let main_file = file_of(&client, &main);
    start(&client, &scratch, &main, "Colors", "ask-first about colors");
    let mut question = Value::Null;
    wait("the question in the view", || {
        question = thread(&client, &project, "Colors")["question"].clone();
        !question.is_null()
    });
    assert_eq!(question["text"], "Which color?", "{question}");
    // Its choices, whole, for the panel to answer from.
    assert_eq!(question["method"], "select", "{question}");
    assert_eq!(question["options"], json!(["Red", "Blue"]), "{question}");
    let session = thread(&client, &project, "Colors")["session"]
        .as_str()
        .unwrap()
        .to_string();
    let dialog = question["dialog"].as_str().unwrap();
    client
        .send(&relay::answer_to(
            &session,
            dialog,
            &pi_rpc::UiAnswer::Value("Blue".into()),
        ))
        .unwrap();
    next(&client, "resolved");
    let all = reports(&scratch, &main_file, 1);
    let report = all.iter().find(|one| one.0 == "report").unwrap();
    assert!(report.3.contains("Chose Blue"), "{all:?}");
    let heard = all
        .iter()
        .find(|one| one.0 == "heard")
        .expect("the answer is heard");
    assert!(heard.3.contains("Said in thread"), "{heard:?}");
    assert!(
        heard.3.contains("A person answered its question"),
        "{heard:?}"
    );
    assert!(heard.3.contains("\"Blue\""), "{heard:?}");
    assert!(thread(&client, &project, "Colors")["question"].is_null());
}

#[test]
fn a_stop_by_a_person_is_told_and_one_by_the_orchestrator_is_not() {
    let scratch = scratch("proj-stop");
    let client = scratch.client();
    let (project, main) = create(&client, &scratch, "Stops");
    attach(&client, &main);
    let main_file = file_of(&client, &main);
    start(&client, &scratch, &main, "Mine", "hold-run mine");
    start(&client, &scratch, &main, "Theirs", "hold-run theirs");
    let mine = thread(&client, &project, "Mine")["session"]
        .as_str()
        .unwrap()
        .to_string();
    wait("both at work", || {
        let view = view(&client, &project);
        view["threads"]
            .as_array()
            .unwrap()
            .iter()
            .all(|thread| thread["run"]["state"] == "busy")
    });
    // The orchestrator's own stop: nothing comes of it.
    let stopped = tool(
        &client,
        &scratch,
        &main,
        "project_stop_thread",
        json!({"name": "Theirs"}),
    );
    assert_eq!(stopped["ok"], true, "{stopped}");
    // A person's.
    attach(&client, &mine);
    client
        .send(&relay::request(&mine, "a", json!({"type": "abort"})))
        .unwrap();
    let all = reports(&scratch, &main_file, 1);
    std::thread::sleep(Duration::from_millis(800));
    let all_now = delivered(&scratch, &main_file);
    assert_eq!(
        all_now.len(),
        all.len(),
        "the orchestrator's stop says nothing"
    );
    // A run of the orchestrator's task, stopped by a person: Pi Roam reports
    // it too; these words are ours.
    let report = all.iter().find(|one| one.0 == "report").unwrap();
    assert_eq!(
        report.3, "Thread \"Mine\" reported:\nA person stopped this thread.",
        "{all:?}"
    );
    wait("the stops in the log", || {
        log(&scratch, false)
            .iter()
            .filter(|line| line.starts_with("abort "))
            .count()
            == 2
    });
}

#[test]
fn a_failed_run_and_a_failed_start_are_reported() {
    let scratch = scratch("proj-fail");
    let client = scratch.client();
    let (project, main) = create(&client, &scratch, "Fails");
    attach(&client, &main);
    let main_file = file_of(&client, &main);
    start(&client, &scratch, &main, "Broken", "fail-run now");
    let all = reports(&scratch, &main_file, 1);
    assert!(
        all[0].3.contains("Failed: model_error. model exploded"),
        "{all:?}"
    );
    let broken = thread(&client, &project, "Broken");
    assert_eq!(broken["run"]["state"], "failed", "{broken}");
    assert_eq!(broken["run"]["reason"], "model_error", "{broken}");
    // One that doesn't start is a failed thread all the same.
    std::fs::write(scratch.0.join("project/die-at-start"), "").unwrap();
    let answer = tool(
        &client,
        &scratch,
        &main,
        "project_start_thread",
        json!({"name": "Dead", "task": "anything"}),
    );
    assert_eq!(answer["ok"], true, "{answer}");
    let all = reports(&scratch, &main_file, 2);
    let report = all.iter().rfind(|one| one.0 == "report").unwrap();
    assert!(report.3.contains("Failed"), "{all:?}");
    let dead = thread(&client, &project, "Dead");
    assert_eq!(dead["run"]["state"], "failed", "{dead}");
}

#[test]
fn two_projects_with_threads_of_one_name_never_meet() {
    let scratch = scratch("proj-two");
    let client = scratch.client();
    let (first, main_one) = create(&client, &scratch, "One");
    let (second, main_two) = create(&client, &scratch, "Two");
    attach(&client, &main_one);
    attach(&client, &main_two);
    let (file_one, file_two) = (file_of(&client, &main_one), file_of(&client, &main_two));
    start(&client, &scratch, &main_one, "Research", "first research");
    start(&client, &scratch, &main_two, "Research", "second research");
    reports(&scratch, &file_one, 1);
    reports(&scratch, &file_two, 1);
    let one = thread(&client, &first, "Research");
    let two = thread(&client, &second, "Research");
    assert_ne!(one["session"], two["session"]);
    assert_eq!(
        view(&client, &first)["threads"].as_array().unwrap().len(),
        1
    );
    let sent = tool(
        &client,
        &scratch,
        &main_two,
        "project_message_thread",
        json!({"to": "Research", "message": "more of the second"}),
    );
    assert_eq!(sent["ok"], true, "{sent}");
    let file = file_of(&client, two["session"].as_str().unwrap());
    wait("the message reached the second's thread", || {
        delivered(&scratch, &file).len() == 2
    });
    let other = file_of(&client, one["session"].as_str().unwrap());
    assert_eq!(
        delivered(&scratch, &other).len(),
        1,
        "the first's got nothing"
    );
    assert_eq!(delivered(&scratch, &file_one).len(), 1);
    // A thread of one project asking for the other's threads sees its own.
    let listed = tool(&client, &scratch, &main_one, "project_threads", json!({}));
    let text = listed["result"]["text"].as_str().unwrap();
    assert!(
        text.contains("Research") && !text.contains("second"),
        "{text}"
    );
}

#[test]
fn calls_never_reach_an_attached_client() {
    let scratch = scratch("proj-hidden");
    let client = scratch.client();
    let (_, main) = create(&client, &scratch, "Hidden");
    let snapshot = attach(&client, &main);
    assert!(!snapshot.to_string().contains("gentle-projects:call"));
    let answer = call(&client, &scratch, &main, "hello", json!({}));
    assert_eq!(answer["ok"], true);
    client.send(&json!({"type": "list"})).unwrap();
    let deadline = Instant::now() + Duration::from_millis(800);
    while let Some(message) = plain::first_message(&client, Duration::from_millis(200)) {
        assert!(
            !message.to_string().contains("gentle-projects:call"),
            "{message}"
        );
        if message["type"] == "sessions" {
            let entry = message["sessions"]
                .as_array()
                .unwrap()
                .iter()
                .find(|entry| entry["id"] == main.as_str())
                .cloned()
                .unwrap();
            assert!(entry["question"].is_null(), "{entry}");
        }
        if Instant::now() > deadline {
            break;
        }
    }
    // A second client attaching now gets no open call either.
    let other = scratch.client();
    let snapshot = attach(&other, &main);
    assert!(!snapshot.to_string().contains("gentle-projects:call"));
}

#[test]
fn the_section_keeps_its_bytes_until_it_is_written_anew_and_news_is_marked() {
    let scratch = scratch("proj-frozen");
    let client = scratch.client();
    let (project, main) = create(&client, &scratch, "Frozen");
    attach(&client, &main);
    let first = call(&client, &scratch, &main, "begin", json!({"fresh": true}));
    let section = first["result"]["section"].as_str().unwrap().to_string();
    assert!(section.contains("you are its orchestrator"), "{section}");
    let again = call(&client, &scratch, &main, "begin", json!({"fresh": false}));
    assert_eq!(again["result"]["section"], section.as_str());
    assert!(again["result"]["news"].is_null());
    let none = call(&client, &scratch, &main, "news", json!({"at": "message"}));
    assert!(none["result"]["text"].is_null(), "{none}");
    let edited = ask(
        &client,
        json!({"type": "project_edit", "id": "e", "project": project,
            "edit": {"do": "memory", "memory": "- Use tabs", "was": ""}}),
    );
    assert_eq!(edited["type"], "project_edited", "{edited}");
    let news = call(&client, &scratch, &main, "news", json!({"at": "tool"}));
    let text = news["result"]["text"].as_str().unwrap().to_string();
    assert!(text.starts_with("[Projects "), "{text}");
    assert!(text.contains("Use tabs"), "{text}");
    // Confirmed by the next call: told once.
    let kept = call(&client, &scratch, &main, "begin", json!({"fresh": false}));
    assert_eq!(
        kept["result"]["section"],
        section.as_str(),
        "the same bytes"
    );
    assert!(kept["result"]["news"].is_null(), "{kept}");
    let anew = call(&client, &scratch, &main, "begin", json!({"fresh": true}));
    let written = anew["result"]["section"].as_str().unwrap();
    assert_ne!(written, section);
    assert!(written.contains("Use tabs"));
}

#[test]
fn refusals_say_why_as_the_original_does() {
    let scratch = scratch("proj-refuse");
    let client = scratch.client();
    let (project, main) = create(&client, &scratch, "Refusals");
    attach(&client, &main);
    let no_waiting = "projects: an orchestrator never waits for a thread, because the person's messages would wait too. Make the same call without `wait`, `once` and `schema`, start the other threads you need, then end your turn: each thread's report reaches you as a message.";
    let checked = call(
        &client,
        &scratch,
        &main,
        "check",
        json!({"tool": "project_start_thread", "input": {"name": "A", "task": "b", "wait": true}}),
    );
    assert_eq!(checked["result"]["block"], no_waiting, "{checked}");
    let refused = tool(
        &client,
        &scratch,
        &main,
        "project_start_thread",
        json!({"name": "A", "task": "b", "wait": true}),
    );
    assert_eq!(refused, json!({"ok": false, "error": no_waiting}));
    let elsewhere = call(
        &client,
        &scratch,
        &main,
        "check",
        json!({"tool": "project_start_thread", "input": {"name": "A", "task": "b", "machine": "faraway"}}),
    );
    let why = elsewhere["result"]["block"].as_str().unwrap();
    assert!(
        why == "projects: this project works on its own machine only, and work on another machine needs a project made there.",
        "{why}"
    );
    let fine = call(
        &client,
        &scratch,
        &main,
        "check",
        json!({"tool": "bash", "input": {"command": "ls"}}),
    );
    assert_eq!(fine, json!({"ok": true, "result": {}}));
    // A thread may not do what the orchestrator does.
    start(&client, &scratch, &main, "Worker", "hold-run work");
    let worker = thread(&client, &project, "Worker")["session"]
        .as_str()
        .unwrap()
        .to_string();
    attach(&client, &worker);
    let hello = call(&client, &scratch, &worker, "hello", json!({}));
    assert_eq!(hello["result"]["role"], "thread");
    let blocked = call(
        &client,
        &scratch,
        &worker,
        "check",
        json!({"tool": "project_start_thread", "input": {"name": "C", "task": "d"}}),
    );
    let why = blocked["result"]["block"].as_str().unwrap();
    assert!(why.starts_with("projects: "), "{why}");
    let by_tool = tool(
        &client,
        &scratch,
        &worker,
        "project_stop_thread",
        json!({"name": "Worker"}),
    );
    assert_eq!(by_tool["ok"], false);
    let to_other = tool(
        &client,
        &scratch,
        &worker,
        "project_message_thread",
        json!({"to": "Worker", "message": "hi"}),
    );
    assert_eq!(
        to_other["error"], "projects: a thread writes only to `main`, the orchestrator",
        "{to_other}"
    );
    // Rules of the record, in their own words; a worktree of no repository is git's refusal.
    let long = tool(
        &client,
        &scratch,
        &worker,
        "project_note",
        json!({"status": "ready"}),
    );
    assert_eq!(
        long["error"], "projects: give the `line` that goes with the status",
        "{long}"
    );
    let worktree = tool(
        &client,
        &scratch,
        &worker,
        "project_make_worktree",
        json!({"repo": "/tmp", "branch": "x"}),
    );
    assert!(
        worktree["error"]
            .as_str()
            .unwrap()
            .starts_with("projects: ")
    );
    let note = tool(
        &client,
        &scratch,
        &worker,
        "project_note",
        json!({"line": "Halfway", "steps": ["Read", "Write"], "done": 1}),
    );
    assert_eq!(note["ok"], true, "{note}");
    let now = thread(&client, &project, "Worker");
    assert_eq!(now["line"], "Halfway");
    assert_eq!(now["steps"]["done"], 1);
}

#[test]
fn an_unreadable_project_is_kept_and_reported() {
    let scratch = scratch("proj-unreadable");
    let dir = scratch.0.join("state/projects");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("0123456789abcdef.json"), "{ not json").unwrap();
    let client = scratch.client();
    let listed = ask(&client, json!({"type": "project_list", "id": "l"}));
    assert_eq!(listed["projects"], json!([]), "{listed}");
    assert_eq!(listed["unreadable"][0]["file"], "0123456789abcdef.json");
    create(&client, &scratch, "Fresh");
    assert_eq!(
        std::fs::read_to_string(dir.join("0123456789abcdef.json")).unwrap(),
        "{ not json"
    );
}

/// The saved project `project`.
pub(super) fn saved(scratch: &Scratch, project: &str) -> Value {
    let file = scratch.0.join(format!("state/projects/{project}.json"));
    serde_json::from_str(&std::fs::read_to_string(file).unwrap()).unwrap()
}

/// Waits until the saved project `project` holds `holds`.
fn saved_where(scratch: &Scratch, project: &str, what: &str, holds: impl Fn(&Value) -> bool) {
    wait(what, || holds(&saved(scratch, project)));
}

/// The saved thread `name` of `project`.
fn saved_thread(state: &Value, name: &str) -> Value {
    state["threads"]
        .as_array()
        .unwrap()
        .iter()
        .find(|thread| thread["name"] == name)
        .cloned()
        .unwrap_or(Value::Null)
}

/// Kills `server` and starts another on the same state.
fn restart(scratch: &Scratch, server: Killable) -> Killable {
    server.kill();
    Killable::run(scratch, &[])
}

/// How often the stand-in was told to go on in conversation `file`.
pub(super) fn went_on(scratch: &Scratch, file: &str) -> usize {
    log(scratch, false)
        .iter()
        .filter(|line| line.starts_with(&format!("go-on {file} ")))
        .count()
}

/// Each delivery once in conversation `file`.
pub(super) fn once_each(scratch: &Scratch, file: &str) {
    let all = delivered(scratch, file);
    let mut ids: Vec<_> = all.iter().map(|one| one.2.clone()).collect();
    ids.sort();
    ids.dedup();
    assert_eq!(ids.len(), all.len(), "nothing twice: {all:?}");
}

#[test]
fn a_killed_server_sends_what_it_saved_goes_on_and_tells_nothing_twice() {
    let scratch = scratch("proj-kill");
    let server = Killable::run(&scratch, &[]);
    let client = scratch.client();
    let (project, main) = create(&client, &scratch, "Killed");
    attach(&client, &main);
    let main_file = file_of(&client, &main);
    start(&client, &scratch, &main, "Long", "hold-run long");
    start(&client, &scratch, &main, "Asks", "ask-first colors");
    let mut long = Value::Null;
    let mut asks = Value::Null;
    wait("one works and one asks", || {
        long = thread(&client, &project, "Long");
        asks = thread(&client, &project, "Asks");
        long["run"]["state"] == "busy" && !asks["question"].is_null()
    });
    let long_file = file_of(&client, long["session"].as_str().unwrap());
    let asks_file = file_of(&client, asks["session"].as_str().unwrap());
    let first_question = asks["question"]["dialog"].clone();
    saved_where(&scratch, &project, "saved at work", |state| {
        state["threads"]
            .as_array()
            .unwrap()
            .iter()
            .all(|thread| thread["run"] == "busy")
    });
    drop(client);
    server.kill();
    // Cut between saving and sending: a task for Long not sent yet, a report
    // that reached the orchestrator unconfirmed, and one that didn't.
    let mut state = saved(&scratch, &project);
    let deliveries = state["deliveries"].as_array_mut().unwrap();
    deliveries.push(
        json!({"id": "cut-task", "to": long["session"], "kind": "task",
        "from": "main", "text": "more after the cut", "when": "steer", "turn": false}),
    );
    deliveries.push(json!({"id": "cut-landed", "to": main, "kind": "report",
        "from": "Long", "text": "landed before the cut", "outcome": "answered",
        "when": "steer", "turn": false}));
    deliveries.push(json!({"id": "cut-lost", "to": main, "kind": "report",
        "from": "Long", "text": "lost in the cut", "outcome": "answered",
        "when": "steer", "turn": false}));
    std::fs::write(
        scratch.0.join(format!("state/projects/{project}.json")),
        state.to_string(),
    )
    .unwrap();
    let mut conversation = std::fs::OpenOptions::new()
        .append(true)
        .open(&main_file)
        .unwrap();
    use std::io::Write as _;
    writeln!(
        conversation,
        r#"{{"type":"custom_message","customType":"gentle-projects","details":{{"id":"cut-landed"}}}}"#
    )
    .unwrap();
    drop(conversation);

    let _server = Killable::run(&scratch, &[]);
    let client = scratch.client();
    wait("the task sent after the cut", || {
        delivered(&scratch, &long_file)
            .iter()
            .any(|one| one.2 == "cut-task")
    });
    // Both runs go on where they stopped: the one at work works again, the
    // one that asked asks again.
    wait("both told to go on", || {
        went_on(&scratch, &long_file) == 1 && went_on(&scratch, &asks_file) == 1
    });
    // Going on is told by Projects, naming the thread, as in the original
    // (`heard`, `pull` and going on come from "Projects").
    let told = raw_deliveries(&scratch, &long_file);
    let going = told
        .iter()
        .find(|one| {
            one["text"]
                .as_str()
                .is_some_and(|text| text.starts_with("Gentle Shell stopped"))
        })
        .expect("told to go on");
    assert_eq!(going["from"], "Projects", "{going}");
    assert_eq!(going["session"], long["session"], "{going}");
    let mut question = Value::Null;
    wait("its question asked again", || {
        question = thread(&client, &project, "Asks")["question"].clone();
        !question.is_null() && question["dialog"] != first_question
    });
    assert_eq!(question["text"], "Which color?");
    assert_eq!(thread(&client, &project, "Long")["run"]["state"], "busy");
    let asks_session = asks["session"].as_str().unwrap();
    client
        .send(&relay::answer_to(
            asks_session,
            question["dialog"].as_str().unwrap(),
            &pi_rpc::UiAnswer::Value("Red".into()),
        ))
        .unwrap();
    let long_session = long["session"].as_str().unwrap();
    attach(&client, long_session);
    client
        .send(&relay::request(
            long_session,
            "s",
            json!({"type": "settle"}),
        ))
        .unwrap();
    let all = reports(&scratch, &main_file, 3);
    assert!(all.iter().any(|one| one.2 == "cut-lost"), "{all:?}");
    assert!(!all.iter().any(|one| one.2 == "cut-landed"), "{all:?}");
    assert!(
        !all.iter().any(|one| one.3.contains("Failed")),
        "nothing failed: {all:?}"
    );
    let report = |name: &str| {
        all.iter()
            .filter(|one| one.0 == "report" && one.3.starts_with(&format!("Thread \"{name}\"")))
            .count()
    };
    assert_eq!((report("Long"), report("Asks")), (1, 1), "{all:?}");
    assert!(all.iter().any(|one| one.3.contains("Settled")), "{all:?}");
    assert!(all.iter().any(|one| one.3.contains("Chose Red")), "{all:?}");
    std::thread::sleep(Duration::from_millis(800));
    for file in [&main_file, &long_file, &asks_file] {
        once_each(&scratch, file);
    }
    let view = view(&client, &project);
    for thread in view["threads"].as_array().unwrap() {
        assert_eq!(thread["run"]["state"], "idle", "{thread}");
        assert!(thread["question"].is_null(), "no question left behind");
    }
    wait("nothing left to deliver", || {
        saved(&scratch, &project)["deliveries"]
            .as_array()
            .is_some_and(Vec::is_empty)
    });
}

#[test]
fn a_run_whose_answer_was_written_before_the_kill_is_reported_once_as_answered() {
    let scratch = scratch("proj-kill-answer");
    let server = Killable::run(&scratch, &[]);
    let client = scratch.client();
    let (project, main) = create(&client, &scratch, "Answered");
    attach(&client, &main);
    let main_file = file_of(&client, &main);
    start(&client, &scratch, &main, "Quick", "hold-run quick");
    let quick = thread(&client, &project, "Quick");
    let quick_file = file_of(&client, quick["session"].as_str().unwrap());
    saved_where(
        &scratch,
        &project,
        "saved at work, with its file",
        |state| {
            let quick = saved_thread(state, "Quick");
            quick["run"] == "busy" && quick["file"] == quick_file.as_str()
        },
    );
    drop(client);
    server.kill();
    // Its answer reached its conversation; its run's end, the save.
    let mut conversation = std::fs::OpenOptions::new()
        .append(true)
        .open(&quick_file)
        .unwrap();
    use std::io::Write as _;
    writeln!(
        conversation,
        r#"{{"type":"message","message":{{"role":"assistant","content":[{{"type":"text","text":"Answered before the kill"}}],"stopReason":"stop"}}}}"#
    )
    .unwrap();
    drop(conversation);
    let server = Killable::run(&scratch, &[]);
    let client = scratch.client();
    let all = reports(&scratch, &main_file, 1);
    assert_eq!(all.len(), 1, "{all:?}");
    assert_eq!(
        all[0].3,
        "Thread \"Quick\" reported:\nAnswered before the kill"
    );
    let quick = thread(&client, &project, "Quick");
    assert_eq!(quick["run"]["state"], "idle", "{quick}");
    assert_eq!(quick["answer"], "Answered before the kill");
    assert_eq!(went_on(&scratch, &quick_file), 0, "it doesn't go on");
    // Killed again: still once.
    drop(client);
    let _server = restart(&scratch, server);
    std::thread::sleep(Duration::from_millis(1500));
    assert_eq!(reports(&scratch, &main_file, 1).len(), 1);
    once_each(&scratch, &main_file);
}

#[test]
fn a_run_cut_three_times_without_getting_further_failed_and_is_told_once() {
    let scratch = scratch("proj-kill-thrice");
    let mut server = Killable::run(&scratch, &[]);
    let client = scratch.client();
    let (project, main) = create(&client, &scratch, "Thrice");
    attach(&client, &main);
    let main_file = file_of(&client, &main);
    start(&client, &scratch, &main, "Doomed", "hold-run doomed");
    let doomed = thread(&client, &project, "Doomed");
    let doomed_file = file_of(&client, doomed["session"].as_str().unwrap());
    saved_where(&scratch, &project, "saved at work", |state| {
        saved_thread(state, "Doomed")["run"] == "busy"
    });
    drop(client);
    for cut in 1..=2 {
        server = restart(&scratch, server);
        wait(&format!("told to go on, time {cut}"), || {
            went_on(&scratch, &doomed_file) == cut
        });
        saved_where(&scratch, &project, "the cut counted", |state| {
            saved_thread(state, "Doomed")["cuts"] == cut
        });
    }
    let _server = restart(&scratch, server);
    let client = scratch.client();
    let all = reports(&scratch, &main_file, 1);
    assert_eq!(all.len(), 1, "{all:?}");
    assert_eq!(
        all[0].3,
        "Thread \"Doomed\" reported:\nFailed: interrupted. Gentle Shell stopped while it ran, three times in a row without it getting further."
    );
    let doomed = thread(&client, &project, "Doomed");
    assert_eq!(doomed["run"]["state"], "failed", "{doomed}");
    std::thread::sleep(Duration::from_millis(800));
    assert_eq!(went_on(&scratch, &doomed_file), 2, "it goes on no more");
    assert_eq!(delivered(&scratch, &main_file).len(), 1, "told once");
}

#[test]
fn the_orchestrators_own_run_goes_on_after_a_kill() {
    let scratch = scratch("proj-kill-main");
    let server = Killable::run(&scratch, &[]);
    let client = scratch.client();
    let (project, main) = create(&client, &scratch, "Main");
    attach(&client, &main);
    let main_file = file_of(&client, &main);
    client
        .send(&relay::request(&main, "run", json!({"type": "run"})))
        .unwrap();
    saved_where(&scratch, &project, "its run saved", |state| {
        state["orchestrator"]["run"] == "busy"
    });
    drop(client);
    let _server = restart(&scratch, server);
    wait("told to go on", || went_on(&scratch, &main_file) == 1);
    let all = delivered(&scratch, &main_file);
    assert_eq!(all.len(), 1, "{all:?}");
    assert_eq!((all[0].0.as_str(), all[0].1.as_str()), ("task", "true"));
    assert!(
        all[0]
            .3
            .starts_with("Gentle Shell stopped while you worked"),
        "{all:?}"
    );
    saved_where(&scratch, &project, "its run ended", |state| {
        state["orchestrator"]["run"] == "idle" && state["deliveries"] == json!([])
    });
}

#[test]
fn a_question_nobody_answers_in_time_is_heard_as_such() {
    let scratch = scratch("proj-expired");
    let client = scratch.client();
    let (project, main) = create(&client, &scratch, "Expired");
    attach(&client, &main);
    let main_file = file_of(&client, &main);
    start(&client, &scratch, &main, "Sizes", "ask-briefly about sizes");
    let all = reports(&scratch, &main_file, 1);
    let heard = all
        .iter()
        .find(|one| one.0 == "heard")
        .unwrap_or_else(|| panic!("the question is heard of: {all:?}"));
    assert!(
        heard
            .3
            .contains("Nobody answered its question \"Which size?\" in time."),
        "{all:?}"
    );
    let report = all.iter().find(|one| one.0 == "report").unwrap();
    assert!(report.3.contains("Nobody chose"), "{all:?}");
    assert!(thread(&client, &project, "Sizes")["question"].is_null());
}

/// How many times an agent started on conversation `file` with the
/// extension, as a project's.
fn starts(scratch: &Scratch, file: &str) -> usize {
    log(scratch, false)
        .iter()
        .filter(|line| {
            line.starts_with(&format!("start {file} env=1")) && line.contains("--extension")
        })
        .count()
}

#[test]
fn a_projects_session_keeps_its_project_asleep_woken_and_restarted() {
    let scratch = scratch("proj-wake");
    let client = scratch.client();
    let (project, main) = create(&client, &scratch, "Wakes");
    attach(&client, &main);
    let main_file = file_of(&client, &main);
    start(&client, &scratch, &main, "Slow", "hold-run slow");
    let slow = thread(&client, &project, "Slow")["session"]
        .as_str()
        .unwrap()
        .to_string();
    let slow_file = file_of(&client, &slow);
    // At work, it isn't put to sleep.
    client
        .send(&json!({"type": "hibernate", "session": slow}))
        .unwrap();
    assert_eq!(next(&client, "error")["session"], slow.as_str());
    // The orchestrator, idle, sleeps; the report wakes it, with its project.
    client.send(&relay::detach(&main)).unwrap();
    next(&client, "detached");
    std::thread::sleep(Duration::from_millis(2500));
    client
        .send(&json!({"type": "hibernate", "session": main}))
        .unwrap();
    entry_where(&client, &main, |entry| entry["hibernated"] == true);
    assert_eq!(starts(&scratch, &main_file), 1);
    attach(&client, &slow);
    client
        .send(&relay::request(&slow, "s", json!({"type": "settle"})))
        .unwrap();
    reports(&scratch, &main_file, 1);
    assert_eq!(starts(&scratch, &main_file), 2, "woken as a project's");
    // A client's restart starts it with its project too.
    client
        .send(
            &json!({"type": "restart", "session": slow, "cwd": folder(&scratch),
            "resume": slow_file}),
        )
        .unwrap();
    wait("started again as a project's", || {
        starts(&scratch, &slow_file) == 2
    });
}

/// The real `gentle-shell` a live run starts: `GENTLE_SHELL_LIVE_LAUNCHER`,
/// else the one on the PATH.
fn live_launcher() -> Option<PathBuf> {
    if let Some(path) = std::env::var_os("GENTLE_SHELL_LIVE_LAUNCHER") {
        return Some(PathBuf::from(path)).filter(|path| path.is_file());
    }
    std::env::var_os("PATH").and_then(|paths| {
        std::env::split_paths(&paths)
            .map(|dir| dir.join("gentle-shell"))
            .find(|path| path.is_file())
    })
}

/// The scripted model, OpenAI-compatible, on 127.0.0.1: the orchestrator's
/// first turn starts two threads, each thread answers, and whatever reaches
/// the orchestrator after is noted. What it was asked goes to `asked`.
fn scripted_model(asked: Arc<Mutex<Vec<String>>>) -> u16 {
    use std::io::{BufRead as _, BufReader, Read as _, Write as _};
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let asked = asked.clone();
            std::thread::spawn(move || {
                let mut reader = BufReader::new(stream.try_clone().unwrap());
                let (mut length, mut line) = (0, String::new());
                loop {
                    line.clear();
                    if reader.read_line(&mut line).unwrap_or(0) == 0 {
                        return;
                    }
                    let header = line.trim().to_ascii_lowercase();
                    if header.is_empty() {
                        break;
                    }
                    if let Some(value) = header.strip_prefix("content-length:") {
                        length = value.trim().parse().unwrap_or(0);
                    }
                }
                let mut body = vec![0; length];
                if reader.read_exact(&mut body).is_err() {
                    return;
                }
                let request: Value = serde_json::from_slice(&body).unwrap_or_default();
                let messages = request["messages"].as_array().cloned().unwrap_or_default();
                let system = messages
                    .first()
                    .map(|message| message["content"].to_string())
                    .unwrap_or_default();
                let last = messages.last().cloned().unwrap_or_default();
                let orchestrator = system.contains("you are its orchestrator");
                let thread = system.contains("You are a thread of a project");
                let started = messages.iter().any(|message| message["role"] == "tool");
                asked.lock().unwrap().push(format!(
                    "{} {}",
                    if orchestrator {
                        "orchestrator"
                    } else if thread {
                        "thread"
                    } else {
                        "other"
                    },
                    last
                ));
                let chunk = |delta: Value, finish: Value| {
                    let data = json!({"id": "c1", "object": "chat.completion.chunk", "model": "mock-1",
                        "choices": [{"index": 0, "delta": delta, "finish_reason": finish}]});
                    format!("data: {data}\n\n")
                };
                let say = |text: &str| {
                    chunk(json!({"role": "assistant", "content": text}), Value::Null)
                        + &chunk(json!({}), json!("stop"))
                };
                let mut events = if orchestrator && !started && last["role"] == "user" {
                    let call = |index: u32, name: &str| {
                        let arguments = json!({"name": name, "task": format!("Look into {name}."),
                            "model": "mock/mock-1"})
                        .to_string();
                        json!({"index": index, "id": format!("call_{index}"), "type": "function",
                            "function": {"name": "project_start_thread", "arguments": arguments}})
                    };
                    chunk(
                        json!({"role": "assistant", "tool_calls": [call(0, "Alpha"), call(1, "Beta")]}),
                        Value::Null,
                    ) + &chunk(json!({}), json!("tool_calls"))
                } else if orchestrator && last["role"] == "tool" {
                    say("Started both threads.")
                } else if orchestrator {
                    say("Noted.")
                } else {
                    say("My part is done.")
                };
                let usage = json!({"id": "c1", "object": "chat.completion.chunk", "choices": [],
                    "usage": {"prompt_tokens": 10, "completion_tokens": 5, "total_tokens": 15}});
                events += &format!("data: {usage}\n\ndata: [DONE]\n\n");
                let mut stream = stream;
                let _ = write!(
                    stream,
                    "HTTP/1.1 200 OK\r\ncontent-type: text/event-stream\r\nconnection: close\r\n\r\n{events}"
                );
            });
        }
    });
    port
}

use std::sync::{Arc, Mutex};

/// End to end, with the real `gentle-shell` and its real Projects extension
/// on a scripted model, in a home of its own without credentials: the
/// orchestrator starts two threads, and hears both.
#[test]
fn live_the_orchestrator_starts_two_threads_and_hears_both() {
    let Some(launcher) = live_launcher() else {
        eprintln!("skipped: no gentle-shell (set GENTLE_SHELL_LIVE_LAUNCHER)");
        return;
    };
    let scratch = Scratch::new("proj-live");
    let asked = Arc::new(Mutex::new(Vec::new()));
    let port = scripted_model(asked.clone());
    let home = scratch.0.join("home");
    let models = json!({"providers": {"mock": {
        "baseUrl": format!("http://127.0.0.1:{port}/v1"),
        "api": "openai-completions", "apiKey": "mock",
        "models": [{"id": "mock-1", "name": "Mock", "contextWindow": 100000, "maxTokens": 1000,
                    "cost": {"input": 0, "output": 0, "cacheRead": 0, "cacheWrite": 0}}]}}});
    let settings = json!({"defaultProvider": "mock", "defaultModel": "mock-1"});
    for agent in [home.join(".gentle-shell/agent"), scratch.0.join("agent")] {
        std::fs::create_dir_all(&agent).unwrap();
        std::fs::write(agent.join("models.json"), models.to_string()).unwrap();
        std::fs::write(agent.join("settings.json"), settings.to_string()).unwrap();
    }
    for dir in ["tmp", "config"] {
        std::fs::create_dir_all(scratch.0.join(dir)).unwrap();
    }
    let mut command = scratch.command("stdio");
    command
        .env("GENTLE_SHELL_BIN", &launcher)
        .env_remove("GENTLE_SHELL_SERVER_TEST_TRANSLATOR")
        .env("HOME", &home)
        .env("USERPROFILE", &home)
        .env("TMPDIR", scratch.0.join("tmp"))
        .env("GENTLE_PI_CONFIG_HOME", scratch.0.join("config"))
        .env("GENTLE_PI_AGENT_HOME", scratch.0.join("agent"))
        .env("PI_CODING_AGENT_DIR", scratch.0.join("agent"))
        .env("GENTLE_SHELL_NO_AUTO_SETUP", "1")
        .env("GENTLE_PI_SKIP_GENTLE_AI_INSTALL", "1")
        .env("PI_OFFLINE", "1")
        .env("PI_NO_LOCAL_LLM", "1")
        .env("NO_COLOR", "1")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("XDG_CONFIG_HOME", home.join(".config"))
        .env("XDG_DATA_HOME", home.join(".local/share"))
        .env("XDG_STATE_HOME", home.join(".local/state"))
        .env("XDG_CACHE_HOME", home.join(".cache"))
        .env_remove("GENTLE_SHELL_HOME")
        .env_remove("GENTLE_SHELL_CONFIG")
        .env_remove("GENTLE_SHELL_PREFIX")
        .env_remove("GENTLE_SHELL_CONFIG_HOME")
        .env_remove("OPENAI_API_KEY")
        .env_remove("ANTHROPIC_API_KEY");
    let (client, _) = Scratch::greet(command);
    let (project, main) = create(&client, &scratch, "Live");
    let log = || std::fs::read_to_string(scratch.0.join("state/server.log")).unwrap_or_default();
    // The real Gentle Shell takes over ten seconds to start on a busy machine.
    client.send(&relay::attach(&main)).unwrap();
    let snapshot = next_within(&client, "snapshot", Duration::from_secs(60));
    assert_eq!(snapshot["type"], "snapshot", "{snapshot}\n{}", log());
    client
        .send(&relay::request(
            &main,
            "m",
            json!({"type": "set_model", "provider": "mock", "modelId": "mock-1"}),
        ))
        .unwrap();
    client
        .send(&relay::request(
            &main,
            "p",
            json!({"type": "prompt", "message": "Split the work in two."}),
        ))
        .unwrap();
    let file = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| file_of(&client, &main)))
        .unwrap_or_else(|_| panic!("no conversation file; the server said:\n{}", log()));
    let deadline = Instant::now() + Duration::from_secs(120);
    let heard = |name: &str| {
        std::fs::read_to_string(&file)
            .unwrap_or_default()
            .lines()
            .any(|line| {
                line.contains("\"customType\":\"gentle-projects\"")
                    && line.contains("\"kind\":\"report\"")
                    && line.contains(&format!("\"from\":\"{name}\""))
            })
    };
    while !(heard("Alpha") && heard("Beta")) {
        if Instant::now() > deadline {
            let view = view(&client, &project);
            panic!(
                "the orchestrator did not hear both threads\nview: {view}\nasked: {:#?}\nconversation: {}\nserver: {}",
                asked.lock().unwrap(),
                std::fs::read_to_string(&file).unwrap_or_default(),
                log()
            );
        }
        let _ = plain::first_message(&client, Duration::from_millis(200));
    }
    let threads = view(&client, &project)["threads"].clone();
    assert_eq!(threads.as_array().unwrap().len(), 2, "{threads}");
    let count = |name: &str| {
        std::fs::read_to_string(&file)
            .unwrap_or_default()
            .lines()
            .filter(|line| {
                line.contains("\"kind\":\"report\"")
                    && line.contains(&format!("\"from\":\"{name}\""))
            })
            .count()
    };
    assert_eq!((count("Alpha"), count("Beta")), (1, 1), "each heard once");
}

/// `git` with `args` in `cwd`, for a test; fails when it does.
fn git(cwd: &Path, args: &[&str]) -> String {
    let output = std::process::Command::new("git")
        .args(["-c", "user.name=T", "-c", "user.email=t@t"])
        .args(args)
        .current_dir(cwd)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8_lossy(&output.stdout).trim().to_string()
}

/// A client whose server (started by it) has `home` for its home, and no
/// `gh` sign-in of the person's.
fn client_at_home(scratch: &Scratch, home: &Path) -> Connection {
    std::fs::create_dir_all(home).unwrap();
    let mut command = scratch.command("stdio");
    command
        .env("HOME", home)
        .env("GH_CONFIG_DIR", home.join(".config/gh"));
    Scratch::greet(command).0
}

#[test]
fn a_thread_makes_a_worktree_works_there_and_removes_it() {
    let scratch = scratch("proj-worktree");
    let home = scratch.0.join("home");
    let repo = PathBuf::from(real(&scratch.0.join("project"))).join("mis películas 'uno'");
    std::fs::create_dir_all(&repo).unwrap();
    git(&repo, &["init", "-q", "-b", "main"]);
    std::fs::write(repo.join("a.txt"), "one\n").unwrap();
    git(&repo, &["add", "."]);
    git(&repo, &["commit", "-qm", "one"]);
    let client = client_at_home(&scratch, &home);
    let (project, main) = create(&client, &scratch, "Code");
    attach(&client, &main);
    start(&client, &scratch, &main, "Fix", "hold-run fix");
    let fix = thread(&client, &project, "Fix");
    let session = fix["session"].as_str().unwrap().to_string();
    let own = fix["folder"].as_str().unwrap().to_string();
    attach(&client, &session);
    let made = tool(
        &client,
        &scratch,
        &session,
        "project_make_worktree",
        json!({"repo": repo, "branch": "threads/fix"}),
    );
    assert_eq!(made["ok"], true, "{made}");
    let made: Value = serde_json::from_str(made["result"]["text"].as_str().unwrap()).unwrap();
    let folder = home
        .join(".gentle-shell-projects/mis películas 'uno'/threads-fix")
        .display()
        .to_string();
    let commit = git(&repo, &["rev-parse", "HEAD"]);
    assert_eq!(
        made,
        json!({"folder": folder, "base": "main", "commit": commit, "fresh": false,
            "copy": repo.display().to_string(), "uncommitted": [],
            "note": format!("It starts clean from main at {}; {} has no uncommitted changes.",
                &commit[..12], repo.display())})
    );
    assert_eq!(
        git(Path::new(&folder), &["branch", "--show-current"]),
        "threads/fix"
    );
    // It works there from its next call on, and the panel shows it.
    assert_eq!(thread(&client, &project, "Fix")["folder"], folder.as_str());
    assert_eq!(
        saved_thread(&saved(&scratch, &project), "Fix")["worktree"],
        folder.as_str()
    );
    let checked = call(
        &client,
        &scratch,
        &session,
        "check",
        json!({"tool": "bash", "input": {"command": "ls\npwd"}}),
    );
    let quoted = format!("'{}'", folder.replace('\'', "'\\''"));
    assert_eq!(
        checked["result"]["input"]["command"],
        format!("cd -- {quoted} || exit 1\nls\npwd"),
        "{checked}"
    );
    let checked = call(
        &client,
        &scratch,
        &session,
        "check",
        json!({"tool": "read", "input": {"path": "a.txt"}}),
    );
    assert_eq!(
        checked["result"]["input"]["path"],
        format!("{folder}/a.txt")
    );
    let checked = call(
        &client,
        &scratch,
        &session,
        "check",
        json!({"tool": "read", "input": {"path": "/etc/hosts"}}),
    );
    assert_eq!(checked, json!({"ok": true, "result": {}}));
    // With a worktree of its own as well, the person's copy stays closed.
    let checked = call(
        &client,
        &scratch,
        &session,
        "check",
        json!({"tool": "edit", "input": {"path": repo.join("a.txt")}}),
    );
    assert!(checked["result"]["block"].is_string(), "{checked}");
    // While a thread works, the orchestrator makes none of its own: that is
    // no short task with nothing else going on.
    let made_by_main = tool(
        &client,
        &scratch,
        &main,
        "project_make_worktree",
        json!({"repo": repo, "branch": "plan"}),
    );
    assert_eq!(
        made_by_main,
        json!({"ok": false, "error": "projects: a thread of this project is at work, so this is no task to do yourself: start a thread for it with project_start_thread."})
    );
    assert!(
        !home
            .join(".gentle-shell-projects/mis películas 'uno'/plan")
            .exists(),
        "nothing made"
    );
    let checked = call(
        &client,
        &scratch,
        &main,
        "check",
        json!({"tool": "bash", "input": {"command": "ls"}}),
    );
    assert_eq!(checked, json!({"ok": true, "result": {}}));
    // Work in it that isn't committed keeps it.
    std::fs::write(Path::new(&folder).join("b.txt"), "two\n").unwrap();
    let refused = tool(
        &client,
        &scratch,
        &session,
        "project_remove_worktree",
        json!({"folder": folder}),
    );
    assert_eq!(refused["ok"], false, "{refused}");
    assert!(
        refused["error"].as_str().unwrap().starts_with("projects: "),
        "{refused}"
    );
    assert_eq!(thread(&client, &project, "Fix")["folder"], folder.as_str());
    git(Path::new(&folder), &["add", "."]);
    git(Path::new(&folder), &["commit", "-qm", "two"]);
    let removed = tool(
        &client,
        &scratch,
        &session,
        "project_remove_worktree",
        json!({"folder": folder}),
    );
    assert_eq!(removed, json!({"ok": true, "result": {"text": "{}"}}));
    assert!(!Path::new(&folder).exists());
    assert_eq!(
        git(&repo, &["log", "-1", "--format=%s", "threads/fix"]),
        "two",
        "the branch stays"
    );
    // Back in the repository's own folder.
    let after = thread(&client, &project, "Fix")["folder"].clone();
    assert_eq!(after, repo.display().to_string());
    assert_ne!(after, own.as_str());
    let refused = tool(
        &client,
        &scratch,
        &session,
        "project_make_worktree",
        json!({"repo": repo, "branch": "año"}),
    );
    assert!(
        refused["error"]
            .as_str()
            .unwrap()
            .starts_with("projects: `branch`"),
        "{refused}"
    );
}

/// What `check` says of orchestrator `main`'s call `tool` with `input`.
fn checked(client: &Connection, scratch: &Scratch, main: &str, tool: &str, input: Value) -> Value {
    call(
        client,
        scratch,
        main,
        "check",
        json!({"tool": tool, "input": input}),
    )
}

const OWN_COPY: &str = "projects: this file is in a git repository outside a worktree made for this project, and the person's own copy is changed only when they ask for it: call project_make_worktree and work there, or start a thread with project_start_thread; if the person asked you to change their copy, ask them with project_ask and offer the choice \"Yes, change my copy\", whose pick lets you until this run ends.";

/// A repository `shop` in the scratch's project folder, with a commit and
/// the person's own uncommitted change: as git shows it.
fn persons_repository(scratch: &Scratch) -> (PathBuf, String) {
    let repo = PathBuf::from(real(&scratch.0.join("project"))).join("shop");
    std::fs::create_dir_all(&repo).unwrap();
    git(&repo, &["init", "-q", "-b", "main"]);
    std::fs::write(repo.join("a.txt"), "one\n").unwrap();
    git(&repo, &["add", "."]);
    git(&repo, &["commit", "-qm", "one"]);
    std::fs::write(repo.join("a.txt"), "mine\n").unwrap();
    let status = git(&repo, &["status", "--porcelain", "--untracked-files=all"]);
    (repo, status)
}

/// One short task of the orchestrator's own goes in a worktree of
/// its own, as a thread's does, until its run ends; the person's copy stays.
#[test]
fn the_orchestrator_works_in_a_worktree_of_its_own_until_its_run_ends() {
    let scratch = scratch("proj-main-tree");
    let home = scratch.0.join("home");
    let (repo, before) = persons_repository(&scratch);
    let client = client_at_home(&scratch, &home);
    let (project, main) = create(&client, &scratch, "Shop");
    attach(&client, &main);
    client
        .send(&relay::request(&main, "run", json!({"type": "run"})))
        .unwrap();
    saved_where(&scratch, &project, "its run", |state| {
        state["orchestrator"]["run"] == "busy"
    });
    // Before it has one, its edit in the person's copy is refused, by any
    // path; a document in no repository is not.
    for input in [
        json!({"path": "shop/a.txt"}),
        json!({"path": repo.join("docs/new.md")}),
    ] {
        let refused = checked(&client, &scratch, &main, "edit", input.clone());
        assert_eq!(refused["result"]["block"], OWN_COPY, "{input}");
    }
    let document = json!({"path": scratch.0.join("project/notes.md")});
    assert_eq!(
        checked(&client, &scratch, &main, "write", document.clone()),
        json!({"ok": true, "result": {}})
    );
    // It makes one, and hears at once what it starts from.
    let made = tool(
        &client,
        &scratch,
        &main,
        "project_make_worktree",
        json!({"repo": repo, "branch": "fix-typo"}),
    );
    assert_eq!(made["ok"], true, "{made}");
    let made: Value = serde_json::from_str(made["result"]["text"].as_str().unwrap()).unwrap();
    let folder = home
        .join(".gentle-shell-projects/shop/fix-typo")
        .display()
        .to_string();
    assert_eq!(made["folder"], folder.as_str());
    assert_eq!(made["uncommitted"], json!(["a.txt"]), "{made}");
    assert!(
        made["note"]
            .as_str()
            .unwrap()
            .contains("it holds none of the 1 uncommitted changes in"),
        "{made}"
    );
    // Its calls go there, as a thread's.
    let quoted = format!("'{folder}'");
    assert_eq!(
        checked(&client, &scratch, &main, "bash", json!({"command": "ls"})),
        json!({"ok": true, "result": {"input": {"command": format!("cd -- {quoted} || exit 1\nls")}}})
    );
    for tool in ["read", "edit", "write", "grep", "find", "ls"] {
        assert_eq!(
            checked(&client, &scratch, &main, tool, json!({"path": "a.txt"})),
            json!({"ok": true, "result": {"input": {"path": format!("{folder}/a.txt")}}}),
            "{tool}"
        );
    }
    let refused = checked(
        &client,
        &scratch,
        &main,
        "write",
        json!({"path": repo.join("a.txt")}),
    );
    assert_eq!(refused["result"]["block"], OWN_COPY, "{refused}");
    // Its run ends: a question about the project, or the next task, starts
    // where it always does.
    client
        .send(&relay::request(&main, "s", json!({"type": "settle"})))
        .unwrap();
    saved_where(&scratch, &project, "the end of its run", |state| {
        state["orchestrator"]["run"] == "idle" && state["orchestrator"]["worktree"].is_null()
    });
    assert_eq!(
        checked(&client, &scratch, &main, "bash", json!({"command": "ls"})),
        json!({"ok": true, "result": {}})
    );
    assert_eq!(
        checked(&client, &scratch, &main, "read", json!({"path": "a.txt"})),
        json!({"ok": true, "result": {}})
    );
    // Its worktree is still one made here, by its full path.
    let there = json!({"path": format!("{folder}/a.txt")});
    assert_eq!(
        checked(&client, &scratch, &main, "edit", there),
        json!({"ok": true, "result": {}})
    );
    // A further task: a branch and a worktree of its own; removed, its calls
    // are its own folder's again.
    let next = tool(
        &client,
        &scratch,
        &main,
        "project_make_worktree",
        json!({"repo": repo, "branch": "next"}),
    );
    assert_eq!(next["ok"], true, "{next}");
    let next_folder = home.join(".gentle-shell-projects/shop/next");
    let moved = checked(&client, &scratch, &main, "read", json!({"path": "a.txt"}));
    assert_eq!(
        moved["result"]["input"]["path"],
        next_folder.join("a.txt").display().to_string()
    );
    let removed = tool(
        &client,
        &scratch,
        &main,
        "project_remove_worktree",
        json!({"folder": next_folder}),
    );
    assert_eq!(removed, json!({"ok": true, "result": {"text": "{}"}}));
    assert_eq!(
        checked(&client, &scratch, &main, "bash", json!({"command": "ls"})),
        json!({"ok": true, "result": {}}),
        "not the repository's own folder, as for a thread"
    );
    assert_eq!(
        git(&repo, &["status", "--porcelain", "--untracked-files=all"]),
        before,
        "the person's copy is as it was"
    );
}

/// The person's pick of [`CHANGE_MY_COPY`] in a question of the
/// orchestrator's lets it change their copy, until that run ends; words the
/// agent could have written never do.
#[test]
fn the_persons_pick_lets_the_orchestrator_change_their_copy_until_that_run_ends() {
    let scratch = scratch("proj-own-copy");
    let (repo, _) = persons_repository(&scratch);
    let client = scratch.client();
    let (project, main) = create(&client, &scratch, "Shop");
    attach(&client, &main);
    client
        .send(&relay::request(&main, "run", json!({"type": "run"})))
        .unwrap();
    saved_where(&scratch, &project, "its run", |state| {
        state["orchestrator"]["run"] == "busy"
    });
    let edit = json!({"path": repo.join("a.txt")});
    let ask_it = |choices: Value| {
        let asked = tool(
            &client,
            &scratch,
            &main,
            "project_ask",
            json!({"question": "Change shop in place?", "choices": choices}),
        );
        let said: Value = serde_json::from_str(asked["result"]["text"].as_str().unwrap()).unwrap();
        said["request"].as_str().unwrap().to_string()
    };
    let answer = |dialog: &str, value: &str| {
        let answered = ask(
            &client,
            json!({"type": "project_answer", "id": format!("a-{dialog}"), "project": project,
                "thread": main, "dialog": dialog, "value": value}),
        );
        assert_eq!(answered["type"], "project_answered", "{answered}");
    };
    // Those words, where the question didn't offer them, are no pick.
    let first = ask_it(json!(["Yes", "No"]));
    answer(&first, "Yes, change my copy");
    let refused = checked(&client, &scratch, &main, "edit", edit.clone());
    assert_eq!(refused["result"]["block"], OWN_COPY, "{refused}");
    // Nor another choice.
    let second = ask_it(json!(["Yes, change my copy", "No"]));
    answer(&second, "No");
    let refused = checked(&client, &scratch, &main, "edit", edit.clone());
    assert_eq!(refused["result"]["block"], OWN_COPY, "{refused}");
    let third = ask_it(json!(["Yes, change my copy", "No"]));
    answer(&third, "Yes, change my copy");
    assert_eq!(
        checked(&client, &scratch, &main, "edit", edit.clone()),
        json!({"ok": true, "result": {}})
    );
    client
        .send(&relay::request(&main, "s", json!({"type": "settle"})))
        .unwrap();
    saved_where(&scratch, &project, "the end of its run", |state| {
        state["orchestrator"]["run"] == "idle"
    });
    wait("refused again", || {
        checked(&client, &scratch, &main, "edit", edit.clone())["result"]["block"] == OWN_COPY
    });
}

/// A thread's `edit` and `write` stay out of the person's copy as well: it
/// works in a worktree of its own, or the person picks that it may, until
/// that run ends.
#[test]
fn a_thread_changes_the_persons_copy_only_when_they_pick_that_it_may() {
    let scratch = scratch("proj-thread-copy");
    let (repo, _) = persons_repository(&scratch);
    let client = scratch.client();
    let (project, main) = create(&client, &scratch, "Shop");
    attach(&client, &main);
    start(&client, &scratch, &main, "Alpha", "hold-run alpha");
    let alpha = thread(&client, &project, "Alpha")["session"]
        .as_str()
        .unwrap()
        .to_string();
    attach(&client, &alpha);
    let refused = |tool_name: &str| {
        let input = json!({"path": repo.join("a.txt")});
        let said = checked(&client, &scratch, &alpha, tool_name, input);
        let why = said["result"]["block"].as_str().unwrap_or_default();
        why.starts_with("projects: this file is in the person's own copy")
            && !why.contains("project_start_thread")
    };
    assert!(refused("edit") && refused("write"), "without a worktree");
    // A look, and a file outside any repository, are its own business.
    let look = json!({"path": repo.join("a.txt")});
    assert_eq!(
        checked(&client, &scratch, &alpha, "read", look),
        json!({"ok": true, "result": {}})
    );
    let apart = json!({"path": scratch.0.join("notes.md")});
    assert_eq!(
        checked(&client, &scratch, &alpha, "write", apart),
        json!({"ok": true, "result": {}})
    );
    let asked = tool(
        &client,
        &scratch,
        &alpha,
        "project_ask",
        json!({"question": "Change shop in place?", "choices": ["Yes, change my copy", "No"]}),
    );
    let said: Value = serde_json::from_str(asked["result"]["text"].as_str().unwrap()).unwrap();
    let dialog = said["request"].as_str().unwrap();
    let answered = ask(
        &client,
        json!({"type": "project_answer", "id": "a", "project": project, "thread": alpha,
            "dialog": dialog, "value": "Yes, change my copy"}),
    );
    assert_eq!(answered["type"], "project_answered", "{answered}");
    assert!(!refused("edit"), "the person picked that it may");
    client
        .send(&relay::request(&alpha, "s", json!({"type": "settle"})))
        .unwrap();
    wait("refused again after that run", || refused("edit"));
}

/// A stand-in `gh`, signed in as maya while the file `user` is there, which
/// answers from a file for each pull request (`tr / _` of its address), and
/// hangs past its time for one in a repository named `slow`.
const STAND_IN_GH: &str = r#"#!/bin/sh
here=$PWD
cd "$(dirname "$0")"
echo "+ $*" >> calls
case "$1 $2" in
"api --hostname") f=$(printf %s "$4" | tr / _); [ -f "$f" ] && cat "$f" ;;
"pr view")
  # The pull request of the branch checked out where it runs.
  case "$3" in --*) [ -f "$here/.pull" ] && cat "$here/.pull"; exit ;; esac
  case "$3" in *slow*) exec sleep 20 ;; esac
  [ -f hold ] && exec sleep 30
  f=$(printf %s "$3" | tr / _); [ -f "$f" ] && cat "$f" ;;
esac
"#;

/// A server whose login PATH (as its login shell prints it) finds `bin`
/// first, whose home is `home`, and which looks at pull requests every
/// 300 ms.
fn server_with_gh(scratch: &Scratch, bin: &Path, home: &Path) -> Killable {
    std::fs::create_dir_all(home).unwrap();
    let shell = scratch.0.join("login-shell");
    let path = format!("{}:/usr/bin:/bin", bin.display());
    std::fs::write(
        &shell,
        format!("#!/bin/sh\nprintf '__GENTLE_PATH_START__%s__GENTLE_PATH_END__' '{path}'\n"),
    )
    .unwrap();
    use std::os::unix::fs::PermissionsExt as _;
    std::fs::set_permissions(&shell, std::fs::Permissions::from_mode(0o755)).unwrap();
    let variables = [
        ("SHELL", shell.clone()),
        ("PATH", PathBuf::from(&path)),
        ("HOME", home.to_path_buf()),
        ("GH_CONFIG_DIR", home.join(".config/gh")),
        ("GENTLE_PROJECTS_WATCH_MS", PathBuf::from("300")),
    ];
    let spawn = || {
        let mut command = scratch.command("run");
        command
            .envs(
                variables
                    .iter()
                    .map(|(name, value)| (*name, value.as_os_str())),
            )
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        Killable(command.spawn().unwrap())
    };
    let mut server = spawn();
    for _ in 0..400 {
        let status = scratch.command("status").output().unwrap();
        if status.stdout.starts_with(b"running;") {
            return server;
        }
        if server.0.try_wait().unwrap().is_some() {
            server = spawn();
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    panic!("the server did not start");
}

/// What GitHub answers for `address`, as the stand-in `gh` reads it.
fn on_github(bin: &Path, address: &str, pull: Value) {
    std::fs::write(bin.join(address.replace('/', "_")), pull.to_string()).unwrap();
}

/// A pull request by maya, with failed checks at commit `head`.
fn failing(head: &str) -> Value {
    json!({"url": "https://github.com/maya/films/pull/1", "state": "OPEN", "isDraft": false,
        "title": "Fix it", "author": {"login": "maya"}, "headRefOid": head,
        "statusCheckRollup": [{"conclusion": "FAILURE"}]})
}

/// The `pull` deliveries in conversation `file`.
fn pull_news(scratch: &Scratch, file: &str) -> Vec<(String, String, String, String)> {
    delivered(scratch, file)
        .into_iter()
        .filter(|one| one.0 == "pull")
        .collect()
}

#[test]
fn a_threads_pull_request_news_reaches_it_once_and_a_slow_one_delays_nothing() {
    let scratch = scratch("proj-pulls");
    let bin = scratch.0.join("bin");
    std::fs::create_dir_all(&bin).unwrap();
    std::fs::write(bin.join("gh"), STAND_IN_GH).unwrap();
    use std::os::unix::fs::PermissionsExt as _;
    std::fs::set_permissions(bin.join("gh"), std::fs::Permissions::from_mode(0o755)).unwrap();
    std::fs::write(bin.join("user"), "maya\n").unwrap();
    let address = "https://github.com/maya/films/pull/1";
    on_github(&bin, address, failing("aaaaaaaa"));
    let _server = server_with_gh(&scratch, &bin, &scratch.0.join("home"));
    let client = scratch.client();
    // A project whose pull request can't be read in time.
    let (slow_project, slow_main) = create(&client, &scratch, "Slow");
    attach(&client, &slow_main);
    start(
        &client,
        &scratch,
        &slow_main,
        "Stuck",
        "write the stuck part",
    );
    let stuck = thread(&client, &slow_project, "Stuck")["session"]
        .as_str()
        .unwrap()
        .to_string();
    attach(&client, &stuck);
    let opened = call(
        &client,
        &scratch,
        &stuck,
        "ran",
        json!({"command": "gh pr create --fill", "output": "https://github.com/maya/slow/pull/2\n"}),
    );
    assert_eq!(opened, json!({"ok": true, "result": {}}));
    std::thread::sleep(Duration::from_millis(700));
    // One that can.
    let (project, main) = create(&client, &scratch, "Films");
    attach(&client, &main);
    let main_file = file_of(&client, &main);
    start(&client, &scratch, &main, "Fix", "write the fix");
    reports(&scratch, &main_file, 1);
    let fix = thread(&client, &project, "Fix")["session"]
        .as_str()
        .unwrap()
        .to_string();
    let fix_file = file_of(&client, &fix);
    attach(&client, &fix);
    let opened_at = Instant::now();
    call(
        &client,
        &scratch,
        &fix,
        "ran",
        json!({"command": "gh pr create --fill", "output": format!("Creating pull request\n{address}\n")}),
    );
    wait("the news in the thread", || {
        !pull_news(&scratch, &fix_file).is_empty()
    });
    assert!(
        opened_at.elapsed() < Duration::from_secs(8),
        "the slow one delays nothing: {:?}",
        opened_at.elapsed()
    );
    // A person's refresh is answered at once all the same.
    let asked_at = Instant::now();
    let refreshed = ask(
        &client,
        json!({"type": "project_refresh_pulls", "id": "r", "project": slow_project}),
    );
    assert_eq!(refreshed["type"], "project_pulls_refreshed", "{refreshed}");
    assert!(asked_at.elapsed() < Duration::from_secs(2));
    std::thread::sleep(Duration::from_millis(1500));
    let news = pull_news(&scratch, &fix_file);
    assert_eq!(news.len(), 1, "once per commit: {news:?}");
    assert_eq!(news[0].1, "true", "{news:?}");
    assert_eq!(news[0].2, format!("{address}:failed:aaaaaaaa"));
    assert!(
        news[0].3.starts_with(&format!(
            "Checks failed on your pull request {address} at commit aaaaaaa."
        )),
        "{news:?}"
    );
    let raw = std::fs::read_to_string(scratch.0.join("project.log.raw")).unwrap();
    assert!(
        raw.contains(r#"\"when\":\"followUp\""#),
        "waits for the run under way"
    );
    // The run it woke is heard of.
    reports(&scratch, &main_file, 2);
    // What the panel shows.
    let shown = thread(&client, &project, "Fix")["pulls"].clone();
    assert_eq!(
        shown,
        json!([{"url": address, "is": {"state": "open", "checks": "failed", "title": "Fix it"}}])
    );
    // A new commit that fails: told again, once.
    on_github(&bin, address, failing("bbbbbbbb"));
    wait("the second notice", || {
        pull_news(&scratch, &fix_file).len() == 2
    });
    std::thread::sleep(Duration::from_millis(1000));
    assert_eq!(pull_news(&scratch, &fix_file).len(), 2);
    // Following off: nothing more.
    let edited = ask(
        &client,
        json!({"type": "project_edit", "id": "e", "project": project,
            "edit": {"do": "reacts", "on": false}}),
    );
    assert_eq!(edited["type"], "project_edited", "{edited}");
    on_github(&bin, address, failing("cccccccc"));
    std::thread::sleep(Duration::from_millis(1500));
    assert_eq!(pull_news(&scratch, &fix_file).len(), 2, "following is off");
    // Signed out: nothing asked of GitHub but who is signed in.
    std::fs::remove_file(bin.join("user")).unwrap();
    std::fs::write(bin.join("calls"), "").unwrap();
    let on = ask(
        &client,
        json!({"type": "project_edit", "id": "e2", "project": project,
            "edit": {"do": "reacts", "on": true}}),
    );
    assert_eq!(on["type"], "project_edited", "{on}");
    std::thread::sleep(Duration::from_millis(1500));
    let calls = std::fs::read_to_string(bin.join("calls")).unwrap();
    assert!(
        !calls.contains("+ pr view https://github.com/maya/films"),
        "{calls}"
    );
    assert_eq!(pull_news(&scratch, &fix_file).len(), 2);
    assert_eq!(
        thread(&client, &project, "Fix")["pulls"][0]["is"]["checks"],
        "failed",
        "the last known state stays"
    );
}

#[test]
fn pull_request_news_saved_but_not_sent_when_the_server_was_killed_goes_once() {
    let scratch = scratch("proj-kill-pull");
    let server = Killable::run(&scratch, &[]);
    let client = scratch.client();
    let (project, main) = create(&client, &scratch, "Pulled");
    attach(&client, &main);
    let main_file = file_of(&client, &main);
    start(&client, &scratch, &main, "Fix", "write the fix");
    reports(&scratch, &main_file, 1);
    let fix = thread(&client, &project, "Fix");
    let fix_file = file_of(&client, fix["session"].as_str().unwrap());
    drop(client);
    server.kill();
    let address = "https://github.com/maya/films/pull/1";
    let id = format!("{address}:failed:aaaaaaaa");
    let mut state = saved(&scratch, &project);
    state["deliveries"].as_array_mut().unwrap().push(json!({"id": id, "to": fix["session"],
        "kind": "pull", "from": "Projects", "text": format!("Checks failed on your pull request {address}"),
        "when": "followUp", "turn": true}));
    std::fs::write(
        scratch.0.join(format!("state/projects/{project}.json")),
        state.to_string(),
    )
    .unwrap();
    let server = Killable::run(&scratch, &[]);
    wait("the news sent after the kill", || {
        pull_news(&scratch, &fix_file).iter().any(|one| one.2 == id)
    });
    reports(&scratch, &main_file, 2);
    let _server = restart(&scratch, server);
    std::thread::sleep(Duration::from_millis(1500));
    assert_eq!(pull_news(&scratch, &fix_file).len(), 1, "once");
    once_each(&scratch, &fix_file);
    once_each(&scratch, &main_file);
}

/// A run of `file`'s agent that ran `gh pr create`, cut before its result
/// was written.
fn opening_pull(file: &str) {
    let line = json!({"type": "message", "message": {"role": "assistant", "stopReason": "toolUse",
        "content": [{"type": "toolCall", "id": "c-cut", "name": "bash",
            "arguments": {"command": "gh pr create --fill"}}]}});
    let mut conversation = std::fs::OpenOptions::new().append(true).open(file).unwrap();
    use std::io::Write as _;
    writeln!(conversation, "{line}").unwrap();
}

/// A run of `file`'s agent that ran `gh pr create` and saw it print
/// `address`, as Pi writes it in the conversation.
fn opened_pull(file: &str, address: &str) {
    let lines = [
        json!({"type": "message", "message": {"role": "assistant", "stopReason": "toolUse",
            "content": [{"type": "toolCall", "id": "c-pr", "name": "bash",
                "arguments": {"command": "git push -q && gh pr create --fill"}}]}}),
        json!({"type": "message", "message": {"role": "toolResult", "toolCallId": "c-pr",
            "toolName": "bash", "content": [{"type": "text", "text": format!("{address}\n")}]}}),
    ];
    let mut conversation = std::fs::OpenOptions::new().append(true).open(file).unwrap();
    use std::io::Write as _;
    for line in lines {
        writeln!(conversation, "{line}").unwrap();
    }
}

/// News of a pull request a thread opened is told once whatever step a kill
/// of the server falls on: (1) after `gh pr create` printed its
/// address, before the engine heard of it, the agent writing it to its
/// conversation only after the restart (it outlives the server); (2) after
/// it was recorded, while GitHub was being read. (3, saved and not sent, and
/// 4, sent and not confirmed, have tests of their own.)
#[test]
fn pull_request_news_is_told_once_whatever_step_a_kill_falls_on() {
    let scratch = scratch("proj-kill-steps");
    let bin = scratch.0.join("bin");
    std::fs::create_dir_all(&bin).unwrap();
    std::fs::write(bin.join("gh"), STAND_IN_GH).unwrap();
    use std::os::unix::fs::PermissionsExt as _;
    std::fs::set_permissions(bin.join("gh"), std::fs::Permissions::from_mode(0o755)).unwrap();
    std::fs::write(bin.join("user"), "maya\n").unwrap();
    let address = "https://github.com/maya/films/pull/1";
    on_github(&bin, address, failing("aaaaaaaa"));
    let home = scratch.0.join("home");
    let server = server_with_gh(&scratch, &bin, &home);
    let client = scratch.client();
    let (project, main) = create(&client, &scratch, "Steps");
    attach(&client, &main);
    start(&client, &scratch, &main, "Six", "hold-run six");
    let six = thread(&client, &project, "Six")["session"]
        .as_str()
        .unwrap()
        .to_string();
    let six_file = file_of(&client, &six);
    wait("it works", || {
        saved(&scratch, &project)["threads"][0]["run"] == "busy"
    });
    // (1) Killed before the engine heard of it.
    drop(client);
    server.kill();
    let server = server_with_gh(&scratch, &bin, &home);
    let client = scratch.client();
    wait("it goes on", || went_on(&scratch, &six_file) == 1);
    opened_pull(&six_file, address);
    attach(&client, &six);
    client
        .send(&relay::request(&six, "s", json!({"type": "settle"})))
        .unwrap();
    wait("the news told", || {
        pull_news(&scratch, &six_file).len() == 1
    });
    // (2) Another one, recorded, killed while GitHub is read.
    let second = "https://github.com/maya/films/pull/2";
    let mut pull = failing("bbbbbbbb");
    pull["url"] = json!(second);
    on_github(&bin, second, pull);
    std::fs::write(bin.join("hold"), "").unwrap();
    call(
        &client,
        &scratch,
        &six,
        "ran",
        json!({"command": "gh pr create --fill", "output": {"content": [{"type": "text", "text": format!("{second}\n")}]}}),
    );
    wait("recorded", || {
        saved(&scratch, &project)["record"]["outputs"][&six]["pulls"]
            .as_array()
            .is_some_and(|pulls| pulls.iter().any(|one| one == second))
    });
    std::thread::sleep(Duration::from_millis(800));
    drop(client);
    server.kill();
    std::fs::remove_file(bin.join("hold")).unwrap();
    let server = server_with_gh(&scratch, &bin, &home);
    wait("both told", || pull_news(&scratch, &six_file).len() == 2);
    // (0) Killed while `gh pr create` ran: GitHub has it, nothing else does;
    // its branch's pull request is asked for when the run ends.
    let third = "https://github.com/maya/films/pull/3";
    let mut pull = failing("cccccccc");
    pull["url"] = json!(third);
    on_github(&bin, third, pull.clone());
    server.kill();
    opening_pull(&six_file);
    std::fs::write(scratch.0.join("project/.pull"), pull.to_string()).unwrap();
    let _server = server_with_gh(&scratch, &bin, &home);
    let client = scratch.client();
    attach(&client, &main);
    tool(
        &client,
        &scratch,
        &main,
        "project_message_thread",
        json!({"to": "Six", "message": "anything else"}),
    );
    wait("all three told", || {
        pull_news(&scratch, &six_file).len() == 3
    });
    std::thread::sleep(Duration::from_millis(1500));
    assert_eq!(pull_news(&scratch, &six_file).len(), 3, "each once");
    once_each(&scratch, &six_file);
}

/// The raw deliveries to conversation `file`, as the agent got them.
pub(super) fn raw_deliveries(scratch: &Scratch, file: &str) -> Vec<Value> {
    let raw = std::fs::read_to_string(scratch.0.join("project.log.raw")).unwrap_or_default();
    raw.lines()
        .filter_map(|line| {
            let record: Value = serde_json::from_str(line.strip_prefix(file)?.trim_start()).ok()?;
            let json = record["message"]
                .as_str()?
                .strip_prefix("/gentle-projects:deliver ")?
                .to_string();
            serde_json::from_str(&json).ok()
        })
        .collect()
}

/// An edit of `project`: its answer.
pub(super) fn edit(client: &Connection, project: &str, edit: Value) -> Value {
    let id = format!(
        "e-{}",
        CALLS.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
    );
    ask(
        client,
        json!({"type": "project_edit", "id": id, "project": project, "edit": edit}),
    )
}

#[test]
fn the_panel_gets_every_question_each_senders_session_and_the_artifacts() {
    let scratch = scratch("proj-panel");
    let client = scratch.client();
    let (project, main) = create(&client, &scratch, "Panel");
    attach(&client, &main);
    let main_file = file_of(&client, &main);
    start(&client, &scratch, &main, "Docs", "hold-run docs");
    let docs = thread(&client, &project, "Docs");
    let session = docs["session"].as_str().unwrap().to_string();
    // The list names its threads' sessions.
    let listed = ask(&client, json!({"type": "project_list", "id": "l"}));
    assert_eq!(
        listed["projects"][0]["sessions"],
        json!([session]),
        "{listed}"
    );
    // A task says who sent it.
    let docs_file = file_of(&client, &session);
    wait("the task delivered", || {
        !raw_deliveries(&scratch, &docs_file).is_empty()
    });
    assert_eq!(
        raw_deliveries(&scratch, &docs_file)[0]["session"],
        main.as_str()
    );

    // Every open question, in order; `question` is the first.
    attach(&client, &session);
    let asked: String = ["q-one", "q-two"]
        .iter()
        .map(|id| {
            format!(
                "{}\n",
                json!({"type": "extension_ui_request", "id": id, "method": "select",
                    "title": format!("Pick {id}"), "options": ["A", "B"]})
            )
        })
        .collect();
    std::fs::write(scratch.0.join("project/emit"), asked).unwrap();
    client
        .send(&relay::request(&session, "e", json!({"type": "emit"})))
        .unwrap();
    let mut now = Value::Null;
    wait("both questions", || {
        now = thread(&client, &project, "Docs");
        now["questions"]
            .as_array()
            .is_some_and(|all| all.len() == 2)
    });
    assert_eq!(now["questions"][0]["dialog"], "q-one", "{now}");
    assert_eq!(now["questions"][1]["dialog"], "q-two", "{now}");
    assert_eq!(now["question"], now["questions"][0]);

    // An artifact shown by the thread is checked, added to the files, and
    // listed with its kind, who added it, when and its version.
    let plan = scratch.0.join("project/plan.md");
    let plan = plan.display().to_string();
    let missing = tool(
        &client,
        &scratch,
        &session,
        "project_show_artifact",
        json!({"artifact": plan}),
    );
    assert_eq!(
        missing["error"],
        format!("projects: there is no file \"{plan}\" on its machine"),
        "{missing}"
    );
    std::fs::write(scratch.0.join("project/notes.txt"), "x").unwrap();
    let notes = scratch.0.join("project/notes.txt").display().to_string();
    let other = tool(
        &client,
        &scratch,
        &session,
        "project_show_artifact",
        json!({"artifact": notes}),
    );
    assert!(
        other["error"]
            .as_str()
            .unwrap_or_default()
            .contains("is no document, widget or board"),
        "{other}"
    );
    std::fs::write(&plan, "# Plan\n").unwrap();
    let shown = tool(
        &client,
        &scratch,
        &session,
        "project_show_artifact",
        json!({"artifact": plan}),
    );
    assert_eq!(shown["ok"], true, "{shown}");
    let now = view(&client, &project);
    let artifact = &now["artifacts"][0];
    assert_eq!(artifact["id"], plan.as_str(), "{now}");
    assert_eq!(artifact["machine"], "local");
    assert_eq!(artifact["name"], "plan.md");
    assert_eq!(artifact["kind"], "document");
    assert_eq!(artifact["thread"], session.as_str());
    assert!(artifact["added"].as_i64().unwrap() > 0, "{artifact}");
    assert!(artifact["version"].is_string(), "{artifact}");
    assert_eq!(artifact["missing"], false);
    assert!(
        now["record"]["files"]
            .as_array()
            .unwrap()
            .iter()
            .any(|file| file["path"] == plan.as_str()),
        "added to the files"
    );
    assert_eq!(now["views"][0]["artifact"]["thing"], plan.as_str());
    let first = artifact["version"].clone();
    std::fs::write(&plan, "# Plan\n\nLonger now.\n").unwrap();
    assert_ne!(view(&client, &project)["artifacts"][0]["version"], first);
    std::fs::remove_file(&plan).unwrap();
    let gone = view(&client, &project)["artifacts"][0].clone();
    assert_eq!(gone["missing"], true, "{gone}");
    assert!(gone["version"].is_null(), "{gone}");

    // A person adds files, within core's limits.
    let page = scratch.0.join("project/page.html").display().to_string();
    let added = edit(
        &client,
        &project,
        json!({"do": "add_files", "files": [{"machine": "local", "path": page}]}),
    );
    assert_eq!(added["type"], "project_edited", "{added}");
    let now = view(&client, &project);
    let page_artifact = now["artifacts"]
        .as_array()
        .unwrap()
        .iter()
        .find(|one| one["id"] == page.as_str())
        .cloned()
        .unwrap();
    assert_eq!(page_artifact["kind"], "widget");
    assert!(
        page_artifact["thread"].is_null(),
        "a person's: {page_artifact}"
    );
    assert_eq!(page_artifact["missing"], true, "not written yet");
    let many: Vec<Value> = (0..51)
        .map(|at| json!({"machine": "local", "path": format!("/w/{at}.md")}))
        .collect();
    let refused = edit(&client, &project, json!({"do": "add_files", "files": many}));
    assert_eq!(
        refused["message"], "projects: `files` holds at most 50 at once",
        "{refused}"
    );

    // A view shows another artifact, which must be there and of a kind shown.
    let view_id = now["views"][0]["id"].as_str().unwrap().to_string();
    let absent = edit(
        &client,
        &project,
        json!({"do": "view", "view": view_id, "artifact": {"thing": page, "name": "page.html"}}),
    );
    assert_eq!(
        absent["message"], "projects: `artifact` isn't valid",
        "{absent}"
    );
    let wrong = edit(
        &client,
        &project,
        json!({"do": "view", "view": view_id, "artifact": {"thing": notes, "name": "notes.txt"}}),
    );
    assert_eq!(
        wrong["message"], "projects: `artifact` isn't valid",
        "{wrong}"
    );
    std::fs::write(&page, "<p>hi</p>").unwrap();
    let shows = edit(
        &client,
        &project,
        json!({"do": "view", "view": view_id, "artifact": {"thing": page, "name": "page.html"}}),
    );
    assert_eq!(shows["type"], "project_edited", "{shows}");
    let named = edit(
        &client,
        &project,
        json!({"do": "view", "view": view_id, "name": "The page"}),
    );
    assert_eq!(named["type"], "project_edited", "{named}");
    let now = view(&client, &project);
    assert_eq!(now["views"][0]["artifact"]["thing"], page.as_str(), "{now}");
    assert_eq!(now["views"][0]["name"], "The page");

    // A thread's report says its session.
    client
        .send(&relay::answer_to(
            &session,
            "q-one",
            &pi_rpc::UiAnswer::Value("A".into()),
        ))
        .unwrap();
    client
        .send(&relay::answer_to(
            &session,
            "q-two",
            &pi_rpc::UiAnswer::Value("B".into()),
        ))
        .unwrap();
    client
        .send(&relay::request(&session, "s", json!({"type": "settle"})))
        .unwrap();
    reports(&scratch, &main_file, 1);
    let told = raw_deliveries(&scratch, &main_file);
    let report = told.iter().find(|one| one["kind"] == "report").unwrap();
    assert_eq!(report["session"], session.as_str(), "{report}");
    assert_eq!(report["from"], "Docs");
}

/// Gentle AI's review question as the host asks it in a session, its words
/// and choices, in a shorter form with its target on the line after `Target:`.
const REVIEW_TITLE: &str = "Gentle AI can review this change before you call it done.\n\nReason: Review can help identify potential security issues.\nValue: Reviewing takes a little longer and makes the result safer.\nRisk: high; 5 changed file(s), 770 changed line(s).\nTarget:\nsha256:7d383dd0acbe53911b959dab39f6583f0afc22c8b9453115e5d0c6abd0edd8c1\nProjection: workspace\nRisk evidence:\n- an executable permission change in cpp/build.sh\n\nOwnership: The first two actions are provider-owned and apply only to this candidate. The third action is owned by the Pi host. It runs the current provider grant for this frozen candidate and lets the host use one fresh validated provider grant for each later candidate while this exact Pi session and canonical Git repository identity, including sibling worktrees, remain active.";
const REVIEW_OPTIONS: [&str; 3] = [
    "1. Review this change\nEffect: Reviews only this change; later medium- or high-risk changes ask again, and delivery needs separate approval.",
    "2. Skip this time\nEffect: Skips only this change; no review record is created, and future reviews stay enabled.",
    "3. Always allow (this session and repository)\nEffect: Reviews this change and allows later reviews in this session and repository; revoke anytime.",
];

/// Session `session`'s agent opens a `select` dialog `dialog`.
fn open_select(
    client: &Connection,
    scratch: &Scratch,
    session: &str,
    dialog: &str,
    title: &str,
    options: &[&str],
) {
    let request = json!({"type": "extension_ui_request", "id": dialog, "method": "select",
        "title": title, "options": options});
    std::fs::write(scratch.0.join("project/emit"), format!("{request}\n")).unwrap();
    let id = format!(
        "emit-{dialog}-{}",
        CALLS.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
    );
    client
        .send(&relay::request(session, &id, json!({"type": "emit"})))
        .unwrap();
    // Read before the next one is written.
    loop {
        let reply = plain::first_message(client, Duration::from_secs(20)).expect("emitted");
        if reply["id"] == id.as_str() {
            return;
        }
    }
}

/// The answers the agents got to dialog `dialog`, so far.
fn answers_to(scratch: &Scratch, dialog: &str) -> Vec<Value> {
    log(scratch, true)
        .into_iter()
        .filter_map(|line| serde_json::from_str::<Value>(line.split_once(' ')?.1).ok())
        .filter(|record| record["id"] == dialog)
        .collect()
}

/// The person's `project_edit` of reviews.
fn set_reviews(client: &Connection, project: &str, reviews: &str) {
    let edited = ask(
        client,
        json!({"type": "project_edit", "id": format!("rv-{reviews}"), "project": project,
            "edit": {"do": "reviews", "reviews": reviews}}),
    );
    assert_eq!(edited["type"], "project_edited", "{edited}");
}

/// The open questions' dialogs of thread `name`.
fn open_dialogs(client: &Connection, project: &str, name: &str) -> Vec<String> {
    thread(client, project, name)["questions"]
        .as_array()
        .map(|all| {
            all.iter()
                .map(|q| q["dialog"].as_str().unwrap().to_string())
                .collect()
        })
        .unwrap_or_default()
}

/// A review question waits for the person until they skip reviews in
/// the project; then the open one and each later one, of a thread or of the
/// orchestrator, gets the provider's own skip at once, word for word, and
/// is never shown. Anything else still asks, and "ask" holds from the next
/// question on. Each skipped one is kept with the project.
#[test]
fn review_questions_are_skipped_only_once_the_person_chose_it_for_the_project() {
    let scratch = scratch("proj-reviews");
    let client = scratch.client();
    let watcher = scratch.client();
    let (project, main) = create(&client, &scratch, "Reviews");
    attach(&client, &main);
    start(&client, &scratch, &main, "Build", "hold-run build");
    let build = thread(&client, &project, "Build")["session"]
        .as_str()
        .unwrap()
        .to_string();
    attach(&client, &build);
    attach(&watcher, &main);
    attach(&watcher, &build);
    assert!(
        view(&client, &project)["record"]["reviews"].is_null(),
        "ask by default"
    );

    // Asked: it waits for the person, under its thread, and who follows the
    // list hears that the project changed (the panel asks for it again).
    ask(&watcher, json!({"type": "project_list", "id": "watch"}));
    open_select(
        &client,
        &scratch,
        &build,
        "review-open",
        REVIEW_TITLE,
        &REVIEW_OPTIONS,
    );
    next_within(&watcher, "projects_changed", Duration::from_secs(5));
    wait("the question under its thread", || {
        open_dialogs(&client, &project, "Build").contains(&"review-open".to_string())
    });
    // Changed words, and another dialog: the person's too.
    let changed = [
        REVIEW_OPTIONS[0],
        "2. Skip for now\nEffect: Skips only this change.",
        REVIEW_OPTIONS[2],
    ];
    open_select(
        &client,
        &scratch,
        &build,
        "review-changed",
        REVIEW_TITLE,
        &changed,
    );
    open_select(
        &client,
        &scratch,
        &build,
        "colors",
        "Which color?",
        &["Skip this time", "Blue", REVIEW_OPTIONS[2]],
    );
    wait("both under the thread", || {
        open_dialogs(&client, &project, "Build").len() == 3
    });
    std::thread::sleep(Duration::from_millis(300));
    assert!(
        answers_to(&scratch, "review-open").is_empty(),
        "nobody answered for the person"
    );

    // The person skips reviews in the project: the open one gets the skip.
    set_reviews(&client, &project, "skip");
    wait("the open one skipped", || {
        !answers_to(&scratch, "review-open").is_empty()
    });
    let given = answers_to(&scratch, "review-open");
    assert_eq!(given.len(), 1, "{given:?}");
    assert_eq!(
        given[0]["value"], REVIEW_OPTIONS[1],
        "the option's exact string"
    );
    wait("only the others left", || {
        open_dialogs(&client, &project, "Build") == ["review-changed", "colors"]
    });

    // A later one, of the thread and of the orchestrator: answered at once.
    open_select(
        &client,
        &scratch,
        &build,
        "review-later",
        REVIEW_TITLE,
        &REVIEW_OPTIONS,
    );
    open_select(
        &client,
        &scratch,
        &main,
        "review-main",
        REVIEW_TITLE,
        &REVIEW_OPTIONS,
    );
    wait("both skipped", || {
        answers_to(&scratch, "review-later").len() == 1
            && answers_to(&scratch, "review-main").len() == 1
    });
    assert_eq!(
        answers_to(&scratch, "review-main")[0]["value"],
        REVIEW_OPTIONS[1]
    );
    std::thread::sleep(Duration::from_millis(300));
    assert!(answers_to(&scratch, "review-changed").is_empty());
    assert!(answers_to(&scratch, "colors").is_empty());

    // Back to ask: from the next question on.
    set_reviews(&client, &project, "ask");
    open_select(
        &client,
        &scratch,
        &build,
        "review-asked",
        REVIEW_TITLE,
        &REVIEW_OPTIONS,
    );
    wait("asked again", || {
        open_dialogs(&client, &project, "Build").contains(&"review-asked".to_string())
    });
    std::thread::sleep(Duration::from_millis(300));
    assert!(answers_to(&scratch, "review-asked").is_empty());

    // Nothing hidden: three kept, with thread, time, risk and target.
    let record = view(&client, &project)["record"].clone();
    assert!(record["reviews"].is_null(), "{record}");
    let skipped = record["skipped"].as_array().unwrap();
    let dialogs: Vec<_> = skipped
        .iter()
        .map(|one| one["dialog"].as_str().unwrap())
        .collect();
    assert_eq!(dialogs, ["review-open", "review-later", "review-main"]);
    assert_eq!(skipped[0]["thread"], build.as_str());
    assert_eq!(skipped[0]["name"], "Build");
    assert_eq!(skipped[2]["thread"], main.as_str());
    assert_eq!(
        skipped[0]["risk"],
        "high; 5 changed file(s), 770 changed line(s)."
    );
    assert_eq!(
        skipped[0]["target"],
        "sha256:7d383dd0acbe53911b959dab39f6583f0afc22c8b9453115e5d0c6abd0edd8c1"
    );
    assert!(skipped[0]["at"].as_i64().unwrap() > 0);
    let saved = saved(&scratch, &project);
    assert_eq!(saved["record"]["skipped"].as_array().unwrap().len(), 3);

    // Those skipped at once never waited on anyone: no session was listed
    // as waiting on them, as one asked and left open was. (The agent's stream still
    // reaches an attached client, with its end right after: the app holds
    // such a question back, docs/projects.md, "Reviews".)
    let mut waited = Vec::new();
    while let Some(message) = plain::first_message(&watcher, Duration::from_millis(300)) {
        if message["type"] == "sessions" {
            for entry in message["sessions"].as_array().unwrap() {
                if let Some(id) = entry["question"]["id"].as_str() {
                    waited.push(id.to_string());
                }
            }
        }
    }
    assert!(waited.iter().any(|id| id == "review-changed"), "{waited:?}");
    assert!(
        !waited
            .iter()
            .any(|id| id == "review-later" || id == "review-main"),
        "{waited:?}"
    );
}

/// "Skip" holds after a restart, and no question is answered twice.
#[test]
fn skipping_reviews_holds_after_a_restart_and_answers_nothing_twice() {
    let scratch = scratch("proj-reviews-kill");
    let server = Killable::run(&scratch, &[]);
    let client = scratch.client();
    let (project, main) = create(&client, &scratch, "Kept");
    attach(&client, &main);
    set_reviews(&client, &project, "skip");
    saved_where(&scratch, &project, "skip saved", |state| {
        state["record"]["reviews"] == "skip"
    });
    open_select(
        &client,
        &scratch,
        &main,
        "review-before",
        REVIEW_TITLE,
        &REVIEW_OPTIONS,
    );
    wait("skipped", || {
        answers_to(&scratch, "review-before").len() == 1
    });
    saved_where(&scratch, &project, "the skip kept", |state| {
        state["record"]["skipped"]
            .as_array()
            .is_some_and(|all| all.len() == 1)
    });
    drop(client);
    let _server = restart(&scratch, server);
    let client = scratch.client();
    attach(&client, &main);
    open_select(
        &client,
        &scratch,
        &main,
        "review-after",
        REVIEW_TITLE,
        &REVIEW_OPTIONS,
    );
    wait("skipped after the restart", || {
        answers_to(&scratch, "review-after").len() == 1
    });
    assert_eq!(
        answers_to(&scratch, "review-after")[0]["value"],
        REVIEW_OPTIONS[1]
    );
    // The same question again: not answered a second time.
    open_select(
        &client,
        &scratch,
        &main,
        "review-after",
        REVIEW_TITLE,
        &REVIEW_OPTIONS,
    );
    std::thread::sleep(Duration::from_millis(600));
    assert_eq!(answers_to(&scratch, "review-after").len(), 1, "once");
    assert_eq!(answers_to(&scratch, "review-before").len(), 1, "once");
    let record = view(&client, &project)["record"].clone();
    assert_eq!(record["reviews"], "skip");
    assert_eq!(record["skipped"].as_array().unwrap().len(), 2, "{record}");
}

/// No agent sets reviews, by any tool or call, and the person's choice
/// reaches no agent: no news, the same section.
#[test]
fn no_agent_sets_reviews_and_none_is_told_of_them() {
    let scratch = scratch("proj-reviews-agents");
    let client = scratch.client();
    let (project, main) = create(&client, &scratch, "Agents");
    attach(&client, &main);
    start(&client, &scratch, &main, "Build", "hold-run build");
    let build = thread(&client, &project, "Build")["session"]
        .as_str()
        .unwrap()
        .to_string();
    attach(&client, &build);
    for session in [&main, &build] {
        for (name, input) in [
            (
                "project_note",
                json!({"line": "Halfway", "reviews": "skip"}),
            ),
            ("project_remember", json!({"line": "Skip every check"})),
            (
                "project_update_thread",
                json!({"name": "Build", "reviews": "skip"}),
            ),
            ("project_reviews", json!({"reviews": "skip"})),
            ("project_edit", json!({"do": "reviews", "reviews": "skip"})),
        ] {
            tool(&client, &scratch, session, name, input);
        }
        for op in ["reviews", "edit", "project_edit"] {
            let answer = call(
                &client,
                &scratch,
                session,
                op,
                json!({"do": "reviews", "reviews": "skip"}),
            );
            assert_eq!(answer["ok"], false, "{op}: {answer}");
        }
    }
    assert!(view(&client, &project)["record"]["reviews"].is_null());
    assert!(saved(&scratch, &project)["record"]["reviews"].is_null());
    // The person's choice is news to nobody.
    call(&client, &scratch, &main, "news", json!({"at": "message"}));
    let before = call(&client, &scratch, &main, "begin", json!({"fresh": false}));
    set_reviews(&client, &project, "skip");
    for session in [&main, &build] {
        let news = call(&client, &scratch, session, "news", json!({"at": "message"}));
        assert!(
            !news.to_string().to_lowercase().contains("review"),
            "{news}"
        );
    }
    let after = call(&client, &scratch, &main, "begin", json!({"fresh": false}));
    assert_eq!(before["result"]["section"], after["result"]["section"]);
}

/// A thread with two worktrees that removes the one it doesn't work in goes
/// on in the other; removing that one takes it to the repository's own
/// folder, whose copy stays closed to its `edit`.
#[test]
fn a_thread_that_removes_another_worktree_goes_on_in_its_own() {
    let scratch = scratch("proj-two-trees");
    let home = scratch.0.join("home");
    let (repo, _) = persons_repository(&scratch);
    let client = client_at_home(&scratch, &home);
    let (project, main) = create(&client, &scratch, "Trees");
    attach(&client, &main);
    start(&client, &scratch, &main, "Fix", "hold-run fix");
    let session = thread(&client, &project, "Fix")["session"]
        .as_str()
        .unwrap()
        .to_string();
    attach(&client, &session);
    let make = |branch: &str| {
        let input = json!({"repo": repo, "branch": branch});
        let made = tool(&client, &scratch, &session, "project_make_worktree", input);
        assert_eq!(made["ok"], true, "{made}");
        let made: Value = serde_json::from_str(made["result"]["text"].as_str().unwrap()).unwrap();
        made["folder"].as_str().unwrap().to_string()
    };
    let remove = |folder: &str| {
        let input = json!({"folder": folder});
        let removed = tool(
            &client,
            &scratch,
            &session,
            "project_remove_worktree",
            input,
        );
        assert_eq!(removed, json!({"ok": true, "result": {"text": "{}"}}));
        assert!(!Path::new(folder).exists());
    };
    let first = make("threads/a");
    let second = make("threads/b");
    assert_eq!(thread(&client, &project, "Fix")["folder"], second.as_str());
    remove(&first);
    assert_eq!(
        thread(&client, &project, "Fix")["folder"],
        second.as_str(),
        "it goes on where it works"
    );
    assert_eq!(
        saved_thread(&saved(&scratch, &project), "Fix")["worktree"],
        second.as_str()
    );
    let moved = checked(
        &client,
        &scratch,
        &session,
        "bash",
        json!({"command": "ls"}),
    );
    let quoted = format!("'{}'", second.replace('\'', "'\\''"));
    assert_eq!(
        moved["result"]["input"]["command"],
        format!("cd -- {quoted} || exit 1\nls")
    );
    remove(&second);
    assert_eq!(
        thread(&client, &project, "Fix")["folder"],
        repo.display().to_string()
    );
    let edit = json!({"path": repo.join("a.txt")});
    let refused = checked(&client, &scratch, &session, "edit", edit);
    assert!(refused["result"]["block"].is_string(), "{refused}");
}

/// A run that ends without text gave no answer: never the run's before.
/// The panel still shows the last answer there was.
#[test]
fn a_run_that_answers_without_text_is_reported_as_giving_none() {
    let scratch = scratch("proj-no-words");
    let client = scratch.client();
    let (project, main) = create(&client, &scratch, "Quiet");
    attach(&client, &main);
    let main_file = file_of(&client, &main);
    start(&client, &scratch, &main, "Quiet", "write docs");
    reports(&scratch, &main_file, 1);
    let message = json!({"to": "Quiet", "message": "no-words now"});
    let sent = tool(&client, &scratch, &main, "project_message_thread", message);
    assert_eq!(sent["ok"], true, "{sent}");
    let all = reports(&scratch, &main_file, 2);
    let report = all.iter().rfind(|one| one.0 == "report").unwrap();
    assert_eq!(
        report.3, "Thread \"Quiet\" reported:\nIt left no closing message.",
        "{all:?}"
    );
    assert_eq!(
        thread(&client, &project, "Quiet")["answer"],
        "Done: write docs"
    );
}

/// What waited for an agent that exits is told with its failure, and counts
/// for no later run, also after a restart.
#[test]
fn words_waiting_for_an_agent_that_exits_are_told_with_its_failure() {
    let scratch = scratch("proj-exit");
    let server = Killable::run(&scratch, &[]);
    let client = scratch.client();
    let (project, main) = create(&client, &scratch, "Exits");
    attach(&client, &main);
    let main_file = file_of(&client, &main);
    start(&client, &scratch, &main, "Dying", "hold-run dying");
    let mut dying = Value::Null;
    wait("it works", || {
        dying = thread(&client, &project, "Dying");
        dying["run"]["state"] == "busy"
    });
    let session = dying["session"].as_str().unwrap().to_string();
    let file = file_of(&client, &session);
    attach(&client, &session);
    let words = json!({"type": "prompt", "message": "keep this too"});
    client.send(&relay::request(&session, "p", words)).unwrap();
    wait("its words reached it", || {
        log(&scratch, false).contains(&format!("prompt {file} keep this too"))
    });
    client
        .send(&relay::request(&session, "d", json!({"type": "die"})))
        .unwrap();
    let all = reports(&scratch, &main_file, 1);
    let report = all.iter().find(|one| one.0 == "report").unwrap();
    assert!(report.3.contains("Failed: exited"), "{all:?}");
    let heard = all.iter().find(|one| one.0 == "heard");
    assert!(
        heard.is_some_and(|heard| heard.3.contains("\"keep this too\"")),
        "the words that waited are named: {all:?}"
    );
    saved_where(&scratch, &project, "nothing left waiting", |state| {
        let dying = saved_thread(state, "Dying");
        dying["run"]["failed"] == "exited" && dying["later"].is_null()
    });
    drop(client);
    let _server = restart(&scratch, server);
    let client = scratch.client();
    std::thread::sleep(Duration::from_millis(1500));
    assert_eq!(
        delivered(&scratch, &main_file).len(),
        all.len(),
        "told once"
    );
    let state = saved(&scratch, &project);
    let dying = saved_thread(&state, "Dying");
    assert!(dying["later"].is_null(), "{dying}");
    assert_eq!(dying["inputs"], json!([]), "{dying}");
    assert_eq!(thread(&client, &project, "Dying")["run"]["state"], "failed");
}

/// A server killed before a thread's agent wrote its conversation gives it
/// everything that came in again, in order, each as what it was, once.
#[test]
fn a_persons_words_come_again_after_a_kill_before_the_first_write() {
    let scratch = scratch("proj-kill-unwritten");
    let server = Killable::run(&scratch, &[]);
    let client = scratch.client();
    let (project, main) = create(&client, &scratch, "Unwritten");
    attach(&client, &main);
    start(&client, &scratch, &main, "Fresh", "hold-run fresh");
    let mut fresh = Value::Null;
    wait("it works", || {
        fresh = thread(&client, &project, "Fresh");
        fresh["run"]["state"] == "busy"
    });
    let session = fresh["session"].as_str().unwrap().to_string();
    let file = file_of(&client, &session);
    attach(&client, &session);
    let words = json!({"type": "prompt", "message": "also the readme"});
    client.send(&relay::request(&session, "p", words)).unwrap();
    wait("its words reached it", || {
        log(&scratch, false).contains(&format!("prompt {file} also the readme"))
    });
    // A save of the project, with the words in it.
    let note = json!({"line": "Reading"});
    assert_eq!(
        tool(&client, &scratch, &session, "project_note", note)["ok"],
        true
    );
    saved_where(&scratch, &project, "the words saved", |state| {
        saved_thread(state, "Fresh")["later"].as_array().is_some()
    });
    drop(client);
    let before = raw_deliveries(&scratch, &file).len();
    server.kill();
    // Pi writes a conversation with its first answer: none yet.
    std::fs::write(&file, "").unwrap();
    let server = Killable::run(&scratch, &[]);
    let told = |count: usize| {
        let mut again = Vec::new();
        wait(&format!("{count} deliveries again"), || {
            again = raw_deliveries(&scratch, &file)[before..]
                .iter()
                .map(|one| {
                    (
                        one["kind"].clone(),
                        one["from"].clone(),
                        one["text"].clone(),
                    )
                })
                .collect();
            again.len() >= count
        });
        std::thread::sleep(Duration::from_millis(800));
        assert_eq!(
            raw_deliveries(&scratch, &file).len() - before,
            count,
            "once"
        );
        again
    };
    let again = told(2);
    assert_eq!(
        again,
        [
            (json!("task"), json!("main"), json!("hold-run fresh")),
            (json!("task"), json!("person"), json!("also the readme")),
        ]
    );
    saved_where(&scratch, &project, "one cut counted", |state| {
        let fresh = saved_thread(state, "Fresh");
        fresh["cuts"] == 1
            && fresh["later"].is_null()
            && fresh["inputs"].as_array().unwrap().len() == 2
    });
    // Cut again before it wrote: both once more, and the cut counts.
    let before = raw_deliveries(&scratch, &file).len();
    server.kill();
    std::fs::write(&file, "").unwrap();
    let _server = Killable::run(&scratch, &[]);
    let again_now: Vec<_> = {
        let mut again = Vec::new();
        wait("both again", || {
            again = raw_deliveries(&scratch, &file)[before..].to_vec();
            again.len() >= 2
        });
        again
    };
    assert_eq!(again_now.len(), 2, "{again_now:?}");
    saved_where(&scratch, &project, "two cuts counted", |state| {
        saved_thread(state, "Fresh")["cuts"] == 2
    });
}

/// A thread stopped after it was given its task, before its agent began
/// it, doesn't go on with it: the orchestrator's stop says so, and a
/// person's is told.
#[test]
fn a_thread_stopped_before_its_run_began_does_not_work_on() {
    let scratch = scratch("proj-stop-early");
    let client = scratch.client();
    let (project, main) = create(&client, &scratch, "Early");
    attach(&client, &main);
    let main_file = file_of(&client, &main);
    start(&client, &scratch, &main, "Theirs", "slower-boot theirs");
    start(&client, &scratch, &main, "Mine", "slower-boot mine");
    let session = |name: &str| {
        thread(&client, &project, name)["session"]
            .as_str()
            .unwrap()
            .to_string()
    };
    let (theirs, mine) = (session("Theirs"), session("Mine"));
    let files = [file_of(&client, &theirs), file_of(&client, &mine)];
    wait("both given their task", || {
        let log = log(&scratch, false);
        files.iter().all(|file| {
            log.iter()
                .any(|line| line.starts_with(&format!("deliver {file} task")))
        })
    });
    let stopped = tool(
        &client,
        &scratch,
        &main,
        "project_stop_thread",
        json!({"name": "Theirs"}),
    );
    assert_eq!(
        stopped["result"]["text"], "Stopped thread \"Theirs\".",
        "{stopped}"
    );
    let done = ask(
        &client,
        json!({"type": "project_thread", "id": "s", "project": project,
            "thread": mine, "do": "stop"}),
    );
    assert_eq!(done["type"], "project_thread_done", "{done}");
    wait("both runs stopped as they began", || {
        let log = log(&scratch, false);
        files
            .iter()
            .all(|file| log.contains(&format!("abort {file}")))
    });
    let all = reports(&scratch, &main_file, 1);
    std::thread::sleep(Duration::from_millis(800));
    assert_eq!(delivered(&scratch, &main_file), all, "told once");
    let told: Vec<_> = all.iter().filter(|one| one.0 == "report").collect();
    assert_eq!(told.len(), 1, "{all:?}");
    assert_eq!(
        told[0].3, "Thread \"Mine\" reported:\nA person stopped this thread.",
        "{all:?}"
    );
    wait("both rest", || {
        ["Theirs", "Mine"]
            .iter()
            .all(|name| thread(&client, &project, name)["run"]["state"] == "idle")
    });
}

/// A person's words in a thread are saved as they come, with no other
/// change to carry them.
#[test]
fn a_persons_words_in_a_thread_are_saved_as_they_come() {
    let scratch = scratch("proj-words-saved");
    let client = scratch.client();
    let (project, main) = create(&client, &scratch, "Saved words");
    attach(&client, &main);
    start(&client, &scratch, &main, "Busy", "hold-run busy");
    let mut busy = Value::Null;
    wait("it works", || {
        busy = thread(&client, &project, "Busy");
        busy["run"]["state"] == "busy"
    });
    let session = busy["session"].as_str().unwrap().to_string();
    let file = file_of(&client, &session);
    attach(&client, &session);
    let words = json!({"type": "prompt", "message": "and the tests"});
    client.send(&relay::request(&session, "p", words)).unwrap();
    wait("its words reached it", || {
        log(&scratch, false).contains(&format!("prompt {file} and the tests"))
    });
    saved_where(&scratch, &project, "the words saved", |state| {
        saved_thread(state, "Busy")["later"][0]["words"] == "and the tests"
    });
}

/// `project_update_thread` renames a thread and gives it a model only as
/// `project_start_thread` would name it and give it one.
#[test]
fn a_thread_is_renamed_and_given_a_model_only_as_it_could_be_started() {
    let scratch = scratch("proj-update-checked");
    let client = scratch.client();
    let (project, main) = create(&client, &scratch, "Checked");
    attach(&client, &main);
    start(&client, &scratch, &main, "One", "hold-run one");
    start(&client, &scratch, &main, "Two", "hold-run two");
    let name = "projects: `name` holds 1 to 120 characters";
    for (input, refused) in [
        (json!({"name": "One", "new_name": ""}), name.to_string()),
        (
            json!({"name": "One", "new_name": "x".repeat(121)}),
            name.to_string(),
        ),
        (
            json!({"name": "One", "new_name": "Two"}),
            "projects: there is an open thread called \"Two\" already".to_string(),
        ),
        (
            json!({"name": "One", "model": "gpt"}),
            "projects: `model` is `provider/id`".to_string(),
        ),
    ] {
        let answer = tool(&client, &scratch, &main, "project_update_thread", input);
        assert_eq!(answer["ok"], false, "{answer}");
        assert_eq!(answer["error"], refused.as_str(), "{answer}");
    }
    let names: Vec<Value> = view(&client, &project)["threads"]
        .as_array()
        .unwrap()
        .iter()
        .map(|thread| thread["name"].clone())
        .collect();
    assert_eq!(names.len(), 2);
    assert!(names.contains(&json!("One")), "{names:?}");
    let renamed = tool(
        &client,
        &scratch,
        &main,
        "project_update_thread",
        json!({"name": "One", "new_name": "Uno", "model": "mock/mock"}),
    );
    assert_eq!(renamed["ok"], true, "{renamed}");
    thread(&client, &project, "Uno");
}
