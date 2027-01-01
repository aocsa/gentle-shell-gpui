//! Projects (`docs/projects.md`): an orchestrator session whose threads are
//! sessions of their own, started, told and heard by the server's engine.
//!
//! The agent is [`PROJECT_AGENT`], which the stand-in runs in place of itself
//! in a session of a project (`GENTLE_PROJECT=1`). It keeps its conversation
//! in a file of its own, adds each delivery to it, calls `delivered`, and
//! runs on a task by what its words say: `fail-run` fails, `ask-first` asks
//! "Which color?" and answers with the choice, `hold-run` runs until it is
//! stopped or told `settle`, `note-it` sets its line first, anything else
//! answers "Done: <task>". A report or a `heard` that starts a turn is
//! answered "Noted", unless it works already. `emit` writes the file `emit`
//! of its folder, as the other stand-in does; `die-at-start` in its folder
//! ends it as it starts. Everything it does goes to `project.log`, the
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
start_run() { running=1; printf '{"type":"agent_start"}\n'; }
end_run() { running=; printf '{"type":"agent_settled","aborted":%s}\n' "$1"; }
answer_run() {
  printf '{"type":"message_end","message":{"role":"assistant","content":[{"type":"text","text":"%s"}],"stopReason":"stop"}}\n' "$1"
  end_run false
}
behave() {
  case "$1" in
    *fail-run*) start_run
      printf '{"type":"message_end","message":{"role":"assistant","content":[],"stopReason":"error","errorMessage":"model exploded"}}\n'
      end_run false ;;
    *ask-first*) start_run; asked="q-$$"
      printf '{"type":"extension_ui_request","id":"%s","method":"select","title":"Which color?","options":["Red","Blue"]}\n' "$asked" ;;
    *hold-run*) start_run ;;
    *note-it*) start_run
      call tool '{\"tool\":\"project_note\",\"input\":{\"line\":\"Halfway there\"},\"call\":\"c1\"}'
      answer_run "Noted it" ;;
    *) start_run; answer_run "Done: $1" ;;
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
    *'"type":"get_state"'*) data="{\"isStreaming\":false,\"sessionFile\":\"$file\"}" ;;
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
      if [ "$turn" = true ] && [ -z "$running" ]; then
        case "$kind" in task) behave "$text" ;; *) start_run; answer_run "Noted" ;; esac
      fi
      continue ;;
    *'"type":"emit"'*) cat emit ;;
    *'"type":"run"'*) start_run ;;
    *'"type":"settle"'*) answer_run "Settled" ;;
    *'"type":"abort"'*)
      printf 'abort %s\n' "$file" >> "$log"
      if [ -n "$running" ]; then asked=; end_run true; fi ;;
    *'"type":"prompt"'*)
      words=$(printf '%s' "$line" | sed -n 's/.*"message":"\([^"]*\)".*/\1/p')
      printf 'prompt %s %s\n' "$file" "$words" >> "$log"
      [ -n "$running" ] || behave "$words" ;;
  esac
  printf '{"type":"response","id":"%s","command":"x","success":true,"data":%s}\n' "$id" "$data"
done
"#;

/// A scratch whose sessions of a project run [`PROJECT_AGENT`].
fn scratch(name: &str) -> Scratch {
    let scratch = Scratch::new(name);
    let agent = scratch.0.join("project-agent");
    std::fs::write(&agent, PROJECT_AGENT).unwrap();
    use std::os::unix::fs::PermissionsExt as _;
    std::fs::set_permissions(&agent, std::fs::Permissions::from_mode(0o755)).unwrap();
    scratch
}

fn folder(scratch: &Scratch) -> String {
    scratch.0.join("project").display().to_string()
}

/// The answer to `message`, whatever else comes meanwhile.
fn ask(client: &Connection, message: Value) -> Value {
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
fn create(client: &Connection, scratch: &Scratch, name: &str) -> (String, String) {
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

fn attach(client: &Connection, session: &str) -> Value {
    client.send(&relay::attach(session)).unwrap();
    next(client, "snapshot")
}

/// The lines of `project.log` (or of its answers) so far.
fn log(scratch: &Scratch, answers: bool) -> Vec<String> {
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
fn wait(what: &str, mut holds: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(20);
    while !holds() {
        assert!(Instant::now() < deadline, "never: {what}");
        std::thread::sleep(Duration::from_millis(50));
    }
}

static CALLS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// The engine's answer to call `op` of the attached `session`, whose folder
/// is the scratch's: `{"ok":…}` as the extension reads it.
fn call(client: &Connection, scratch: &Scratch, session: &str, op: &str, args: Value) -> Value {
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
fn tool(client: &Connection, scratch: &Scratch, session: &str, name: &str, input: Value) -> Value {
    call(
        client,
        scratch,
        session,
        "tool",
        json!({"tool": name, "input": input, "call": "x"}),
    )
}

/// The project as `project_get` answers it.
fn view(client: &Connection, project: &str) -> Value {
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
fn thread(client: &Connection, project: &str, name: &str) -> Value {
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
fn file_of(client: &Connection, session: &str) -> String {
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
fn delivered(scratch: &Scratch, file: &str) -> Vec<(String, String, String, String)> {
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
fn start(client: &Connection, scratch: &Scratch, main: &str, name: &str, task: &str) -> Value {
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
fn reports(scratch: &Scratch, file: &str, count: usize) -> Vec<(String, String, String, String)> {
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
    let report = all.iter().find(|one| one.0 == "report").unwrap();
    assert!(report.3.contains("Stopped before it answered"), "{all:?}");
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
        all[0].3.contains("Failed: error. model exploded"),
        "{all:?}"
    );
    let broken = thread(&client, &project, "Broken");
    assert_eq!(broken["run"]["state"], "failed", "{broken}");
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
        why.starts_with("projects: this project's threads run only on its own machine until the person ticks others."),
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
    // Rules of the record, in their own words; worktrees not built yet.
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
fn saved(scratch: &Scratch, project: &str) -> Value {
    let file = scratch.0.join(format!("state/projects/{project}.json"));
    serde_json::from_str(&std::fs::read_to_string(file).unwrap()).unwrap()
}

#[test]
fn a_killed_server_loses_nothing_and_tells_nothing_twice() {
    let scratch = scratch("proj-kill");
    let server = Killable::run(&scratch, &[]);
    let client = scratch.client();
    let (project, main) = create(&client, &scratch, "Killed");
    attach(&client, &main);
    let main_file = file_of(&client, &main);
    start(&client, &scratch, &main, "Long", "hold-run long");
    start(&client, &scratch, &main, "Asks", "ask-first colors");
    let mut long = Value::Null;
    wait("one works and one asks", || {
        long = thread(&client, &project, "Long");
        let asks = thread(&client, &project, "Asks");
        long["run"]["state"] == "busy" && !asks["question"].is_null()
    });
    let long_file = file_of(&client, long["session"].as_str().unwrap());
    wait("saved at work", || {
        saved(&scratch, &project)["threads"]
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
    // Both runs the kill cut are reported once, as failed.
    let all = reports(&scratch, &main_file, 3);
    let failed: Vec<_> = all
        .iter()
        .filter(|one| one.0 == "report" && one.3.contains("Failed: interrupted"))
        .collect();
    assert_eq!(failed.len(), 2, "{all:?}");
    assert!(all.iter().any(|one| one.2 == "cut-lost"), "{all:?}");
    assert!(!all.iter().any(|one| one.2 == "cut-landed"), "{all:?}");
    wait("the task sent after the cut", || {
        delivered(&scratch, &long_file)
            .iter()
            .any(|one| one.2 == "cut-task")
    });
    std::thread::sleep(Duration::from_millis(800));
    let all = delivered(&scratch, &main_file);
    let mut ids: Vec<_> = all.iter().map(|one| one.2.clone()).collect();
    ids.sort();
    ids.dedup();
    assert_eq!(ids.len(), all.len(), "nothing twice: {all:?}");
    let view = view(&client, &project);
    for thread in view["threads"].as_array().unwrap() {
        assert_eq!(thread["run"]["state"], "failed", "{thread}");
        assert!(thread["question"].is_null(), "no question left behind");
    }
    wait("nothing left to deliver", || {
        saved(&scratch, &project)["deliveries"]
            .as_array()
            .is_some_and(Vec::is_empty)
    });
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
    let snapshot = attach(&client, &main);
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
