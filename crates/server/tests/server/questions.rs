//! What T12b's A/B run showed side B doing otherwise than the original
//! (side A, Pi Roam with the plugin): questions that end the turn
//! (`project_ask`), calls of one turn taken in order, the words of reports,
//! a person's words queued while a run goes on, and the permission mode a
//! thread starts in. Each test names the side A trace it follows.

use super::projects::{
    ask, attach, call, create, delivered, file_of, log, raw_deliveries, reports, saved, scratch,
    start, thread, tool, view, wait, went_on,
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
        // Pi gives queued words one after another, each answered: those
        // written while the run went on still make one run, as side A's.
        json!({"type": "message_end", "message": {"role": "assistant", "stopReason": "stop",
            "content": [{"type": "text", "text": "Did one"}]}}),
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

/// As the original copies them: a thread starts with the model and the effort
/// its orchestrator has now, unless it is given a model. Only then: once it
/// has answered, what a person chose in the thread stays.
#[test]
fn a_thread_starts_with_its_orchestrators_model_and_effort() {
    let scratch = scratch("q-model");
    let client = scratch.client();
    let (project, main) = create(&client, &scratch, "Model");
    attach(&client, &main);
    let main_file = file_of(&client, &main);
    let say = |file: &str, entry: Value| {
        use std::io::Write as _;
        let mut file = std::fs::OpenOptions::new().append(true).open(file).unwrap();
        writeln!(file, "{entry}").unwrap();
    };
    say(
        &main_file,
        json!({"type": "thinking_level_change", "thinkingLevel": "medium"}),
    );
    say(
        &main_file,
        json!({"type": "model_change", "provider": "acme", "modelId": "brain-1"}),
    );
    say(
        &main_file,
        json!({"type": "thinking_level_change", "thinkingLevel": "high"}),
    );
    start(&client, &scratch, &main, "Alpha", "hold-run alpha");
    let alpha = thread(&client, &project, "Alpha")["session"]
        .as_str()
        .unwrap()
        .to_string();
    let file = file_of(&client, &alpha);
    let told = |what: &str| {
        let lines = log(&scratch, false);
        lines.iter().filter(|line| *line == what).count()
    };
    let model = format!("set_model {file} acme/brain-1");
    let effort = format!("set_effort {file} high");
    wait("its model and effort", || {
        told(&model) == 1 && told(&effort) == 1
    });
    // The model's own default comes with the model: the effort goes after it.
    std::thread::sleep(Duration::from_millis(800));
    let start = format!("set_effort {file} ");
    let last = log(&scratch, false)
        .into_iter()
        .rfind(|line| line.starts_with(&start));
    assert_eq!(last.as_deref(), Some(effort.as_str()), "the effort it has");
    // It answered once: started again it keeps what its conversation has.
    attach(&client, &alpha);
    client
        .send(&relay::request(&alpha, "s", json!({"type": "settle"})))
        .unwrap();
    wait("its answer", || {
        thread(&client, &project, "Alpha")["run"]["state"] == "idle"
    });
    let folder = thread(&client, &project, "Alpha")["folder"].clone();
    client
        .send(&relay::restart(
            &alpha,
            folder.as_str().unwrap(),
            None,
            Some(&file),
        ))
        .unwrap();
    std::thread::sleep(Duration::from_millis(1500));
    assert_eq!((told(&model), told(&effort)), (1, 1), "not given again");
}

/// The names of a project's threads in the order of their group in the
/// view, as core orders them from the server's `lastActivity`.
fn order_in(client: &Connection, project: &str, state: &str) -> Vec<String> {
    let now = view(client, project);
    let mut threads: Vec<Value> = now["threads"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|one| one["run"]["state"] == state)
        .cloned()
        .collect();
    threads.sort_by_key(|one| std::cmp::Reverse(one["lastActivity"].as_i64().unwrap()));
    threads
        .iter()
        .map(|one| one["name"].as_str().unwrap().to_string())
        .collect()
}

/// Sends the events in `events` as `session`'s agent.
fn emit(client: &Connection, scratch: &Scratch, session: &str, events: &[Value]) {
    let lines: String = events.iter().map(|one| format!("{one}\n")).collect();
    std::fs::write(scratch.0.join("project/emit"), lines).unwrap();
    client
        .send(&relay::request(session, "e", json!({"type": "emit"})))
        .unwrap();
}

/// Side A, G18-1 to G18-50, G17, G2, B9, D3 (2,858 groups of threads, each
/// in the same order): a thread's time is when its agent last asked the model
/// (a turn began: its start, a message, a tool's result), not when a run
/// ended, it was stopped, resolved, reopened or noted.
#[test]
fn threads_stand_by_when_their_agent_last_asked_the_model() {
    let scratch = scratch("q-times");
    let client = scratch.client();
    let (project, main) = create(&client, &scratch, "Times");
    attach(&client, &main);
    for name in ["Ant", "Bee"] {
        start(&client, &scratch, &main, name, &format!("hold-run {name}"));
    }
    let session = |name: &str| {
        thread(&client, &project, name)["session"]
            .as_str()
            .unwrap()
            .to_string()
    };
    let (ant, bee) = (session("Ant"), session("Bee"));
    wait("both work", || {
        order_in(&client, &project, "busy").len() == 2
    });
    assert_eq!(order_in(&client, &project, "busy"), ["Bee", "Ant"]);
    // Bee ends first, then Ant: ending moves nothing.
    for one in [&bee, &ant] {
        attach(&client, one);
        client
            .send(&relay::request(one, "s", json!({"type": "settle"})))
            .unwrap();
        wait("it rests", || {
            thread(&client, &project, if one == &ant { "Ant" } else { "Bee" })["run"]["state"]
                == "idle"
        });
    }
    assert_eq!(order_in(&client, &project, "idle"), ["Bee", "Ant"]);
    // Nor do a note, a stop or resolving and reopening.
    tool(
        &client,
        &scratch,
        &ant,
        "project_note",
        json!({"line": "Noted"}),
    );
    for act in ["resolve", "reopen"] {
        ask(
            &client,
            json!({"type": "project_thread", "id": act, "project": project, "thread": ant,
                "do": act}),
        );
    }
    assert_eq!(order_in(&client, &project, "idle"), ["Bee", "Ant"]);
    // A turn of Ant's does.
    emit(&client, &scratch, &ant, &[json!({"type": "turn_start"})]);
    wait("Ant first", || {
        order_in(&client, &project, "idle") == ["Ant", "Bee"]
    });
}

/// Side A, B3 and G3's third moment: a question answered or declined while
/// the run that asked still goes on is read after that run, in a run of its
/// own: that run is reported alone, then "ran without you asking" and one
/// report; never a run that went on with nothing.
#[test]
fn an_answer_while_the_asking_run_goes_on_makes_a_run_of_its_own() {
    let scratch = scratch("q-later");
    let client = scratch.client();
    let (project, main) = create(&client, &scratch, "Later");
    attach(&client, &main);
    let main_file = file_of(&client, &main);
    start(&client, &scratch, &main, "Alpha", "hold-run alpha");
    let alpha = thread(&client, &project, "Alpha")["session"]
        .as_str()
        .unwrap()
        .to_string();
    attach(&client, &alpha);
    let id = asks(
        &client,
        &scratch,
        &alpha,
        json!({"question": "Ship it on Friday?"}),
    );
    let declined = answer(&client, &project, &alpha, &id, json!({"cancelled": true}));
    assert_eq!(declined["type"], "project_answered", "{declined}");
    let alpha_file = file_of(&client, &alpha);
    wait("the answer there", || {
        raw_deliveries(&scratch, &alpha_file)
            .iter()
            .any(|one| one["kind"] == "answer")
    });
    let told = raw_deliveries(&scratch, &alpha_file);
    let answer_told = told.iter().find(|one| one["kind"] == "answer").unwrap();
    assert_eq!(
        answer_told["when"], "followUp",
        "after the run: {answer_told}"
    );
    // The run that asked ends; the answer is read after it.
    client
        .send(&relay::request(&alpha, "s", json!({"type": "settle"})))
        .unwrap();
    let all = reports(&scratch, &main_file, 2);
    std::thread::sleep(Duration::from_millis(800));
    let all_now = delivered(&scratch, &main_file);
    assert_eq!(all_now.len(), all.len(), "{all_now:?}");
    let texts: Vec<(&str, &str)> = all
        .iter()
        .map(|one| (one.0.as_str(), one.3.as_str()))
        .collect();
    assert_eq!(
        texts,
        [
            ("report", "Thread \"Alpha\" reported:\nSettled"),
            (
                "heard",
                "Thread \"Alpha\" ran without you asking. What came in, in quotes (its report follows as its own message):\nA person declined its question \"Ship it on Friday?\"."
            ),
            ("report", "Thread \"Alpha\" reported:\nNoted"),
        ]
    );
}

/// Side A, G6: words a person steers into a thread while it works on the
/// orchestrator's task are read before its answer, and told with that run's
/// report; how they are sent is the person's choice, never changed.
#[test]
fn words_read_before_the_answer_are_told_with_that_run() {
    let scratch = scratch("q-read");
    let client = scratch.client();
    let (project, main) = create(&client, &scratch, "Read");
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
    let words = "Actually, use spaces";
    client
        .send(&relay::request(
            &alpha,
            "p",
            json!({"type": "prompt", "message": words, "streamingBehavior": "steer"}),
        ))
        .unwrap();
    let alpha_file = file_of(&client, &alpha);
    wait("written", || {
        log(&scratch, false)
            .iter()
            .any(|line| line.starts_with(&format!("how {alpha_file}")))
    });
    assert!(
        log(&scratch, false).contains(&format!("how {alpha_file} steer")),
        "as the person sent them: {:?}",
        log(&scratch, false)
    );
    // It reads them after a tool's result, then answers.
    emit(
        &client,
        &scratch,
        &alpha,
        &[
            json!({"type": "message_end", "message": {"role": "user",
                "content": [{"type": "text", "text": words}]}}),
            json!({"type": "turn_start"}),
            json!({"type": "message_end", "message": {"role": "assistant", "stopReason": "stop",
                "content": [{"type": "text", "text": "Asked."}]}}),
            json!({"type": "agent_settled", "aborted": false}),
        ],
    );
    let all = reports(&scratch, &main_file, 1);
    let texts: Vec<(&str, String)> = all
        .iter()
        .map(|one| (one.0.as_str(), one.3.clone()))
        .collect();
    assert_eq!(
        texts,
        [
            (
                "heard",
                format!(
                    "Said in thread \"Alpha\" while it worked on what you gave it, in quotes (its report follows as its own message):\nA person, \"{}\", wrote in it: \"{words}\"",
                    person()
                )
            ),
            ("report", "Thread \"Alpha\" reported:\nAsked.".to_string()),
        ]
    );
}

/// Side A, G3's sixth moment: a pull request a thread opened just before the
/// server was killed, before the engine heard of the command, is followed
/// after the restart, so its news is told.
#[test]
fn a_pull_request_opened_just_before_a_kill_is_followed() {
    let scratch = scratch("q-pull");
    let server = Killable::run(&scratch, &[]);
    let client = scratch.client();
    let (project, main) = create(&client, &scratch, "Pull");
    attach(&client, &main);
    start(&client, &scratch, &main, "Six", "hold-run six");
    let six = thread(&client, &project, "Six")["session"]
        .as_str()
        .unwrap()
        .to_string();
    let file = file_of(&client, &six);
    wait("it works", || {
        saved(&scratch, &project)["threads"][0]["run"] == "busy"
    });
    drop(client);
    server.kill();
    // Its conversation has the command and what it printed; the engine never
    // heard of it.
    let url = "https://github.com/acme/sample/pull/7";
    let lines = [
        json!({"type": "message", "message": {"role": "assistant", "stopReason": "toolUse",
            "content": [{"type": "toolCall", "id": "c1", "name": "bash",
                "arguments": {"command": "gh pr create --fill"}}]}}),
        json!({"type": "message", "message": {"role": "toolResult", "toolCallId": "c1",
            "toolName": "bash", "content": [{"type": "text", "text": format!("Creating pull request\n{url}\n")}]}}),
    ];
    let mut conversation = std::fs::OpenOptions::new()
        .append(true)
        .open(&file)
        .unwrap();
    use std::io::Write as _;
    for line in lines {
        writeln!(conversation, "{line}").unwrap();
    }
    drop(conversation);
    // Its file wasn't saved with the project yet: it is known once its agent
    // starts again.
    let path = scratch.0.join(format!("state/projects/{project}.json"));
    let mut state = saved(&scratch, &project);
    state["threads"][0].as_object_mut().unwrap().remove("file");
    std::fs::write(&path, state.to_string()).unwrap();
    let _server = Killable::run(&scratch, &[]);
    let client = scratch.client();
    let mut pulls = Value::Null;
    wait("followed", || {
        pulls = thread(&client, &project, "Six")["pulls"].clone();
        pulls[0]["url"] == url
    });
}

/// Side A, G17, G2, A7, D3, G4: threads started together stand in the order
/// they were started, the newest first, however fast each agent starts.
#[test]
fn threads_started_together_stand_in_the_order_they_were_started() {
    let scratch = scratch("q-together");
    let client = scratch.client();
    let (project, main) = create(&client, &scratch, "Together");
    attach(&client, &main);
    let names: Vec<String> = (1..=8).map(|n| format!("T{n}")).collect();
    let lines: String = names
        .iter()
        .enumerate()
        .map(|(at, name)| {
            let args = json!({"tool": "project_start_thread",
                "input": {"name": name, "task": format!("hold-run {name}")}, "call": format!("c{at}")});
            let placeholder = json!({"v": 1, "op": "tool", "args": args}).to_string();
            format!(
                "{}\n",
                json!({"type": "extension_ui_request", "id": format!("together-{at}"),
                    "method": "input", "title": "gentle-projects:call", "placeholder": placeholder})
            )
        })
        .collect();
    std::fs::write(scratch.0.join("project/emit"), lines).unwrap();
    client
        .send(&relay::request(&main, "e", json!({"type": "emit"})))
        .unwrap();
    wait("all at work", || {
        order_in(&client, &project, "busy").len() == 8
    });
    let newest_first: Vec<String> = names.iter().rev().cloned().collect();
    assert_eq!(order_in(&client, &project, "busy"), newest_first);
}

/// A follow-up a person queues while the thread works stays one: it is read
/// after the run's answer, and makes the next run.
#[test]
fn a_follow_up_is_sent_as_queued_and_makes_the_next_run() {
    let scratch = scratch("q-follow");
    let client = scratch.client();
    let (project, main) = create(&client, &scratch, "Follow");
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
    let words = "After that, tidy up";
    client
        .send(&relay::request(
            &alpha,
            "p",
            json!({"type": "prompt", "message": words, "streamingBehavior": "followUp"}),
        ))
        .unwrap();
    let alpha_file = file_of(&client, &alpha);
    wait("written", || {
        log(&scratch, false).contains(&format!("how {alpha_file} followUp"))
    });
    emit(
        &client,
        &scratch,
        &alpha,
        &[
            json!({"type": "message_end", "message": {"role": "assistant", "stopReason": "stop",
                "content": [{"type": "text", "text": "Did the task"}]}}),
            json!({"type": "message_end", "message": {"role": "user",
                "content": [{"type": "text", "text": words}]}}),
            json!({"type": "turn_start"}),
            json!({"type": "message_end", "message": {"role": "assistant", "stopReason": "stop",
                "content": [{"type": "text", "text": "Tidied"}]}}),
            json!({"type": "agent_settled", "aborted": false}),
        ],
    );
    let all = reports(&scratch, &main_file, 2);
    let kinds: Vec<(&str, &str)> = all
        .iter()
        .map(|one| (one.0.as_str(), one.3.as_str()))
        .collect();
    assert_eq!(
        kinds[0],
        ("report", "Thread \"Alpha\" reported:\nDid the task")
    );
    assert_eq!(kinds[1].0, "heard");
    assert!(
        kinds[1]
            .1
            .starts_with("Thread \"Alpha\" ran without you asking.")
    );
    assert_eq!(kinds[2], ("report", "Thread \"Alpha\" reported:\nTidied"));
}

/// Side A, G3 under load: an agent that doesn't say its conversation file
/// in time as it starts is asked again; a run a kill cuts short then goes on
/// in its own conversation, never in a new one.
#[test]
fn a_conversation_not_known_in_time_is_learned_later_and_resumed_after_a_kill() {
    let scratch = scratch("q-late");
    let server = Killable::run(&scratch, &[]);
    let client = scratch.client();
    let (project, main) = create(&client, &scratch, "Late");
    attach(&client, &main);
    wait("the orchestrator's file", || {
        saved(&scratch, &project)["orchestrator"]["file"].is_string()
    });
    std::fs::write(scratch.0.join("project/state-late"), "").unwrap();
    start(&client, &scratch, &main, "Slow", "hold-run slow");
    let slow = thread(&client, &project, "Slow")["session"]
        .as_str()
        .unwrap()
        .to_string();
    // Longer than the server waits for it as it starts.
    std::thread::sleep(Duration::from_millis(6000));
    assert!(saved(&scratch, &project)["threads"][0]["file"].is_null());
    std::fs::remove_file(scratch.0.join("project/state-late")).unwrap();
    // Its next call (here the one that confirms a delivery) asks again.
    tool(
        &client,
        &scratch,
        &main,
        "project_message_thread",
        json!({"to": "Slow", "message": "more"}),
    );
    let _ = &slow;
    let mut file = String::new();
    wait("learned", || {
        file = saved(&scratch, &project)["threads"][0]["file"]
            .as_str()
            .unwrap_or_default()
            .to_string();
        !file.is_empty()
    });
    drop(client);
    server.kill();
    let _server = Killable::run(&scratch, &[]);
    wait("it goes on in its own conversation", || {
        log(&scratch, false)
            .iter()
            .any(|line| line.starts_with(&format!("go-on {file} ")))
    });
}

/// Side A, G3's first moment under load: a thread killed before its agent
/// wrote its conversation (Pi writes it with the first answer) has nothing to
/// go on with: it is given its task again, not told to go on.
#[test]
fn a_thread_killed_before_its_conversation_was_written_gets_its_task_again() {
    let scratch = scratch("q-nofile");
    let server = Killable::run(&scratch, &[]);
    let client = scratch.client();
    let (project, main) = create(&client, &scratch, "Nofile");
    attach(&client, &main);
    start(&client, &scratch, &main, "Lazy", "hold-run lazy");
    let lazy = thread(&client, &project, "Lazy")["session"]
        .as_str()
        .unwrap()
        .to_string();
    let file = file_of(&client, &lazy);
    wait("it works", || {
        saved(&scratch, &project)["threads"][0]["run"] == "busy"
    });
    drop(client);
    server.kill();
    std::fs::remove_file(&file).unwrap();
    let _server = Killable::run(&scratch, &[]);
    let client = scratch.client();
    let mut told = Vec::new();
    wait("told again", || {
        let lazy_file = file_of(&client, &lazy);
        told = raw_deliveries(&scratch, &lazy_file);
        told.iter().any(|one| one["kind"] == "task")
    });
    let task = told.iter().find(|one| one["kind"] == "task").unwrap();
    assert_eq!(task["text"], "hold-run lazy", "{task}");
    assert_eq!(task["from"], "main", "{task}");
    assert_eq!(went_on(&scratch, &file), 0, "nothing to go on with");
}

/// Side A, G1: a thread knows the project as it stood when it was started,
/// however long its agent takes to start; what changed since reaches it as
/// news.
#[test]
fn a_thread_knows_the_project_as_it_stood_when_it_was_started() {
    let scratch = scratch("q-spawned");
    let client = scratch.client();
    let (project, main) = create(&client, &scratch, "Spawned");
    attach(&client, &main);
    start(&client, &scratch, &main, "Colour", "hold-run colour");
    let colour = thread(&client, &project, "Colour")["session"]
        .as_str()
        .unwrap()
        .to_string();
    // Another agent notes something before this one's agent asks for its
    // section.
    let noted = tool(
        &client,
        &scratch,
        &main,
        "project_remember",
        json!({"line": "Docs: the API has three endpoints"}),
    );
    assert_eq!(noted["ok"], true, "{noted}");
    attach(&client, &colour);
    let begun = call(&client, &scratch, &colour, "begin", json!({"fresh": true}));
    let section = begun["result"]["section"].as_str().unwrap_or_default();
    assert!(!section.contains("three endpoints"), "{section}");
    let news = begun["result"]["news"].as_str().unwrap_or_default();
    assert!(
        news.contains("Docs: the API has three endpoints"),
        "{begun}"
    );
    // Later begins keep what they said.
    let again = call(&client, &scratch, &colour, "begin", json!({"fresh": false}));
    assert_eq!(again["result"]["section"], begun["result"]["section"]);
}

/// Side A, A9: threads started together keep their order through the turns
/// that follow, however long each agent took to start: an agent's turns
/// count from when its work came, not from when its process was ready.
#[test]
fn an_agent_slow_to_start_keeps_its_place_through_its_turns() {
    let scratch = scratch("q-lag");
    let client = scratch.client();
    let (project, main) = create(&client, &scratch, "Lag");
    attach(&client, &main);
    start(&client, &scratch, &main, "Alpha", "slow-boot alpha");
    start(&client, &scratch, &main, "Beta", "hold-run beta");
    wait("both at work", || {
        order_in(&client, &project, "busy").len() == 2
    });
    assert_eq!(order_in(&client, &project, "busy"), ["Beta", "Alpha"]);
    let session = |name: &str| {
        thread(&client, &project, name)["session"]
            .as_str()
            .unwrap()
            .to_string()
    };
    let (alpha, beta) = (session("Alpha"), session("Beta"));
    // Each ran a tool and asked the model again: Alpha, a second behind
    // from the start, does so a moment after Beta.
    attach(&client, &beta);
    emit(&client, &scratch, &beta, &[json!({"type": "turn_start"})]);
    std::thread::sleep(Duration::from_millis(200));
    attach(&client, &alpha);
    emit(&client, &scratch, &alpha, &[json!({"type": "turn_start"})]);
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(order_in(&client, &project, "busy"), ["Beta", "Alpha"]);
}

/// Side A, G3's third moment: a thread answered its task ("Asked."), its
/// answer to the question came in after, and the server was killed before
/// the run that reads it ended: the run that answered is reported once, and
/// the answer goes with the run that goes on.
#[test]
fn a_run_that_answered_before_a_kill_is_reported_and_the_answer_goes_on() {
    let scratch = scratch("q-answered-kill");
    let server = Killable::run(&scratch, &[]);
    let client = scratch.client();
    let (project, main) = create(&client, &scratch, "Moment");
    attach(&client, &main);
    let main_file = file_of(&client, &main);
    start(&client, &scratch, &main, "Three", "hold-run three");
    let three = thread(&client, &project, "Three")["session"]
        .as_str()
        .unwrap()
        .to_string();
    attach(&client, &three);
    let file = file_of(&client, &three);
    let id = asks(&client, &scratch, &three, json!({"question": "Go ahead?"}));
    // It answered its task; Pi keeps the run going for what comes after.
    let said = json!({"type": "message", "message": {"role": "assistant", "stopReason": "stop",
        "content": [{"type": "text", "text": "Asked."}]}});
    std::fs::OpenOptions::new()
        .append(true)
        .open(&file)
        .and_then(|mut conversation| {
            use std::io::Write as _;
            writeln!(conversation, "{said}")
        })
        .unwrap();
    let answered = answer(&client, &project, &three, &id, json!({"value": "Yes"}));
    assert_eq!(answered["type"], "project_answered", "{answered}");
    wait("the answer in its conversation", || {
        raw_deliveries(&scratch, &file)
            .iter()
            .any(|one| one["kind"] == "answer")
    });
    drop(client);
    server.kill();
    let _server = Killable::run(&scratch, &[]);
    let client = scratch.client();
    let all = reports(&scratch, &main_file, 1);
    assert!(
        all.iter()
            .any(|one| one.3 == "Thread \"Three\" reported:\nAsked."),
        "{all:?}"
    );
    attach(&client, &three);
    wait("it goes on", || {
        thread(&client, &project, "Three")["run"]["state"] == "busy"
    });
    client
        .send(&relay::request(&three, "s", json!({"type": "settle"})))
        .unwrap();
    let all = reports(&scratch, &main_file, 2);
    let heard: Vec<_> = all.iter().filter(|one| one.0 == "heard").collect();
    assert_eq!(heard.len(), 1, "{all:?}");
    assert!(
        heard[0]
            .3
            .starts_with("Thread \"Three\" ran without you asking.")
            && heard[0].3.contains("with \"Yes\""),
        "{all:?}"
    );
}
