//! A project lives on one machine (`docs/projects.md`, "Where a project
//! lives"): the app reaches that machine's server over SSH, as it reaches any
//! other machine, and everything of the project happens there. The client
//! runs the stand-in `ssh` of [`super::machines`] with the arguments and the
//! remote command `pi_rpc::remote::ssh` gives its `ssh`; the stand-in runs
//! that command in the other machine's environment, where
//! `gentle-shell-server stdio` starts the server when none runs. The client's
//! own computer (`home`) runs no server at all.

use super::machines::{Machine, World};
use super::projects::{
    ask, attach, call, delivered, file_of, log, reports, start, thread, view, wait,
};
use super::*;

use pi_rpc::UiAnswer;
use pi_rpc::remote::relay::projects::{ProjectEdit, ProjectRequest, ThreadAct, ThreadAnswer};

/// The remote command the app tries first (`pi_rpc::remote::ssh`,
/// `REMOTE_COMMANDS`), for sh, bash, zsh and fish.
const REMOTE_COMMAND: &str = "command -v gentle-shell-server >/dev/null 2>&1 && exec gentle-shell-server stdio || \
     exec \"$HOME/.local/bin/gentle-shell-server\" stdio";

/// A client on the world's home that reaches machine `name`'s server over
/// the stand-in `ssh`, as the app does, with the server's `hello`. Nothing
/// of this process's environment reaches the other machine but the `PATH`
/// and login shell its sshd would give.
fn over_ssh(world: &World, name: &str) -> (Connection, Value) {
    let bin = &world.home.bin;
    let mut ssh = Command::new(bin.join("ssh"));
    ssh.env_clear()
        .env("PATH", format!("{}:/usr/bin:/bin", bin.display()))
        .env("SHELL", bin.join("login-shell"))
        .args([
            "-T",
            "-o",
            "BatchMode=yes",
            "-o",
            "ConnectTimeout=15",
            "-o",
            "ServerAliveInterval=15",
            "-o",
            "ServerAliveCountMax=3",
            "--",
        ])
        .arg(format!("me@{name}"))
        .arg(REMOTE_COMMAND);
    {
        use std::os::unix::process::CommandExt as _;
        ssh.process_group(0);
    }
    ssh.stdin(Stdio::piped()).stdout(Stdio::piped());
    // The stand-in was just written: while another test's thread forks, the
    // script may still be open for writing in that child (ETXTBSY).
    let mut tries = 0;
    let child = loop {
        match ssh.spawn() {
            Ok(child) => break child,
            Err(error) if error.raw_os_error() == Some(26) && tries < 100 => {
                tries += 1;
                std::thread::sleep(Duration::from_millis(20));
            }
            Err(error) => panic!("could not start ssh: {error}"),
        }
    };
    let connection = Connection::plain(Stream::Child(child), format!("ssh://me@{name}")).unwrap();
    connection.send(&plain::hello()).unwrap();
    let hello = plain::first_message(&connection, Duration::from_secs(30)).expect("hello");
    plain::check_hello(&hello).unwrap();
    assert_eq!(hello["server"], env!("CARGO_PKG_VERSION"));
    (connection, hello)
}

/// The answer to `request`, sent as the app sends it, under `id`.
fn request(client: &Connection, id: &str, request: ProjectRequest) -> Value {
    ask(client, request.to_json(id))
}

/// The projects `client` is told of, as `project_list` answers.
fn listed(client: &Connection) -> Value {
    let answer = request(client, "l", ProjectRequest::List);
    assert_eq!(answer["type"], "projects", "{answer}");
    answer
}

/// A new project at `folder` on the client's server: its id and orchestrator.
fn made(client: &Connection, name: &str, folder: &str) -> (String, String) {
    let created = request(
        client,
        &format!("c-{name}"),
        ProjectRequest::Create {
            name: name.into(),
            folder: Some(folder.into()),
            launch: None,
        },
    );
    assert_eq!(created["type"], "project_created", "{created}");
    (
        created["project"].as_str().unwrap().into(),
        created["session"].as_str().unwrap().into(),
    )
}

/// `path`, as the server names a folder it resolved.
fn resolved(path: &Path) -> String {
    dunce::canonicalize(path).unwrap().display().to_string()
}

/// The session of thread `name` of `project`.
fn session_of(client: &Connection, project: &str, name: &str) -> String {
    thread(client, project, name)["session"]
        .as_str()
        .unwrap()
        .to_string()
}

/// Whether `machine`'s server runs.
fn runs(machine: &Machine) -> bool {
    let status = machine.command("status").output().unwrap();
    status.stdout.starts_with(b"running;")
}

/// How many of the orchestrator's reports are thread `name`'s and say
/// `words`.
fn reported(machine: &Machine, main_file: &str, name: &str, words: &str) -> usize {
    delivered(&machine.scratch, main_file)
        .iter()
        .filter(|one| one.0 == "report" && one.3 == format!("Thread \"{name}\" reported:\n{words}"))
        .count()
}

/// Everything a person does with a project, from a client on another
/// computer over SSH, happens on that machine: it is made there with a
/// folder there, its orchestrator and threads run there, and its memory,
/// answers, stops and removal are that server's.
#[test]
fn a_client_over_ssh_makes_runs_and_removes_a_project_on_that_machine() {
    let world = World::new("ph1", 1);
    let (home, there) = (&world.home, &world.boxes[0]);
    let (client, hello) = over_ssh(&world, "box");
    assert_eq!(hello["projects"], 1, "{hello}");
    assert!(there.dir().join("ssh.pids").is_file(), "through ssh");
    assert!(runs(there), "ssh started the server there");
    assert_eq!(listed(&client)["projects"], json!([]));

    // Made with a folder there: `~` is that machine's home.
    let (at_home, _) = made(&client, "Notes", "~");
    assert_eq!(
        view(&client, &at_home)["folder"],
        resolved(&there.dir().join("home")).as_str()
    );
    let (project, main) = made(&client, "Shop", &there.folder());
    let shop = view(&client, &project);
    assert_eq!(
        shop["folder"],
        resolved(Path::new(&there.folder())).as_str()
    );
    let names: Vec<_> = listed(&client)["projects"]
        .as_array()
        .unwrap()
        .iter()
        .map(|one| one["name"].clone())
        .collect();
    assert_eq!(names.len(), 2, "{names:?}");
    assert!(names.contains(&json!("Notes")) && names.contains(&json!("Shop")));

    // Its orchestrator opens and runs there.
    let snapshot = attach(&client, &main);
    assert_eq!(snapshot["type"], "snapshot", "{snapshot}");
    let role = call(&client, &there.scratch, &main, "hello", json!({}));
    assert_eq!(role["result"]["role"], "orchestrator", "{role}");
    let main_file = file_of(&client, &main);
    assert!(main_file.starts_with(&resolved(there.dir())), "{main_file}");

    // A thread runs there and reports there.
    start(&client, &there.scratch, &main, "Build", "quick build");
    reports(&there.scratch, &main_file, 1);
    assert_eq!(reported(there, &main_file, "Build", "Done: quick build"), 1);
    let build = thread(&client, &project, "Build");
    assert_eq!(
        build["folder"],
        resolved(Path::new(&there.folder())).as_str()
    );
    assert_eq!(build["run"]["state"], "idle", "{build}");

    // Its memory, edited from here, is kept there.
    let edited = request(
        &client,
        "m",
        ProjectRequest::Edit {
            project: project.clone(),
            edit: ProjectEdit::Memory {
                memory: "- Prices are in cents".into(),
                was: String::new(),
            },
        },
    );
    assert_eq!(edited["type"], "project_edited", "{edited}");
    assert_eq!(
        view(&client, &project)["record"]["memory"],
        "- Prices are in cents"
    );
    let saved = there.dir().join(format!("state/projects/{project}.json"));
    assert!(
        std::fs::read_to_string(&saved)
            .unwrap()
            .contains("Prices are in cents")
    );

    // A thread's question, answered from here.
    start(&client, &there.scratch, &main, "Asks", "ask-first colors");
    let mut question = Value::Null;
    wait("its question", || {
        question = thread(&client, &project, "Asks")["question"].clone();
        !question.is_null()
    });
    assert_eq!(question["text"], "Which color?");
    let answered = ask(
        &client,
        ThreadAnswer {
            project: project.clone(),
            thread: session_of(&client, &project, "Asks"),
            dialog: question["dialog"].as_str().unwrap().into(),
            answer: UiAnswer::Value("Red".into()),
        }
        .to_json("a"),
    );
    assert_eq!(answered["type"], "project_answered", "{answered}");
    reports(&there.scratch, &main_file, 2);
    assert_eq!(reported(there, &main_file, "Asks", "Chose Red"), 1);

    // A thread stopped from here.
    start(&client, &there.scratch, &main, "Long", "hold-run long");
    wait("it works", || {
        thread(&client, &project, "Long")["run"]["state"] == "busy"
    });
    let stopped = request(
        &client,
        "s",
        ProjectRequest::Thread {
            project: project.clone(),
            thread: session_of(&client, &project, "Long"),
            act: ThreadAct::Stop,
        },
    );
    assert_eq!(stopped["type"], "project_thread_done", "{stopped}");
    reports(&there.scratch, &main_file, 3);
    assert_eq!(
        reported(there, &main_file, "Long", "A person stopped this thread."),
        1
    );

    // Removed from here: gone there.
    let removed = request(
        &client,
        "r",
        ProjectRequest::Remove {
            project: project.clone(),
        },
    );
    assert_eq!(removed["type"], "project_removed", "{removed}");
    let left = listed(&client)["projects"].clone();
    assert_eq!(left.as_array().unwrap().len(), 1, "{left}");
    assert_eq!(left[0]["id"], at_home.as_str());
    assert!(!saved.exists(), "its file there is gone");

    // Nothing of it ran on the client's computer.
    assert!(!home.dir().join("state").exists());
    assert!(log(&home.scratch, false).is_empty());
}

/// The client goes away while threads work (the app closed, or its computer
/// asleep): they go on there, one ends and reports with nobody connected,
/// and a client that comes back finds both where they are.
#[test]
fn the_work_goes_on_without_a_client_and_is_there_when_one_comes_back() {
    let world = World::new("ph2", 1);
    let there = &world.boxes[0];
    let (client, _) = over_ssh(&world, "box");
    let (project, main) = made(&client, "Away", &there.folder());
    attach(&client, &main);
    let main_file = file_of(&client, &main);
    start(&client, &there.scratch, &main, "Long", "hold-run long");
    wait("it works", || {
        thread(&client, &project, "Long")["run"]["state"] == "busy"
    });
    start(&client, &there.scratch, &main, "Brief", "ask-briefly sizes");
    drop(client);

    // Nobody is connected: the brief one ends on its own and reports.
    wait("its report with nobody there", || {
        reported(there, &main_file, "Brief", "Nobody chose") == 1
    });
    assert!(runs(there));

    let (client, hello) = over_ssh(&world, "box");
    assert_eq!(hello["projects"], 1, "{hello}");
    let listed = listed(&client);
    assert_eq!(listed["projects"][0]["id"], project.as_str(), "{listed}");
    assert_eq!(listed["projects"][0]["working"], 1, "{listed}");
    let long = thread(&client, &project, "Long");
    assert_eq!(long["run"]["state"], "busy", "still at work: {long}");
    let brief = thread(&client, &project, "Brief");
    assert_eq!(brief["run"]["state"], "idle", "{brief}");
    assert_eq!(brief["answer"], "Nobody chose", "{brief}");
    // The one at work ends now, and reports once.
    let long_session = session_of(&client, &project, "Long");
    attach(&client, &long_session);
    client
        .send(&relay::request(
            &long_session,
            "s",
            json!({"type": "settle"}),
        ))
        .unwrap();
    reports(&there.scratch, &main_file, 2);
    assert_eq!(reported(there, &main_file, "Long", "Settled"), 1);
    assert_eq!(reported(there, &main_file, "Brief", "Nobody chose"), 1);
}

/// A client on the project's machine and one from another computer over SSH
/// see the same projects, are told of each other's changes, and see what
/// the other did.
#[test]
fn a_client_on_that_machine_and_one_over_ssh_see_the_same() {
    let world = World::new("ph3", 1);
    let there = &world.boxes[0];
    let (far, _) = over_ssh(&world, "box");
    let near = there.client();
    assert_eq!(listed(&far)["projects"], json!([]));
    assert_eq!(listed(&near)["projects"], json!([]));

    // Made on that machine: the far client is told, and lists it.
    let (project, main) = made(&near, "Both", &there.folder());
    let told = next(&far, "projects_changed");
    assert_eq!(told["project"], project.as_str(), "{told}");
    assert_eq!(listed(&far)["projects"], listed(&near)["projects"]);

    // A thread started from afar: the near client sees it and its report.
    attach(&far, &main);
    let main_file = file_of(&far, &main);
    start(&far, &there.scratch, &main, "One", "quick one");
    reports(&there.scratch, &main_file, 1);
    let seen = thread(&near, &project, "One");
    assert_eq!(seen["answer"], "Done: quick one", "{seen}");
    assert_eq!(seen, thread(&far, &project, "One"));

    // The memory, edited near, reads the same afar.
    let edited = request(
        &near,
        "m",
        ProjectRequest::Edit {
            project: project.clone(),
            edit: ProjectEdit::Memory {
                memory: "- Ship on Fridays".into(),
                was: String::new(),
            },
        },
    );
    assert_eq!(edited["type"], "project_edited", "{edited}");
    let (near_view, far_view) = (view(&near, &project), view(&far, &project));
    assert_eq!(far_view["record"]["memory"], "- Ship on Fridays");
    assert_eq!(near_view, far_view);

    // Removed from afar: gone for the near client too.
    let removed = request(
        &far,
        "r",
        ProjectRequest::Remove {
            project: project.clone(),
        },
    );
    assert_eq!(removed["type"], "project_removed", "{removed}");
    assert_eq!(listed(&near)["projects"], json!([]));
}

/// Over the tailnet its owner may use the machine's projects; someone it only
/// identifies (`--tailnet-allow-identified`) is told in its `hello` that the
/// server runs projects, and each request is refused: this is what the app
/// sees of such a machine.
#[test]
fn over_the_tailnet_the_owner_lists_projects_and_an_identified_caller_is_refused() {
    let scratch = Scratch::new("ph-tail");
    let tailscale = stand_in_tailscale(&scratch);
    tailnet_status(&scratch, json!(null));
    let port = free_port();
    let started = scratch
        .command("start")
        .arg(format!("--tailnet={port}"))
        .arg("--tailnet-allow-identified")
        .env("GENTLE_SHELL_TAILSCALE", &tailscale)
        .output()
        .unwrap();
    assert!(started.status.success(), "{started:?}");

    tailnet_caller(&scratch, 7);
    let (owner, greeted) = dial_tailnet(port).unwrap();
    assert_eq!(greeted.unwrap().unwrap()["projects"], 1);
    assert_eq!(
        request(&owner, "l", ProjectRequest::List),
        json!({"type": "projects", "id": "l", "projects": [], "unreadable": []})
    );

    tailnet_caller(&scratch, 8);
    let (identified, greeted) = dial_tailnet(port).unwrap();
    assert_eq!(greeted.unwrap().unwrap()["projects"], 1);
    identified.send(&ProjectRequest::List.to_json("l")).unwrap();
    assert_eq!(
        plain::first_message(&identified, Duration::from_secs(10)).unwrap(),
        json!({"type": "error", "id": "l",
            "message": "only this machine's owner may use its projects"})
    );
}
