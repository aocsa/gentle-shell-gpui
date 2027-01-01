//! What T12b's A/B run showed side B doing otherwise than the original
//! (side A, Pi Roam with the plugin): questions that end the turn
//! (`project_ask`), calls of one turn taken in order, the words of reports,
//! a person's words queued while a run goes on, and the permission mode a
//! thread starts in. Each test names the side A trace it follows.

use super::projects::{
    ask, attach, call, create, delivered, file_of, log, raw_deliveries, reports, saved, scratch,
    start, thread, tool, view, wait,
};
use super::*;

/// Answers a question of `thread` from home: `answer` as the relay takes it.
fn answer(client: &Connection, project: &str, thread: &str, dialog: &str, answer: Value) -> Value {
    let mut message = json!({"type": "project_answer", "id": format!("a-{dialog}"),
        "project": project, "thread": thread, "dialog": dialog});
    for (key, value) in answer.as_object().unwrap() {
        message[key] = value.clone();
    }
    ask(client, message)
}

/// `project_ask` of `session`: the question's id.
fn asks(client: &Connection, scratch: &Scratch, session: &str, input: Value) -> String {
    let asked = tool(client, scratch, session, "project_ask", input);
    assert_eq!(asked["ok"], true, "{asked}");
    let text = asked["result"]["text"].as_str().unwrap();
    let said: Value = serde_json::from_str(text).unwrap();
    // The original's answer, word for word (side A, B1: the tool's result).
    let id = said["request"].as_str().unwrap().to_string();
    assert_eq!(
        text,
        format!("{{\"request\":\"{id}\",\"status\":\"open\"}}"),
        "{text}"
    );
    id
}

/// The summary of the project in the list.
fn summary(client: &Connection) -> Value {
    ask(client, json!({"type": "project_list", "id": "l"}))["projects"][0].clone()
}

/// Side A, B1 and B3: the thread asks and ends its turn, reported at once;
/// the answer comes back as a message of its own, starts a run, and is heard
/// as "ran without you asking", from Projects.
#[test]
fn a_thread_asks_ends_its_turn_and_the_answer_comes_back_once() {
    let scratch = scratch("q-ask");
    let client = scratch.client();
    let (project, main) = create(&client, &scratch, "Ask");
    attach(&client, &main);
    let main_file = file_of(&client, &main);
    start(&client, &scratch, &main, "Alpha", "hold-run alpha");
    let alpha = thread(&client, &project, "Alpha")["session"]
        .as_str()
        .unwrap()
        .to_string();
    attach(&client, &alpha);
    // Both roles have it, and Gentle Shell's own questions are off.
    let hello = call(&client, &scratch, &alpha, "hello", json!({}));
    assert!(
        hello["result"]["tools"]
            .as_array()
            .unwrap()
            .contains(&json!("project_ask")),
        "{hello}"
    );
    for off in ["ask_user_question", "ask_user_choice"] {
        assert!(
            hello["result"]["off"]
                .as_array()
                .unwrap()
                .contains(&json!(off)),
            "{hello}"
        );
    }
    let hello = call(&client, &scratch, &main, "hello", json!({}));
    let off = hello["result"]["off"].as_array().unwrap();
    assert!(off.contains(&json!("ask_user_choice")) && off.contains(&json!("orchestrator_*")));
    assert!(
        hello["result"]["tools"]
            .as_array()
            .unwrap()
            .contains(&json!("project_ask"))
    );

    let first = asks(
        &client,
        &scratch,
        &alpha,
        json!({"question": "Ship it on Friday?", "choices": ["Yes", "No"]}),
    );
    let second = asks(
        &client,
        &scratch,
        &alpha,
        json!({"question": "Go?", "why": "The launch waits on it"}),
    );
    // Several open at once, in order, under the thread; none is a dialog.
    let now = thread(&client, &project, "Alpha");
    let questions = now["questions"].as_array().unwrap();
    assert_eq!(questions.len(), 2, "{now}");
    assert_eq!(questions[0]["dialog"], first.as_str());
    assert_eq!(questions[0]["text"], "Ship it on Friday?");
    assert_eq!(questions[0]["options"], json!(["Yes", "No"]));
    assert!(questions[0].get("method").is_none(), "{now}");
    assert_eq!(questions[1]["why"], "The launch waits on it");
    assert_eq!(now["question"], questions[0]);
    assert_eq!(summary(&client)["needs"], 1);
    // Saved with the project.
    let kept = saved(&scratch, &project)["questions"].clone();
    assert_eq!(kept.as_array().unwrap().len(), 2, "{kept}");
    // Its turn ends: reported at once.
    client
        .send(&relay::request(&alpha, "s", json!({"type": "settle"})))
        .unwrap();
    reports(&scratch, &main_file, 1);

    let answered = answer(&client, &project, &alpha, &first, json!({"value": "Yes"}));
    assert_eq!(answered["type"], "project_answered", "{answered}");
    // The first answer counts; a later one is told so.
    let later = answer(&client, &project, &alpha, &first, json!({"value": "No"}));
    assert_eq!(
        later["message"], "projects: that question was answered already",
        "{later}"
    );
    let all = reports(&scratch, &main_file, 2);
    let alpha_file = file_of(&client, &alpha);
    let told = raw_deliveries(&scratch, &alpha_file);
    let answers: Vec<_> = told.iter().filter(|one| one["kind"] == "answer").collect();
    assert_eq!(answers.len(), 1, "{told:?}");
    assert_eq!(answers[0]["from"], "person");
    assert_eq!(answers[0]["turn"], true);
    assert_eq!(
        answers[0]["text"],
        format!(
            "Your question is settled: {{\"request\":\"{first}\",\"status\":\"resolved\",\"answer\":{{\"text\":\"Yes\"}}}}"
        )
    );
    let heard: Vec<_> = all.iter().filter(|one| one.0 == "heard").collect();
    assert_eq!(heard.len(), 1, "{all:?}");
    assert_eq!(
        heard[0].3,
        "Thread \"Alpha\" ran without you asking. What came in, in quotes (its report follows as its own message):\nA person answered its question \"Ship it on Friday?\" with \"Yes\"",
        "{all:?}"
    );
    let raw = raw_deliveries(&scratch, &main_file);
    let heard = raw.iter().find(|one| one["kind"] == "heard").unwrap();
    assert_eq!(heard["from"], "Projects", "{heard}");
    assert_eq!(heard["session"], alpha.as_str(), "{heard}");
    let report = raw.iter().rfind(|one| one["kind"] == "report").unwrap();
    assert_eq!(report["from"], "Alpha");

    // Declined: told so.
    let declined = answer(
        &client,
        &project,
        &alpha,
        &second,
        json!({"cancelled": true}),
    );
    assert_eq!(declined["type"], "project_answered", "{declined}");
    let all = reports(&scratch, &main_file, 3);
    assert!(
        all.iter().any(|one| one.0 == "heard"
            && one.3.ends_with(
                "A person declined its question \"Go?\" (giving as reason \"The launch waits on it\")."
            )),
        "{all:?}"
    );
    let told = raw_deliveries(&scratch, &alpha_file);
    assert!(
        told.iter().any(|one| one["text"]
            == format!(
                "Your question is settled: {{\"request\":\"{second}\",\"status\":\"declined\"}}"
            )),
        "{told:?}"
    );
    assert_eq!(summary(&client)["needs"], 0);
    assert!(thread(&client, &project, "Alpha")["questions"].is_null());
    assert!(
        saved(&scratch, &project)["questions"]
            .as_array()
            .is_none_or(Vec::is_empty)
    );
    // Out of bounds, refused in the original's words.
    let empty = tool(
        &client,
        &scratch,
        &alpha,
        "project_ask",
        json!({"question": ""}),
    );
    assert_eq!(empty["ok"], false, "{empty}");
    let one = tool(
        &client,
        &scratch,
        &alpha,
        "project_ask",
        json!({"question": "Pick", "choices": ["Only"]}),
    );
    assert_eq!(one["ok"], false, "{one}");
}

/// Side A, G15: the orchestrator asks too; a question stays through a stop,
/// resolving, reopening and a SIGKILL of the server, and is answered once
/// after it.
#[test]
fn questions_stay_through_a_stop_a_resolve_and_a_kill() {
    let scratch = scratch("q-stay");
    let server = Killable::run(&scratch, &[]);
    let client = scratch.client();
    let (project, main) = create(&client, &scratch, "Stay");
    attach(&client, &main);
    let main_file = file_of(&client, &main);
    start(&client, &scratch, &main, "Stopped", "hold-run stopped");
    let stopped = thread(&client, &project, "Stopped")["session"]
        .as_str()
        .unwrap()
        .to_string();
    attach(&client, &stopped);
    wait("it works", || {
        thread(&client, &project, "Stopped")["run"]["state"] == "busy"
    });
    let question = asks(&client, &scratch, &stopped, json!({"question": "Stop me?"}));
    let own = asks(
        &client,
        &scratch,
        &main,
        json!({"question": "Orchestrator asks: proceed?", "choices": ["Yes", "No"]}),
    );
    let now = view(&client, &project);
    assert_eq!(now["questions"][0]["dialog"], own.as_str(), "{now}");
    assert_eq!(summary(&client)["needs"], 2, "both count");
    let done = ask(
        &client,
        json!({"type": "project_thread", "id": "s", "project": project,
            "thread": stopped, "do": "stop"}),
    );
    assert_eq!(done["type"], "project_thread_done", "{done}");
    let all = reports(&scratch, &main_file, 1);
    assert!(
        all.iter()
            .any(|one| one.3 == "Thread \"Stopped\" reported:\nA person stopped this thread."),
        "{all:?}"
    );
    assert_eq!(
        thread(&client, &project, "Stopped")["question"]["dialog"],
        question.as_str(),
        "it stays after a stop"
    );
    for act in ["resolve", "reopen"] {
        let done = ask(
            &client,
            json!({"type": "project_thread", "id": act, "project": project,
                "thread": stopped, "do": act}),
        );
        assert_eq!(done["type"], "project_thread_done", "{done}");
        assert_eq!(
            thread(&client, &project, "Stopped")["question"]["dialog"],
            question.as_str(),
            "it stays after {act}"
        );
    }
    drop(client);
    server.kill();
    let _server = Killable::run(&scratch, &[]);
    let client = scratch.client();
    let now = view(&client, &project);
    assert_eq!(now["questions"][0]["dialog"], own.as_str(), "{now}");
    assert_eq!(
        thread(&client, &project, "Stopped")["question"]["dialog"],
        question.as_str()
    );
    let asked_again = log(&scratch, true)
        .iter()
        .filter(|line| line.contains("project_ask"))
        .count();
    assert_eq!(asked_again, 0, "nothing asked again");
    let answered = answer(
        &client,
        &project,
        &stopped,
        &question,
        json!({"value": "Yes"}),
    );
    assert_eq!(answered["type"], "project_answered", "{answered}");
    let answered = answer(&client, &project, &main, &own, json!({"value": "No"}));
    assert_eq!(answered["type"], "project_answered", "{answered}");
    let stopped_file = file_of(&client, &stopped);
    wait("the answers", || {
        raw_deliveries(&scratch, &stopped_file)
            .iter()
            .any(|one| one["kind"] == "answer")
            && raw_deliveries(&scratch, &main_file)
                .iter()
                .any(|one| one["kind"] == "answer")
    });
    std::thread::sleep(Duration::from_millis(800));
    let once = |file: &str| {
        raw_deliveries(&scratch, file)
            .iter()
            .filter(|one| one["kind"] == "answer")
            .count()
    };
    assert_eq!((once(&stopped_file), once(&main_file)), (1, 1));
    assert_eq!(summary(&client)["needs"], 0);
}

/// Side A, G12 and G4: calls of one turn are taken in the order the agent
/// made them: of two threads of one name the first starts, and threads
/// start in order.
#[test]
fn the_calls_of_one_turn_are_taken_in_order() {
    let scratch = scratch("q-order");
    let client = scratch.client();
    let (project, main) = create(&client, &scratch, "Order");
    attach(&client, &main);
    let names = ["One", "Same", "Two", "Same", "Three", "Four", "Five", "Six"];
    let lines: String = names
        .iter()
        .enumerate()
        .map(|(at, name)| {
            let args = json!({"tool": "project_start_thread",
                "input": {"name": name, "task": format!("task {at}")}, "call": format!("c{at}")});
            let placeholder = json!({"v": 1, "op": "tool", "args": args}).to_string();
            format!(
                "{}\n",
                json!({"type": "extension_ui_request", "id": format!("order-{at}"),
                    "method": "input", "title": "gentle-projects:call", "placeholder": placeholder})
            )
        })
        .collect();
    std::fs::write(scratch.0.join("project/emit"), lines).unwrap();
    client
        .send(&relay::request(&main, "e", json!({"type": "emit"})))
        .unwrap();
    wait("every answer", || {
        let answers = log(&scratch, true);
        (0..names.len()).all(|at| {
            answers
                .iter()
                .any(|line| line.contains(&format!("\"id\":\"order-{at}\"")))
        })
    });
    let answers = log(&scratch, true);
    let refused = answers
        .iter()
        .find(|line| line.contains("\"id\":\"order-3\""))
        .unwrap();
    assert!(
        refused.contains("already"),
        "the second Same is refused: {refused}"
    );
    let now = view(&client, &project);
    let started: Vec<_> = now["threads"]
        .as_array()
        .unwrap()
        .iter()
        .map(|one| one["name"].as_str().unwrap().to_string())
        .collect();
    assert_eq!(
        started,
        ["One", "Same", "Two", "Three", "Four", "Five", "Six"]
    );
    wait("Same's task", || {
        log(&scratch, false)
            .iter()
            .any(|line| line.starts_with("prompt ") || line.starts_with("deliver "))
    });
    let same = thread(&client, &project, "Same")["session"]
        .as_str()
        .unwrap()
        .to_string();
    let same_file = file_of(&client, &same);
    wait("its task", || {
        !raw_deliveries(&scratch, &same_file).is_empty()
    });
    assert_eq!(raw_deliveries(&scratch, &same_file)[0]["text"], "task 1");
}

/// Side A, A8: what a person writes while a run goes on waits for it, as the
/// agent queues it: the run is reported with what came before, and the
/// queued words make the next one.
#[test]
fn words_queued_while_a_run_goes_on_make_the_next_run() {
    let scratch = scratch("q-queue");
    let client = scratch.client();
    let (project, main) = create(&client, &scratch, "Queue");
    attach(&client, &main);
    let main_file = file_of(&client, &main);
    start(&client, &scratch, &main, "Alpha", "hold-run alpha");
    let alpha = thread(&client, &project, "Alpha")["session"]
        .as_str()
        .unwrap()
        .to_string();
    attach(&client, &alpha);
    wait("it works", || {
        thread(&client, &project, "Alpha")["run"]["state"] == "busy"
    });
    for words in ["Message 1 of 2", "Message 2 of 2"] {
        client
            .send(&relay::request(
                &alpha,
                "p",
                json!({"type": "prompt", "message": words, "streamingBehavior": "followUp"}),
            ))
            .unwrap();
    }
    wait("both written", || {
        log(&scratch, false)
            .iter()
            .filter(|line| line.contains("Message "))
            .count()
            == 2
    });
    // The agent answers its task, then takes the queued words in the same run
    // of Pi's, as Pi does with follow-ups.
    let events = [
        json!({"type": "message_end", "message": {"role": "assistant", "stopReason": "stop",
            "content": [{"type": "text", "text": "Did the task"}]}}),
        json!({"type": "message_start", "message": {"role": "user",
            "content": [{"type": "text", "text": "Message 1 of 2"}]}}),
        json!({"type": "message_end", "message": {"role": "user",
            "content": [{"type": "text", "text": "Message 1 of 2"}]}}),
        json!({"type": "message_end", "message": {"role": "user",
            "content": [{"type": "text", "text": "Message 2 of 2"}]}}),
        json!({"type": "message_end", "message": {"role": "assistant", "stopReason": "stop",
            "content": [{"type": "text", "text": "Did both"}]}}),
        json!({"type": "agent_settled", "aborted": false}),
    ];
    let lines: String = events.iter().map(|one| format!("{one}\n")).collect();
    std::fs::write(scratch.0.join("project/emit"), lines).unwrap();
    client
        .send(&relay::request(&alpha, "e", json!({"type": "emit"})))
        .unwrap();
    let all = reports(&scratch, &main_file, 2);
    let kinds: Vec<(&str, String)> = all
        .iter()
        .map(|one| (one.0.as_str(), one.3.clone()))
        .collect();
    assert_eq!(
        kinds,
        [
            ("report", "Thread \"Alpha\" reported:\nDid the task"),
            (
                "heard",
                "Thread \"Alpha\" ran without you asking. What came in, in quotes (its report follows as its own message):\nA person, \"ab\", wrote in it: \"Message 1 of 2\"\nA person, \"ab\", wrote in it: \"Message 2 of 2\""
            ),
            ("report", "Thread \"Alpha\" reported:\nDid both"),
        ]
        .map(|(kind, text)| (kind, text.replace("\"ab\"", &format!("\"{}\"", person()))))
        .to_vec(),
        "{all:?}"
    );
    std::thread::sleep(Duration::from_millis(500));
    assert_eq!(delivered(&scratch, &main_file).len(), 3);
}

/// What the server calls a person: as the engine does.
fn person() -> String {
    std::env::var("USER")
        .or_else(|_| std::env::var("USERNAME"))
        .ok()
        .filter(|name| !name.is_empty())
        .unwrap_or_else(|| "the owner".into())
}

/// A person who chose a mode for the project's chat means its threads too:
/// a thread starts in the mode its orchestrator's session has now.
#[test]
fn a_thread_starts_in_its_orchestrators_permission_mode() {
    let scratch = scratch("q-mode");
    let client = scratch.client();
    let (project, main) = create(&client, &scratch, "Mode");
    attach(&client, &main);
    // The orchestrator's session says its mode, as Gentle Shell does when a
    // person picks one.
    let widget = json!({"event": "permission_mode_changed", "data": {"mode": "super-yolo"}});
    let told = json!({"type": "extension_ui_request", "id": "w", "method": "setWidget",
        "widgetKey": "gentle-desktop-rpc", "widgetLines": [widget.to_string()]});
    std::fs::write(scratch.0.join("project/emit"), format!("{told}\n")).unwrap();
    client
        .send(&relay::request(&main, "e", json!({"type": "emit"})))
        .unwrap();
    std::thread::sleep(Duration::from_millis(300));
    start(&client, &scratch, &main, "Alpha", "hold-run alpha");
    let alpha = thread(&client, &project, "Alpha")["session"]
        .as_str()
        .unwrap()
        .to_string();
    let file = file_of(&client, &alpha);
    wait("told its mode", || {
        log(&scratch, false)
            .iter()
            .any(|line| *line == format!("mode {file} super-yolo"))
    });
}
