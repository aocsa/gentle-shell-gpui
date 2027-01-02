//! Threads on other machines (`docs/projects.md`, "Other machines"): a
//! project's home runs a thread as a guest of another machine's own server,
//! reached over SSH as the app reaches it. Each test runs real servers with
//! state folders and homes of their own; the home's `ssh` is a stand-in on
//! its PATH that runs the other machine's `gentle-shell-server stdio` in
//! that machine's environment (`me@box`, `me@box2`), or answers as an older
//! server (`me@old`). A file `ssh.block` in a machine's folder makes it
//! unreachable, and killing the pids in its `ssh.pids` cuts the link.

use super::projects::{
    ask, attach, call, create, delivered, file_of, log, once_each, raw_deliveries, reports,
    scratch, thread, tool, view, wait, went_on,
};
use super::*;

use std::time::Instant;

/// A machine of a test: a scratch with a home of its own, whose servers
/// find the stand-in `ssh` in `bin` first.
pub(super) struct Machine {
    pub(super) scratch: Scratch,
    pub(super) bin: PathBuf,
}

impl Machine {
    pub(super) fn dir(&self) -> &Path {
        &self.scratch.0
    }

    pub(super) fn folder(&self) -> String {
        self.dir().join("project").display().to_string()
    }

    pub(super) fn command(&self, arg: &str) -> Command {
        let mut command = self.scratch.command(arg);
        command
            .env("HOME", self.dir().join("home"))
            .env("PATH", format!("{}:/usr/bin:/bin", self.bin.display()))
            .env("SHELL", self.bin.join("login-shell"));
        command
    }

    /// Its server, started and answering; its stderr in `server.log`.
    fn run(&self) -> Running {
        let spawn = || {
            let err = std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(self.dir().join("server.log"))
                .unwrap();
            self.command("run")
                .stdout(Stdio::null())
                .stderr(err)
                .spawn()
                .unwrap()
        };
        let mut child = spawn();
        for _ in 0..400 {
            let status = self.command("status").output().unwrap();
            if status.stdout.starts_with(b"running;") {
                return Running(Some(child));
            }
            if child.try_wait().unwrap().is_some() {
                child = spawn();
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        panic!("the server did not start");
    }

    pub(super) fn client(&self) -> Connection {
        Scratch::greet(self.command("stdio")).0
    }

    /// Its link from the home cut: unreachable, and the bridge killed.
    fn cut(&self) {
        std::fs::write(self.dir().join("ssh.block"), "").unwrap();
        let pids = std::fs::read_to_string(self.dir().join("ssh.pids")).unwrap_or_default();
        for pid in pids.lines() {
            let _ = Command::new("kill").args(["-9", pid]).output();
        }
    }

    /// Reachable again.
    fn mend(&self) {
        let _ = std::fs::remove_file(self.dir().join("ssh.block"));
    }
}

/// A server run by a test: killed when dropped.
struct Running(Option<std::process::Child>);

impl Running {
    /// SIGKILL: it saves and says nothing.
    fn kill(mut self) {
        if let Some(mut child) = self.0.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        if let Some(mut child) = self.0.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

/// The folder of the stand-in `ssh`, with `gentle-shell-server` and the
/// login shell the servers read their PATH from, in `home`'s scratch.
fn stand_in_ssh(home: &Path, boxes: &[(&str, &Path)]) -> PathBuf {
    let bin = home.join("bin");
    std::fs::create_dir_all(&bin).unwrap();
    let _ = std::os::unix::fs::symlink(SERVER, bin.join("gentle-shell-server"));
    let mut cases = String::new();
    for (name, dir) in boxes {
        cases.push_str(&format!(
            "  *me@{name}\\ *|*me@{name}) dir='{}' ;;\n",
            dir.display()
        ));
    }
    let script = format!(
        r#"#!/bin/sh
for last; do :; done
case "$*" in
  *me@old\ *|*me@old)
    read -r hello || exit 1
    printf '%s\n' '{{"type":"hello","version":1,"server":"0.1.0"}}'
    while read -r line; do [ -z "$line" ] && echo; done
    exit 0 ;;
{cases}  *) echo "ssh: Could not resolve hostname: nowhere" >&2; exit 255 ;;
esac
if [ -f "$dir/ssh.block" ]; then
  echo "ssh: connect to host box port 22: Connection refused" >&2
  exit 255
fi
printf '%s\n' "$$" >> "$dir/ssh.pids"
export HOME="$dir/home" GENTLE_SHELL_SERVER_DIR="$dir/state" GENTLE_SHELL_BIN="$dir/gentle-shell" \
  GENTLE_PI_CONFIG_HOME="$dir/gentle-ai" GENTLE_SHELL_SERVER_TEST_IDLE_FLOOR_SECS=1
exec sh -c "$last"
"#
    );
    let ssh = bin.join("ssh");
    std::fs::write(&ssh, script).unwrap();
    let shell = bin.join("login-shell");
    std::fs::write(
        &shell,
        format!(
            "#!/bin/sh\nprintf '__GENTLE_PATH_START__%s__GENTLE_PATH_END__' '{}:/usr/bin:/bin'\n",
            bin.display()
        ),
    )
    .unwrap();
    use std::os::unix::fs::PermissionsExt as _;
    for script in [&ssh, &shell] {
        std::fs::set_permissions(script, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    bin
}

/// A home and the other machines of a test, linked by the stand-in ssh: the
/// machines' names are `box`, `box2`….
pub(super) struct World {
    pub(super) home: Machine,
    pub(super) boxes: Vec<Machine>,
}

impl World {
    pub(super) fn new(name: &str, boxes: usize) -> Self {
        // The home's scratch holds the stand-in; it is made first.
        let probe = scratch(&format!("{name}h"));
        let names: Vec<String> = (0..boxes)
            .map(|at| {
                if at == 0 {
                    "box".into()
                } else {
                    format!("box{}", at + 1)
                }
            })
            .collect();
        let others: Vec<Scratch> = (0..boxes)
            .map(|at| scratch(&format!("{name}g{at}")))
            .collect();
        let pairs: Vec<(&str, &Path)> = names
            .iter()
            .zip(&others)
            .map(|(name, scratch)| (name.as_str(), scratch.0.as_path()))
            .collect();
        let bin = stand_in_ssh(&probe.0, &pairs);
        let wrap = |scratch: Scratch| {
            std::fs::create_dir_all(scratch.0.join("home")).unwrap();
            Machine {
                scratch,
                bin: bin.clone(),
            }
        };
        Self {
            home: wrap(probe),
            boxes: others.into_iter().map(wrap).collect(),
        }
    }
}

/// `machine`'s id as the app saves it: its SSH address.
fn ssh_id(name: &str) -> String {
    format!("ssh://me@{name}")
}

/// Ticks machine `name` for the threads of `project`, at `folder`.
fn tick(client: &Connection, project: &str, name: &str, folder: &str, vms: bool) -> Value {
    let machine = ssh_id(name);
    ask(
        client,
        json!({"type": "project_edit", "id": format!("tick-{name}"), "project": project,
            "edit": {"do": "place", "machine": machine,
                "place": {"machine": machine, "name": name, "folder": folder, "vms": vms}}}),
    )
}

/// Unticks machine `machine` (an id).
fn untick(client: &Connection, project: &str, machine: &str) -> Value {
    ask(
        client,
        json!({"type": "project_edit", "id": format!("untick-{machine}"), "project": project,
            "edit": {"do": "place", "machine": machine, "place": null}}),
    )
}

fn instructions(client: &Connection, project: &str, text: &str) {
    let edited = ask(
        client,
        json!({"type": "project_edit", "id": "i", "project": project,
            "edit": {"do": "instructions", "text": text}}),
    );
    assert_eq!(edited["type"], "project_edited", "{edited}");
}

/// Starts thread `name` with `task` on machine `on` through the
/// orchestrator's tool: its answer.
fn start_on(
    client: &Connection,
    home: &Machine,
    main: &str,
    name: &str,
    task: &str,
    on: &str,
) -> Value {
    tool(
        client,
        &home.scratch,
        main,
        "project_start_thread",
        json!({"name": name, "task": task, "machine": on}),
    )
}

/// The reports of thread `name` among `all`.
fn reports_of(all: &[(String, String, String, String)], name: &str) -> usize {
    all.iter()
        .filter(|one| one.0 == "report" && one.3.starts_with(&format!("Thread \"{name}\"")))
        .count()
}

/// Waits until every other machine of `project` is connected.
fn connected(client: &Connection, project: &str) {
    wait("the links up", || {
        view(client, project)["machines"]
            .as_array()
            .is_some_and(|all| all.iter().all(|one| one["link"] == "connected"))
    });
}

/// A project with an orchestrator at `home`: its id, session and file.
fn project(client: &Connection, home: &Machine, name: &str) -> (String, String, String) {
    let (project, main) = create(client, &home.scratch, name);
    attach(client, &main);
    let file = file_of(client, &main);
    (project, main, file)
}

#[test]
fn a_thread_runs_on_another_machine_with_its_project_and_reports_home_once() {
    let world = World::new("mg1", 1);
    let (home, there) = (&world.home, &world.boxes[0]);
    let _there = there.run();
    let _home = home.run();
    let client = home.client();
    let (project, main, main_file) = project(&client, home, "Far");
    instructions(&client, &project, "Write in short sentences.");
    let ticked = tick(&client, &project, "box", &there.folder(), true);
    assert_eq!(ticked["type"], "project_edited", "{ticked}");
    // The project's own machine was ticked first, as the original's tab does.
    let places = view(&client, &project)["places"].clone();
    assert_eq!(places[0]["machine"], "local", "{places}");
    assert_eq!(places[0]["folder"], home.folder().as_str());
    assert_eq!(places[1]["machine"], ssh_id("box").as_str());

    let started = start_on(&client, home, &main, "Far", "hold-run far", "box");
    assert_eq!(started["ok"], true, "{started}");
    let far = thread(&client, &project, "Far");
    assert_eq!(far["machine"], ssh_id("box").as_str(), "{far}");
    assert_eq!(far["folder"], there.folder().as_str());
    let session = far["session"].as_str().unwrap().to_string();
    // It runs there, with that server's own Projects extension, and nothing
    // of the home's.
    wait("the thread started there", || {
        log(&there.scratch, false)
            .iter()
            .any(|line| line.starts_with("start ") && line.contains("env=1"))
    });
    let started = log(&there.scratch, false).join("\n");
    assert!(started.contains("--extension"), "{started}");
    assert!(
        !started.contains(home.dir().to_str().unwrap()),
        "nothing of the home's: {started}"
    );
    assert!(
        log(&home.scratch, false)
            .iter()
            .all(|line| !line.contains(&session)),
        "it doesn't run at home"
    );
    let box_client = there.client();
    attach(&box_client, &session);
    let hello = call(&box_client, &there.scratch, &session, "hello", json!({}));
    assert_eq!(hello["result"]["role"], "thread", "{hello}");
    // Its section is the home's: its role, the instructions, and the VMs its
    // place says.
    let begun = call(
        &box_client,
        &there.scratch,
        &session,
        "begin",
        json!({"fresh": true}),
    );
    let section = begun["result"]["section"].as_str().unwrap_or_default();
    assert!(
        section.starts_with("You are a thread of a project"),
        "{begun}"
    );
    assert!(section.contains("Write in short sentences."), "{section}");
    assert!(
        section.contains(
            "builds, tests, dev servers, browsers and package installs run in a Boxery VM"
        ),
        "{section}"
    );
    // Its note and the memory cross to the home; news of the home crosses
    // to it.
    let noted = tool(
        &box_client,
        &there.scratch,
        &session,
        "project_note",
        json!({"line": "Halfway there"}),
    );
    assert_eq!(noted["ok"], true, "{noted}");
    assert_eq!(thread(&client, &project, "Far")["line"], "Halfway there");
    let kept = tool(
        &box_client,
        &there.scratch,
        &session,
        "project_remember",
        json!({"line": "Prices are in cents"}),
    );
    assert_eq!(kept["ok"], true, "{kept}");
    let memory = view(&client, &project)["record"]["memory"].clone();
    assert!(
        memory.as_str().unwrap().contains("Prices are in cents"),
        "{memory}"
    );
    instructions(&client, &project, "Write in long sentences.");
    let news = call(
        &box_client,
        &there.scratch,
        &session,
        "news",
        json!({"at": "tool"}),
    );
    let text = news["result"]["text"].as_str().unwrap_or_default();
    assert!(text.starts_with("[Projects "), "{news}");
    assert!(text.contains("Write in long sentences."), "{news}");

    // Its run ends there: reported at home, once.
    box_client
        .send(&relay::request(&session, "s", json!({"type": "settle"})))
        .unwrap();
    let all = reports(&home.scratch, &main_file, 1);
    assert!(
        all.iter()
            .any(|one| one.3 == "Thread \"Far\" reported:\nSettled"),
        "{all:?}"
    );
    std::thread::sleep(Duration::from_millis(1500));
    let all = delivered(&home.scratch, &main_file);
    assert_eq!(reports_of(&all, "Far"), 1, "{all:?}");
    once_each(&home.scratch, &main_file);
    let far = thread(&client, &project, "Far");
    assert_eq!(far["run"]["state"], "idle");
    assert_eq!(far["answer"], "Settled");
    let machines = view(&client, &project)["machines"].clone();
    assert_eq!(machines[0]["machine"], ssh_id("box").as_str(), "{machines}");
    assert_eq!(machines[0]["link"], "connected", "{machines}");
    let told = raw_deliveries(&home.scratch, &main_file);
    let report = told.iter().find(|one| one["kind"] == "report").unwrap();
    assert_eq!(
        report["session"],
        session.as_str(),
        "the sender's: {report}"
    );
    // An artifact is checked where the thread runs, and listed at home.
    let plan = there.dir().join("project/plan.md").display().to_string();
    let missing = tool(
        &box_client,
        &there.scratch,
        &session,
        "project_show_artifact",
        json!({"artifact": plan}),
    );
    assert_eq!(
        missing["error"],
        format!("projects: there is no file \"{plan}\" on its machine"),
        "{missing}"
    );
    std::fs::write(&plan, "# Plan\n").unwrap();
    let forged = tool(
        &box_client,
        &there.scratch,
        &session,
        "project_show_artifact",
        json!({"artifact": plan, "checked": {"version": "forged"}}),
    );
    assert_eq!(forged["ok"], true, "{forged}");
    let artifact = view(&client, &project)["artifacts"][0].clone();
    assert_eq!(artifact["id"], plan.as_str(), "{artifact}");
    assert_eq!(artifact["machine"], ssh_id("box").as_str());
    assert_eq!(artifact["kind"], "document");
    assert_eq!(artifact["thread"], session.as_str());
    assert!(
        artifact["version"].is_string() && artifact["version"] != "forged",
        "read there: {artifact}"
    );

    // Neither another client of that machine nor another home touches it.
    let refused = ask(
        &box_client,
        json!({"type": "project_guest_do", "id": "x1", "thread": session, "do": "stop"}),
    );
    assert_eq!(refused["message"], "follow that home first", "{refused}");
    let followed = ask(
        &box_client,
        json!({"type": "project_guest_follow", "id": "x2", "home": "aaaaaaaaaaaaaaaa",
            "after": 0}),
    );
    assert_eq!(followed["type"], "project_guest_following", "{followed}");
    assert_eq!(
        followed["guests"],
        json!([]),
        "none of its guests: {followed}"
    );
    let refused = ask(
        &box_client,
        json!({"type": "project_guest_do", "id": "x3", "thread": session, "do": "stop"}),
    );
    assert_eq!(refused["message"], "there is no such guest", "{refused}");
    let refused = ask(
        &box_client,
        json!({"type": "project_guest_start", "id": "x4", "home": "aaaaaaaaaaaaaaaa",
            "thread": session, "name": "Mine now"}),
    );
    assert_eq!(
        refused["message"], "that thread is another home's",
        "{refused}"
    );
    // Bounded as the neighbours are.
    let refused = ask(
        &box_client,
        json!({"type": "project_guest_start", "id": "x5", "home": "aaaaaaaaaaaaaaaa",
            "thread": "bbbbbbbbbbbbbbbb", "name": "x".repeat(121)}),
    );
    assert_eq!(refused["type"], "error", "{refused}");
    let saved = there.dir().join("state/project-guests");
    let names: Vec<_> = std::fs::read_dir(&saved)
        .unwrap()
        .flatten()
        .map(|entry| entry.file_name())
        .collect();
    assert_eq!(names.len(), 1, "one home's guests: {names:?}");
    use std::os::unix::fs::PermissionsExt as _;
    let file = saved.join(&names[0]);
    assert_eq!(
        std::fs::metadata(file).unwrap().permissions().mode() & 0o777,
        0o600
    );
}

#[test]
fn unticked_machines_an_older_server_and_the_last_place_are_refused() {
    let world = World::new("mg2", 0);
    let home = &world.home;
    let _home = home.run();
    let client = home.client();
    let (project, main, _) = project(&client, home, "Rules");
    let refused = start_on(&client, home, &main, "Far", "x", "box");
    let why = refused["error"].as_str().unwrap_or_default();
    assert!(
        why == "projects: this project works on its own machine only, and work on another machine needs a project made there.",
        "{refused}"
    );
    assert!(
        view(&client, &project)["threads"]
            .as_array()
            .unwrap()
            .is_empty()
    );
    let ticked = tick(&client, &project, "box", "/srv/work", false);
    assert_eq!(ticked["type"], "project_edited", "{ticked}");
    let refused = start_on(&client, home, &main, "Far", "x", "faraway");
    let why = refused["error"].as_str().unwrap_or_default();
    assert!(
        why.starts_with("projects: the person chose where this project's threads run. Start it with one of these: "),
        "{refused}"
    );
    assert!(
        why.contains("box: `location: { machine: \"ssh://me@box\", folder: \"/srv/work\" }`"),
        "{why}"
    );
    assert!(
        why.ends_with("If the work can only be done elsewhere, ask the person to tick that machine in the project's Machines tab (beside Context)."),
        "{why}"
    );
    // The last machine threads start on stays ticked.
    let unticked = untick(&client, &project, "local");
    assert_eq!(unticked["type"], "project_edited", "{unticked}");
    let kept = untick(&client, &project, &ssh_id("box"));
    assert_eq!(
        kept["message"], "Threads need at least one machine",
        "{kept}"
    );
    let places = view(&client, &project)["places"].clone();
    assert_eq!(places.as_array().unwrap().len(), 1, "{places}");
    assert_eq!(places[0]["machine"], ssh_id("box").as_str());
    // A paired machine's key can't be used here.
    let paired = ask(
        &client,
        json!({"type": "project_edit", "id": "p", "project": project,
            "edit": {"do": "place", "machine": "0f3a9c",
                "place": {"machine": "0f3a9c", "name": "phone", "folder": "/", "vms": false}}}),
    );
    assert_eq!(paired["type"], "error", "{paired}");
    // An older server says why it can't.
    let ticked = tick(&client, &project, "old", "/srv", false);
    assert_eq!(ticked["type"], "project_edited", "{ticked}");
    let refused = start_on(&client, home, &main, "Old", "x", "old");
    let why = refused["error"].as_str().unwrap_or_default();
    assert!(
        why.starts_with("projects: old can't run threads: that machine's gentle-shell-server is too old to run threads of projects; update it there (it runs 0.1.0)"),
        "{refused}"
    );
    assert!(
        view(&client, &project)["threads"]
            .as_array()
            .unwrap()
            .is_empty()
    );
}

#[test]
fn questions_are_answered_from_home_and_stops_and_words_come_from_both_ends() {
    let world = World::new("mg3", 1);
    let (home, there) = (&world.home, &world.boxes[0]);
    let _there = there.run();
    let _home = home.run();
    let client = home.client();
    let (project, main, main_file) = project(&client, home, "Both");
    tick(&client, &project, "box", &there.folder(), false);
    let asks = start_on(&client, home, &main, "Asks", "ask-first colors", "box");
    assert_eq!(asks["ok"], true, "{asks}");
    let mut question = Value::Null;
    wait("its question at home", || {
        question = thread(&client, &project, "Asks")["question"].clone();
        !question.is_null()
    });
    assert_eq!(question["text"], "Which color?");
    assert_eq!(question["options"], json!(["Red", "Blue"]));
    let asks = thread(&client, &project, "Asks")["session"]
        .as_str()
        .unwrap()
        .to_string();
    let answered = ask(
        &client,
        json!({"type": "project_answer", "id": "a1", "project": project, "thread": asks,
            "dialog": question["dialog"], "value": "Red"}),
    );
    assert_eq!(answered["type"], "project_answered", "{answered}");
    let all = reports(&home.scratch, &main_file, 1);
    assert!(all.iter().any(|one| one.3.contains("Chose Red")), "{all:?}");

    // Stopped from home: a person's stop, told.
    start_on(&client, home, &main, "Long", "hold-run long", "box");
    let mut long = Value::Null;
    wait("it works", || {
        long = thread(&client, &project, "Long");
        long["run"]["state"] == "busy"
    });
    let long_session = long["session"].as_str().unwrap().to_string();
    let stopped = ask(
        &client,
        json!({"type": "project_thread", "id": "s1", "project": project,
            "thread": long_session, "do": "stop"}),
    );
    assert_eq!(stopped["type"], "project_thread_done", "{stopped}");
    let all = reports(&home.scratch, &main_file, 2);
    assert!(
        all.iter()
            .any(|one| one.3 == "Thread \"Long\" reported:\nA person stopped this thread."),
        "{all:?}"
    );
    // Stopped by a person there.
    let box_client = there.client();
    attach(&box_client, &long_session);
    let sent = tool(
        &client,
        &home.scratch,
        &main,
        "project_message_thread",
        json!({"to": "Long", "message": "hold-run again"}),
    );
    assert_eq!(sent["ok"], true, "{sent}");
    wait("it works again", || {
        thread(&client, &project, "Long")["run"]["state"] == "busy"
    });
    box_client
        .send(&relay::request(
            &long_session,
            "ab",
            json!({"type": "abort"}),
        ))
        .unwrap();
    let all = reports(&home.scratch, &main_file, 3);
    assert_eq!(reports_of(&all, "Long"), 2, "{all:?}");
    // What a person writes there reaches the orchestrator.
    box_client
        .send(&relay::request(
            &long_session,
            "p",
            json!({"type": "prompt", "message": "also tidy the docs"}),
        ))
        .unwrap();
    let all = reports(&home.scratch, &main_file, 4);
    let heard: Vec<_> = all
        .iter()
        .filter(|one| one.0 == "heard" && one.3.contains("also tidy the docs"))
        .collect();
    assert_eq!(heard.len(), 1, "{all:?}");
    assert!(
        all.iter()
            .any(|one| one.3 == "Thread \"Long\" reported:\nDone: also tidy the docs"),
        "{all:?}"
    );
    // Renamed from home, there too.
    let renamed = ask(
        &client,
        json!({"type": "project_thread", "id": "r", "project": project,
            "thread": long_session, "do": "rename", "name": "Longer"}),
    );
    assert_eq!(renamed["type"], "project_thread_done", "{renamed}");
    wait("renamed there", || {
        box_client.send(&json!({"type": "list"})).unwrap();
        next(&box_client, "sessions")["sessions"]
            .as_array()
            .unwrap()
            .iter()
            .any(|entry| entry["id"] == long_session.as_str() && entry["title"] == "Longer")
    });
    std::thread::sleep(Duration::from_millis(1000));
    once_each(&home.scratch, &main_file);
    let all = delivered(&home.scratch, &main_file);
    assert_eq!(reports_of(&all, "Asks"), 1, "{all:?}");
}

/// `git` with `args` in `cwd`.
fn git(cwd: &Path, args: &[&str]) -> String {
    let output = Command::new("git")
        .args(["-c", "user.name=T", "-c", "user.email=t@t"])
        .args(args)
        .current_dir(cwd)
        .output()
        .unwrap();
    assert!(output.status.success(), "git {args:?}: {output:?}");
    String::from_utf8_lossy(&output.stdout).trim().to_string()
}

#[test]
fn a_worktree_is_made_where_the_thread_runs_and_its_calls_move_into_it() {
    let world = World::new("mg4", 1);
    let (home, there) = (&world.home, &world.boxes[0]);
    let repo = there.dir().join("project/shop");
    std::fs::create_dir_all(&repo).unwrap();
    git(&repo, &["init", "-q", "-b", "main"]);
    std::fs::write(repo.join("a.txt"), "one\n").unwrap();
    git(&repo, &["add", "."]);
    git(&repo, &["commit", "-qm", "one"]);
    let _there = there.run();
    let _home = home.run();
    let client = home.client();
    let (project, main, _) = project(&client, home, "Code");
    tick(&client, &project, "box", &there.folder(), false);
    start_on(&client, home, &main, "Fix", "hold-run fix", "box");
    let session = thread(&client, &project, "Fix")["session"]
        .as_str()
        .unwrap()
        .to_string();
    let box_client = there.client();
    attach(&box_client, &session);
    let made = tool(
        &box_client,
        &there.scratch,
        &session,
        "project_make_worktree",
        json!({"repo": repo, "branch": "threads/fix"}),
    );
    assert_eq!(made["ok"], true, "{made}");
    let folder = there
        .dir()
        .join("home/.gentle-shell-projects/shop/threads-fix")
        .display()
        .to_string();
    let made: Value = serde_json::from_str(made["result"]["text"].as_str().unwrap()).unwrap();
    assert_eq!(
        made["folder"],
        folder.as_str(),
        "made in that machine's home"
    );
    // What it starts from is said there too, at once.
    let commit = git(&repo, &["rev-parse", "HEAD"]);
    assert_eq!(made["commit"], commit.as_str(), "{made}");
    assert_eq!(made["copy"], repo.display().to_string(), "{made}");
    assert_eq!(made["uncommitted"], json!([]), "{made}");
    assert!(
        !home.dir().join("home/.gentle-shell-projects").exists(),
        "nothing made at home"
    );
    wait("the home shows where it works", || {
        thread(&client, &project, "Fix")["folder"] == folder.as_str()
    });
    let checked = call(
        &box_client,
        &there.scratch,
        &session,
        "check",
        json!({"tool": "bash", "input": {"command": "ls"}}),
    );
    assert_eq!(
        checked["result"]["input"]["command"],
        format!("cd -- '{folder}' || exit 1\nls"),
        "{checked}"
    );
    let checked = call(
        &box_client,
        &there.scratch,
        &session,
        "check",
        json!({"tool": "read", "input": {"path": "a.txt"}}),
    );
    assert_eq!(
        checked["result"]["input"]["path"],
        format!("{folder}/a.txt")
    );
    // Its edits go into the worktree, never into the copy somebody has there.
    let edit = |path: Value| {
        call(
            &box_client,
            &there.scratch,
            &session,
            "check",
            json!({"tool": "edit", "input": {"path": path}}),
        )
    };
    let own = edit(json!("a.txt"));
    assert_eq!(own["result"]["input"]["path"], format!("{folder}/a.txt"));
    let theirs = edit(json!(repo.join("a.txt")));
    assert!(theirs["result"]["block"].is_string(), "{theirs}");
    // An orchestrator's tool is refused there too.
    let blocked = call(
        &box_client,
        &there.scratch,
        &session,
        "check",
        json!({"tool": "project_start_thread", "input": {"name": "C", "task": "d"}}),
    );
    assert!(
        blocked["result"]["block"]
            .as_str()
            .unwrap_or_default()
            .starts_with("projects: "),
        "{blocked}"
    );
    // Moved to another folder, its calls go there, not into the worktree.
    std::os::unix::fs::symlink("../emit", repo.join("emit")).unwrap();
    let moved = tool(
        &client,
        &home.scratch,
        &main,
        "project_update_thread",
        json!({"name": "Fix", "folder": repo}),
    );
    assert_eq!(moved["ok"], true, "{moved}");
    let box_client = there.client();
    attach(&box_client, &session);
    let checked = call(
        &box_client,
        &there.scratch,
        &session,
        "check",
        json!({"tool": "bash", "input": {"command": "ls"}}),
    );
    assert_eq!(checked["result"], json!({}), "{checked}");
}

#[test]
fn a_cut_link_loses_nothing_and_tells_nothing_twice() {
    let world = World::new("mg5", 1);
    let (home, there) = (&world.home, &world.boxes[0]);
    let _there = there.run();
    let _home = home.run();
    let client = home.client();
    let (project, main, main_file) = project(&client, home, "Cut");
    tick(&client, &project, "box", &there.folder(), false);
    start_on(&client, home, &main, "Work", "hold-run work", "box");
    start_on(&client, home, &main, "Asks", "ask-first colors", "box");
    wait("one works and one asks", || {
        thread(&client, &project, "Work")["run"]["state"] == "busy"
            && !thread(&client, &project, "Asks")["question"].is_null()
    });
    let work = thread(&client, &project, "Work")["session"]
        .as_str()
        .unwrap()
        .to_string();
    let box_client = there.client();
    attach(&box_client, &work);

    there.cut();
    wait("its rows say the link is down", || {
        !thread(&client, &project, "Work")["offline"].is_null()
    });
    // While it is down the run ends there, and the report waits there.
    box_client
        .send(&relay::request(&work, "s", json!({"type": "settle"})))
        .unwrap();
    let work_file = file_of(&box_client, &work);
    wait("it ended there", || {
        std::fs::read_to_string(&work_file).is_ok_and(|text| text.contains("Settled"))
    });
    std::thread::sleep(Duration::from_millis(500));
    assert_eq!(reports_of(&delivered(&home.scratch, &main_file), "Work"), 0);
    // A call made now waits for the link.
    let mended = std::thread::spawn({
        let dir = there.dir().to_path_buf();
        move || {
            std::thread::sleep(Duration::from_millis(1500));
            let _ = std::fs::remove_file(dir.join("ssh.block"));
        }
    });
    let asked = Instant::now();
    let noted = tool(
        &box_client,
        &there.scratch,
        &work,
        "project_note",
        json!({"line": "During the cut"}),
    );
    assert_eq!(noted["ok"], true, "{noted}");
    assert!(asked.elapsed() >= Duration::from_millis(1400), "it waited");
    mended.join().unwrap();
    let all = reports(&home.scratch, &main_file, 1);
    assert!(
        all.iter()
            .any(|one| one.3 == "Thread \"Work\" reported:\nSettled"),
        "{all:?}"
    );
    assert_eq!(thread(&client, &project, "Work")["line"], "During the cut");
    connected(&client, &project);
    assert!(thread(&client, &project, "Work")["offline"].is_null());

    // Cut while it asks: the question stays, and is answered once back.
    there.cut();
    std::thread::sleep(Duration::from_millis(500));
    there.mend();
    let mut question = Value::Null;
    connected(&client, &project);
    wait("the question again at home", || {
        question = thread(&client, &project, "Asks")["question"].clone();
        !question.is_null()
    });
    let asks = thread(&client, &project, "Asks")["session"]
        .as_str()
        .unwrap()
        .to_string();
    let answered = ask(
        &client,
        json!({"type": "project_answer", "id": "a1", "project": project, "thread": asks,
            "dialog": question["dialog"], "value": "Blue"}),
    );
    assert_eq!(answered["type"], "project_answered", "{answered}");
    let all = reports(&home.scratch, &main_file, 2);
    assert!(
        all.iter().any(|one| one.3.contains("Chose Blue")),
        "{all:?}"
    );

    // Cut while a report is on its way: it arrives once, in order.
    let sent = tool(
        &client,
        &home.scratch,
        &main,
        "project_message_thread",
        json!({"to": "Work", "message": "quick one"}),
    );
    assert_eq!(sent["ok"], true, "{sent}");
    there.cut();
    std::thread::sleep(Duration::from_millis(800));
    there.mend();
    let all = reports(&home.scratch, &main_file, 3);
    std::thread::sleep(Duration::from_millis(1500));
    let all_now = delivered(&home.scratch, &main_file);
    assert_eq!(all_now.len(), all.len(), "nothing more: {all_now:?}");
    assert_eq!(reports_of(&all_now, "Work"), 2, "{all_now:?}");
    assert_eq!(reports_of(&all_now, "Asks"), 1, "{all_now:?}");
    once_each(&home.scratch, &main_file);
    let order: Vec<_> = all_now
        .iter()
        .filter(|one| one.0 == "report")
        .map(|one| one.3.clone())
        .collect();
    assert!(order[0].contains("Settled"), "{order:?}");
    assert!(order[1].contains("Chose Blue"), "{order:?}");
    assert!(order[2].contains("Done: quick one"), "{order:?}");
}

#[test]
fn the_other_machine_killed_and_started_again_goes_on_and_reports_once() {
    let world = World::new("mg6", 1);
    let (home, there) = (&world.home, &world.boxes[0]);
    let server_there = there.run();
    let _home = home.run();
    let client = home.client();
    let (project, main, main_file) = project(&client, home, "Kill");
    tick(&client, &project, "box", &there.folder(), false);
    start_on(&client, home, &main, "Long", "hold-run long", "box");
    wait("it works", || {
        thread(&client, &project, "Long")["run"]["state"] == "busy"
    });
    let session = thread(&client, &project, "Long")["session"]
        .as_str()
        .unwrap()
        .to_string();
    let box_client = there.client();
    let file = file_of(&box_client, &session);
    drop(box_client);
    there.cut();
    server_there.kill();
    let _server_there = there.run();
    there.mend();
    wait("told to go on there", || {
        went_on(&there.scratch, &file) == 1
    });
    let box_client = there.client();
    attach(&box_client, &session);
    box_client
        .send(&relay::request(&session, "s", json!({"type": "settle"})))
        .unwrap();
    let all = reports(&home.scratch, &main_file, 1);
    std::thread::sleep(Duration::from_millis(1500));
    let all_now = delivered(&home.scratch, &main_file);
    assert_eq!(all_now.len(), all.len(), "{all_now:?}");
    assert_eq!(reports_of(&all_now, "Long"), 1, "{all_now:?}");
    assert!(
        !all_now.iter().any(|one| one.3.contains("Failed")),
        "{all_now:?}"
    );
    assert_eq!(went_on(&there.scratch, &file), 1);
    once_each(&home.scratch, &main_file);
}

#[test]
fn the_home_killed_and_started_again_hears_what_happened_once() {
    let world = World::new("mg7", 1);
    let (home, there) = (&world.home, &world.boxes[0]);
    let _there = there.run();
    let server_home = home.run();
    let client = home.client();
    let (project, main, main_file) = project(&client, home, "Home");
    tick(&client, &project, "box", &there.folder(), false);
    start_on(&client, home, &main, "Long", "hold-run long", "box");
    wait("it works", || {
        thread(&client, &project, "Long")["run"]["state"] == "busy"
    });
    let session = thread(&client, &project, "Long")["session"]
        .as_str()
        .unwrap()
        .to_string();
    drop(client);
    server_home.kill();
    // The home is gone: the thread goes on there, and ends.
    let box_client = there.client();
    attach(&box_client, &session);
    box_client
        .send(&relay::request(&session, "s", json!({"type": "settle"})))
        .unwrap();
    std::thread::sleep(Duration::from_millis(800));
    let _server_home = home.run();
    let client = home.client();
    let all = reports(&home.scratch, &main_file, 1);
    assert!(
        all.iter()
            .any(|one| one.3 == "Thread \"Long\" reported:\nSettled"),
        "{all:?}"
    );
    std::thread::sleep(Duration::from_millis(1500));
    let all_now = delivered(&home.scratch, &main_file);
    assert_eq!(reports_of(&all_now, "Long"), 1, "{all_now:?}");
    once_each(&home.scratch, &main_file);
    assert_eq!(thread(&client, &project, "Long")["run"]["state"], "idle");
}

#[test]
fn two_machines_at_once_and_a_thread_moved_between_them() {
    let world = World::new("mg8", 2);
    let home = &world.home;
    let (one, two) = (&world.boxes[0], &world.boxes[1]);
    let _one = one.run();
    let _two = two.run();
    let _home = home.run();
    let client = home.client();
    let (project, main, main_file) = project(&client, home, "Two");
    tick(&client, &project, "box", &one.folder(), false);
    tick(&client, &project, "box2", &two.folder(), false);
    let first = start_on(&client, home, &main, "One", "quick one", "box");
    let second = start_on(&client, home, &main, "Two", "quick two", "box2");
    assert_eq!(
        (first["ok"].clone(), second["ok"].clone()),
        (json!(true), json!(true))
    );
    let all = reports(&home.scratch, &main_file, 2);
    assert!(
        all.iter()
            .any(|one| one.3 == "Thread \"One\" reported:\nDone: quick one")
    );
    assert!(
        all.iter()
            .any(|one| one.3 == "Thread \"Two\" reported:\nDone: quick two")
    );
    assert_eq!(
        thread(&client, &project, "One")["machine"],
        ssh_id("box").as_str()
    );
    assert_eq!(
        thread(&client, &project, "Two")["machine"],
        ssh_id("box2").as_str()
    );
    let machines = view(&client, &project)["machines"].clone();
    assert_eq!(machines.as_array().unwrap().len(), 2, "{machines}");
    // Moved from one machine to the other, it runs there next.
    let moved = tool(
        &client,
        &home.scratch,
        &main,
        "project_update_thread",
        json!({"name": "One", "machine": "box2"}),
    );
    assert_eq!(moved["ok"], true, "{moved}");
    assert_eq!(
        thread(&client, &project, "One")["machine"],
        ssh_id("box2").as_str()
    );
    let sent = tool(
        &client,
        &home.scratch,
        &main,
        "project_message_thread",
        json!({"to": "One", "message": "quick moved"}),
    );
    assert_eq!(sent["ok"], true, "{sent}");
    let all = reports(&home.scratch, &main_file, 3);
    assert!(
        all.iter()
            .any(|one| one.3 == "Thread \"One\" reported:\nDone: quick moved"),
        "{all:?}"
    );
    let raw = std::fs::read_to_string(two.dir().join("project.log.raw")).unwrap_or_default();
    assert!(raw.contains("quick moved"), "it ran on the second machine");
    once_each(&home.scratch, &main_file);
}

/// A thread on another machine asks with `project_ask`: saved at home,
/// answered from home, and the answer reaches it there; it started in its
/// orchestrator's permission mode.
#[test]
fn a_thread_there_asks_is_answered_from_home_and_starts_in_the_projects_mode() {
    let world = World::new("mg9", 1);
    let (home, there) = (&world.home, &world.boxes[0]);
    let _there = there.run();
    let _home = home.run();
    let client = home.client();
    let (project, main, main_file) = project(&client, home, "Asks");
    let widget = json!({"event": "permission_mode_changed", "data": {"mode": "auto"}});
    let told = json!({"type": "extension_ui_request", "id": "w", "method": "setWidget",
        "widgetKey": "gentle-desktop-rpc", "widgetLines": [widget.to_string()]});
    std::fs::write(home.dir().join("project/emit"), format!("{told}\n")).unwrap();
    client
        .send(&relay::request(&main, "e", json!({"type": "emit"})))
        .unwrap();
    std::thread::sleep(Duration::from_millis(300));
    tick(&client, &project, "box", &there.folder(), false);
    let started = start_on(&client, home, &main, "Far", "hold-run far", "box");
    assert_eq!(started["ok"], true, "{started}");
    let session = thread(&client, &project, "Far")["session"]
        .as_str()
        .unwrap()
        .to_string();
    let box_client = there.client();
    let file = file_of(&box_client, &session);
    wait("told the project's mode there", || {
        log(&there.scratch, false)
            .iter()
            .any(|line| *line == format!("mode {file} auto"))
    });
    attach(&box_client, &session);
    let asked = tool(
        &box_client,
        &there.scratch,
        &session,
        "project_ask",
        json!({"question": "Which box?", "choices": ["This", "That"]}),
    );
    assert_eq!(asked["ok"], true, "{asked}");
    let said: Value = serde_json::from_str(asked["result"]["text"].as_str().unwrap()).unwrap();
    let id = said["request"].as_str().unwrap().to_string();
    let question = thread(&client, &project, "Far")["question"].clone();
    assert_eq!(question["dialog"], id.as_str(), "{question}");
    box_client
        .send(&relay::request(&session, "s", json!({"type": "settle"})))
        .unwrap();
    reports(&home.scratch, &main_file, 1);
    let answered = ask(
        &client,
        json!({"type": "project_answer", "id": "a", "project": project, "thread": session,
            "dialog": id, "value": "That"}),
    );
    assert_eq!(answered["type"], "project_answered", "{answered}");
    let all = reports(&home.scratch, &main_file, 2);
    assert!(
        all.iter().any(|one| one.0 == "heard"
            && one
                .3
                .contains("answered its question \"Which box?\" with \"That\"")),
        "{all:?}"
    );
    let raw = raw_deliveries(&there.scratch, &file);
    assert_eq!(
        raw.iter().filter(|one| one["kind"] == "answer").count(),
        1,
        "{raw:?}"
    );
    assert!(thread(&client, &project, "Far")["question"].is_null());
}

/// A thread on another machine runs with the model its home
/// names, the orchestrator's, when that machine has it; when it has no
/// model at all, the thread fails at its start and says why.
#[test]
fn a_thread_there_runs_with_the_model_its_home_names_or_says_there_is_none() {
    let world = World::new("mg10", 1);
    let (home, there) = (&world.home, &world.boxes[0]);
    let _there = there.run();
    let _home = home.run();
    let client = home.client();
    let (project, main, main_file) = project(&client, home, "Model");
    // The orchestrator runs with a model of its provider's.
    let said = json!({"type": "message", "message": {"role": "assistant", "stopReason": "stop",
        "provider": "acme", "model": "brain-1", "content": [{"type": "text", "text": "Hi"}]}});
    std::fs::OpenOptions::new()
        .append(true)
        .open(&main_file)
        .and_then(|mut file| {
            use std::io::Write as _;
            writeln!(file, "{said}")?;
            let effort = json!({"type": "thinking_level_change", "thinkingLevel": "high"});
            writeln!(file, "{effort}")
        })
        .unwrap();
    tick(&client, &project, "box", &there.folder(), false);
    let started = start_on(&client, home, &main, "Far", "hold-run far", "box");
    assert_eq!(started["ok"], true, "{started}");
    let session = thread(&client, &project, "Far")["session"]
        .as_str()
        .unwrap()
        .to_string();
    let box_client = there.client();
    let file = file_of(&box_client, &session);
    wait("the home's model named there", || {
        log(&there.scratch, false)
            .iter()
            .any(|line| *line == format!("set_model {file} acme/brain-1"))
    });
    wait("and its effort", || {
        log(&there.scratch, false)
            .iter()
            .any(|line| *line == format!("set_effort {file} high"))
    });
    // A machine with no model at all: the thread says so.
    std::fs::write(there.dir().join("project/no-models"), "").unwrap();
    let started = start_on(&client, home, &main, "Bare", "hold-run bare", "box");
    assert_eq!(started["ok"], true, "{started}");
    let all = reports(&home.scratch, &main_file, 1);
    assert!(
        all.iter().any(|one| one.3
            == "Thread \"Bare\" reported:\nFailed: start. box has no model to run it with: sign in to a provider there, or give the thread a model that machine has."),
        "{all:?}"
    );
}

/// How many of `all` are a thread's words to the orchestrator that hold
/// `words`.
fn heard_of(all: &[(String, String, String, String)], words: &str) -> usize {
    all.iter()
        .filter(|one| one.0 == "heard" && one.3.contains(words))
        .count()
}

/// A thread's call that the home still decides when the link drops and comes
/// back is sent again; it takes effect once and is answered. The home's
/// orchestrator changes its model slowly as it starts, so what the thread
/// writes to it waits there meanwhile.
#[test]
fn a_slow_call_while_the_link_drops_and_returns_takes_effect_once_and_is_answered() {
    let world = World::new("mg11", 1);
    let (home, there) = (&world.home, &world.boxes[0]);
    let slow = super::projects::PROJECT_AGENT.replace(
        "( sleep 0.4",
        "( [ \"$model\" = acme/slow ] && sleep 9; sleep 0.4",
    );
    assert_ne!(slow, super::projects::PROJECT_AGENT);
    std::fs::write(home.dir().join("project-agent"), slow).unwrap();
    let _there = there.run();
    let server_home = home.run();
    let client = home.client();
    let (project, main, main_file) = project(&client, home, "Slow");
    tick(&client, &project, "box", &there.folder(), false);
    start_on(&client, home, &main, "Far", "hold-run far", "box");
    wait("it works", || {
        thread(&client, &project, "Far")["run"]["state"] == "busy"
    });
    let session = thread(&client, &project, "Far")["session"]
        .as_str()
        .unwrap()
        .to_string();
    drop(client);
    server_home.kill();
    // The orchestrator is given a model it takes 9 s to change to.
    let file = home.dir().join(format!("state/projects/{project}.json"));
    let mut saved: Value = serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
    saved["orchestrator"]["model"] = json!("acme/slow");
    saved["orchestrator"]["modelDue"] = json!(true);
    std::fs::write(&file, saved.to_string()).unwrap();
    let _server_home = home.run();
    let client = home.client();
    connected(&client, &project);
    attach(&client, &main);
    wait("the orchestrator changes its model", || {
        log(&home.scratch, false)
            .iter()
            .any(|line| *line == format!("set_model {main_file} acme/slow"))
    });
    std::thread::scope(|scope| {
        let written = scope.spawn(|| {
            let box_client = there.client();
            attach(&box_client, &session);
            tool(
                &box_client,
                &there.scratch,
                &session,
                "project_message_thread",
                json!({"to": "main", "message": "only once"}),
            )
        });
        std::thread::sleep(Duration::from_millis(700));
        there.cut();
        wait("its rows say the link is down", || {
            !thread(&client, &project, "Far")["offline"].is_null()
        });
        there.mend();
        connected(&client, &project);
        let written = written.join().unwrap();
        assert_eq!(written["ok"], true, "{written}");
        assert_eq!(written["result"]["text"], "Sent to the orchestrator.");
    });
    wait("the orchestrator heard it", || {
        heard_of(&delivered(&home.scratch, &main_file), "only once") >= 1
    });
    std::thread::sleep(Duration::from_millis(2000));
    let all = delivered(&home.scratch, &main_file);
    assert_eq!(heard_of(&all, "only once"), 1, "{all:?}");
    once_each(&home.scratch, &main_file);
}

/// The other machine lost the file of its guests while the home kept what it
/// took of its journal: it numbers on from there, so what the thread says
/// next reaches the home.
#[test]
fn a_machine_that_lost_its_saved_guests_is_heard_again() {
    let world = World::new("mg12", 1);
    let (home, there) = (&world.home, &world.boxes[0]);
    let server_there = there.run();
    let _home = home.run();
    let client = home.client();
    let (project, main, main_file) = project(&client, home, "Lost");
    tick(&client, &project, "box", &there.folder(), false);
    start_on(&client, home, &main, "Far", "quick one", "box");
    reports(&home.scratch, &main_file, 1);
    let sent = tool(
        &client,
        &home.scratch,
        &main,
        "project_message_thread",
        json!({"to": "Far", "message": "quick two"}),
    );
    assert_eq!(sent["ok"], true, "{sent}");
    reports(&home.scratch, &main_file, 2);
    std::thread::sleep(Duration::from_millis(500));
    there.cut();
    server_there.kill();
    let saved = there.dir().join("state/project-guests");
    for entry in std::fs::read_dir(&saved).unwrap().flatten() {
        std::fs::remove_file(entry.path()).unwrap();
    }
    let _server_there = there.run();
    there.mend();
    connected(&client, &project);
    let sent = tool(
        &client,
        &home.scratch,
        &main,
        "project_message_thread",
        json!({"to": "Far", "message": "quick again"}),
    );
    assert_eq!(sent["ok"], true, "{sent}");
    let all = reports(&home.scratch, &main_file, 3);
    assert!(
        all.iter()
            .any(|one| one.3 == "Thread \"Far\" reported:\nDone: quick again"),
        "{all:?}"
    );
    once_each(&home.scratch, &main_file);
}

/// A thread's model changed while its machine can't be reached is taken
/// there once the link is back, before what is sent next, and only once.
#[test]
fn a_model_set_while_the_machine_is_away_is_taken_once_when_it_is_back() {
    let world = World::new("mg13", 1);
    let (home, there) = (&world.home, &world.boxes[0]);
    let _there = there.run();
    let _home = home.run();
    let client = home.client();
    let (project, main, main_file) = project(&client, home, "Model");
    tick(&client, &project, "box", &there.folder(), false);
    start_on(&client, home, &main, "Far", "quick far", "box");
    reports(&home.scratch, &main_file, 1);
    let session = thread(&client, &project, "Far")["session"]
        .as_str()
        .unwrap()
        .to_string();
    let file = file_of(&there.client(), &session);
    let set_lines = || {
        log(&there.scratch, false)
            .iter()
            .filter(|line| **line == format!("set_model {file} acme/brain-2"))
            .count()
    };
    there.cut();
    wait("its rows say the link is down", || {
        !thread(&client, &project, "Far")["offline"].is_null()
    });
    let updated = tool(
        &client,
        &home.scratch,
        &main,
        "project_update_thread",
        json!({"name": "Far", "model": "acme/brain-2"}),
    );
    assert_eq!(updated["ok"], true, "{updated}");
    there.mend();
    connected(&client, &project);
    wait("the model taken there", || set_lines() == 1);
    let message = |words: &str, count: usize| {
        let sent = tool(
            &client,
            &home.scratch,
            &main,
            "project_message_thread",
            json!({"to": "Far", "message": words}),
        );
        assert_eq!(sent["ok"], true, "{sent}");
        reports(&home.scratch, &main_file, count);
    };
    message("quick after", 2);
    let lines = log(&there.scratch, false);
    let set_at = lines
        .iter()
        .position(|line| *line == format!("set_model {file} acme/brain-2"))
        .unwrap();
    let delivered_at = lines
        .iter()
        .rposition(|line| line.starts_with(&format!("deliver {file} task ")))
        .unwrap();
    assert!(set_at < delivered_at, "before what came next: {lines:?}");
    // Once: a link that drops and comes back doesn't give it again.
    there.cut();
    wait("its rows say the link is down", || {
        !thread(&client, &project, "Far")["offline"].is_null()
    });
    there.mend();
    connected(&client, &project);
    message("quick later", 3);
    assert_eq!(set_lines(), 1);
    once_each(&home.scratch, &main_file);
}

/// A home whose orchestrator changes its model for 9 s as it starts, so
/// what a thread there writes to it waits at home meanwhile, with thread
/// "Far" at work on `box`: its server, client, project, orchestrator and its
/// file, and the thread.
struct SlowHome {
    server: Running,
    client: Connection,
    project: String,
    main: String,
    main_file: String,
    session: String,
}

fn slow_home(world: &World) -> SlowHome {
    let (home, there) = (&world.home, &world.boxes[0]);
    let slow = super::projects::PROJECT_AGENT.replace(
        "( sleep 0.4",
        "( [ \"$model\" = acme/slow ] && sleep 9; sleep 0.4",
    );
    std::fs::write(home.dir().join("project-agent"), slow).unwrap();
    let server = home.run();
    let client = home.client();
    let (project, main, main_file) = project(&client, home, "Slow");
    tick(&client, &project, "box", &there.folder(), false);
    start_on(&client, home, &main, "Far", "hold-run far", "box");
    wait("it works", || {
        thread(&client, &project, "Far")["run"]["state"] == "busy"
    });
    let session = thread(&client, &project, "Far")["session"]
        .as_str()
        .unwrap()
        .to_string();
    drop(client);
    server.kill();
    set_main_model(home, &project, json!("acme/slow"));
    let server = home.run();
    let client = home.client();
    connected(&client, &project);
    attach(&client, &main);
    wait("the orchestrator changes its model", || {
        log(&home.scratch, false)
            .iter()
            .any(|line| *line == format!("set_model {main_file} acme/slow"))
    });
    SlowHome {
        server,
        client,
        project,
        main,
        main_file,
        session,
    }
}

/// The saved project `project` of `home`, whose server is stopped.
fn saved_project(home: &Machine, project: &str) -> PathBuf {
    home.dir().join(format!("state/projects/{project}.json"))
}

/// Names `model` for the orchestrator of `project`, to take as it starts.
fn set_main_model(home: &Machine, project: &str, model: Value) {
    let file = saved_project(home, project);
    let mut saved: Value = serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
    saved["orchestrator"]["modelDue"] = json!(!model.is_null());
    saved["orchestrator"]["model"] = model;
    std::fs::write(&file, saved.to_string()).unwrap();
}

/// Sends call `op` of the attached `session` of `machine` as its agent
/// does: the id whose answer [`answer_to`] waits for.
fn send_call(
    client: &Connection,
    machine: &Machine,
    session: &str,
    op: &str,
    args: Value,
) -> String {
    let id = format!("s-{}", std::process::id());
    let placeholder = json!({"v": 1, "op": op, "args": args}).to_string();
    let request = json!({"type": "extension_ui_request", "id": id, "method": "input",
        "title": "gentle-projects:call", "placeholder": placeholder});
    std::fs::write(machine.dir().join("project/emit"), format!("{request}\n")).unwrap();
    client
        .send(&relay::request(session, &id, json!({"type": "emit"})))
        .unwrap();
    id
}

/// The answer to call `id`, within `limit`.
fn answer_to(machine: &Machine, id: &str, limit: Duration) -> Value {
    let deadline = Instant::now() + limit;
    loop {
        let found = log(&machine.scratch, true).into_iter().find_map(|line| {
            let record: Value = serde_json::from_str(line.split_once(' ')?.1).ok()?;
            (record["id"] == id).then_some(record)
        });
        if let Some(record) = found {
            return serde_json::from_str(record["value"].as_str().unwrap()).unwrap();
        }
        assert!(Instant::now() < deadline, "no answer to {id}");
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// The home killed while it decides a thread's call, after the call's effect
/// was saved, and started again: the call takes effect once, and its agent
/// reads that it may have.
#[test]
fn a_home_killed_while_it_decides_a_call_decides_it_once_and_says_so() {
    let world = World::new("mg14", 1);
    let (home, there) = (&world.home, &world.boxes[0]);
    let _there = there.run();
    let slow = slow_home(&world);
    let box_client = there.client();
    attach(&box_client, &slow.session);
    let id = send_call(
        &box_client,
        there,
        &slow.session,
        "tool",
        json!({"tool": "project_message_thread",
            "input": {"to": "main", "message": "only once"}, "call": "x"}),
    );
    let saved = saved_project(home, &slow.project);
    wait("its effect saved", || {
        std::fs::read_to_string(&saved).is_ok_and(|text| text.contains("only once"))
    });
    drop(slow.client);
    slow.server.kill();
    set_main_model(home, &slow.project, Value::Null);
    let _server = home.run();
    let client = home.client();
    attach(&client, &slow.main);
    let answer = answer_to(there, &id, Duration::from_secs(30));
    assert_eq!(answer["ok"], false, "{answer}");
    assert_eq!(
        answer["error"],
        "projects: the home's server restarted while it handled this call, so it may have taken effect. Check before you ask again."
    );
    wait("the orchestrator heard it", || {
        heard_of(&delivered(&home.scratch, &slow.main_file), "only once") >= 1
    });
    std::thread::sleep(Duration::from_millis(2000));
    let all = delivered(&home.scratch, &slow.main_file);
    assert_eq!(heard_of(&all, "only once"), 1, "{all:?}");
    once_each(&home.scratch, &slow.main_file);
}

/// A call the home was sent when its link dropped waits for a link as any
/// call does, and then fails with words its agent reads.
#[test]
fn a_call_sent_before_the_link_dropped_waits_for_a_link_as_any_call() {
    let world = World::new("mg15", 1);
    let (home, there) = (&world.home, &world.boxes[0]);
    let _there = there.run();
    let SlowHome {
        server: _home,
        project,
        session,
        ..
    } = slow_home(&world);
    let box_client = there.client();
    attach(&box_client, &session);
    let id = send_call(
        &box_client,
        there,
        &session,
        "tool",
        json!({"tool": "project_message_thread",
            "input": {"to": "main", "message": "before the drop"}, "call": "x"}),
    );
    let saved = saved_project(home, &project);
    wait("the home has it", || {
        std::fs::read_to_string(&saved).is_ok_and(|text| text.contains("before the drop"))
    });
    there.cut();
    let cut = Instant::now();
    let answer = answer_to(there, &id, Duration::from_secs(45));
    assert_eq!(
        answer["error"],
        "projects: this thread's project lives on another machine, which was asked but can't be reached now, so this call may have taken effect. Go on with your work, and check before you ask again.",
        "{answer}"
    );
    assert!(
        cut.elapsed() < Duration::from_secs(35),
        "{:?}",
        cut.elapsed()
    );
}

/// A stop given while the thread's machine can't be reached stops its run
/// once the link is back; one whose run ended meanwhile stops no other.
#[test]
fn a_stop_given_while_the_machine_is_away_stops_that_run_once_it_is_back() {
    let world = World::new("mg16", 1);
    let (home, there) = (&world.home, &world.boxes[0]);
    let _there = there.run();
    let _home = home.run();
    let client = home.client();
    let (project, main, main_file) = project(&client, home, "Stop");
    tick(&client, &project, "box", &there.folder(), false);
    start_on(&client, home, &main, "Long", "hold-run long", "box");
    wait("it works", || {
        thread(&client, &project, "Long")["run"]["state"] == "busy"
    });
    let session = thread(&client, &project, "Long")["session"]
        .as_str()
        .unwrap()
        .to_string();
    let box_client = there.client();
    attach(&box_client, &session);
    let file = file_of(&box_client, &session);
    let aborts = || {
        log(&there.scratch, false)
            .iter()
            .filter(|line| **line == format!("abort {file}"))
            .count()
    };
    let stop = |id: &str| {
        let stopped = ask(
            &client,
            json!({"type": "project_thread", "id": id, "project": project,
                "thread": session, "do": "stop"}),
        );
        assert_eq!(stopped["type"], "project_thread_done", "{stopped}");
    };
    let away = || {
        there.cut();
        wait("its rows say the link is down", || {
            !thread(&client, &project, "Long")["offline"].is_null()
        });
    };
    away();
    stop("s1");
    there.mend();
    connected(&client, &project);
    let all = reports(&home.scratch, &main_file, 1);
    assert!(
        all.iter()
            .any(|one| one.3 == "Thread \"Long\" reported:\nA person stopped this thread."),
        "{all:?}"
    );
    assert_eq!(aborts(), 1);

    let sent = tool(
        &client,
        &home.scratch,
        &main,
        "project_message_thread",
        json!({"to": "Long", "message": "hold-run two"}),
    );
    assert_eq!(sent["ok"], true, "{sent}");
    wait("it works again", || {
        thread(&client, &project, "Long")["run"]["state"] == "busy"
    });
    away();
    stop("s2");
    // Meanwhile that run ends there, and a person there begins another.
    box_client
        .send(&relay::request(&session, "e", json!({"type": "settle"})))
        .unwrap();
    box_client
        .send(&relay::request(
            &session,
            "p",
            json!({"type": "prompt", "message": "hold-run three"}),
        ))
        .unwrap();
    wait("the other run began there", || {
        log(&there.scratch, false)
            .iter()
            .any(|line| *line == format!("prompt {file} hold-run three"))
    });
    there.mend();
    connected(&client, &project);
    reports(&home.scratch, &main_file, 2);
    wait("the other run shows at home", || {
        thread(&client, &project, "Long")["run"]["state"] == "busy"
    });
    std::thread::sleep(Duration::from_millis(1500));
    assert_eq!(aborts(), 1, "the other run goes on");
    assert_eq!(thread(&client, &project, "Long")["run"]["state"], "busy");
}

/// The guests saved on `machine`, as text.
fn guests_saved(machine: &Machine) -> String {
    std::fs::read_dir(machine.dir().join("state/project-guests"))
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|entry| std::fs::read_to_string(entry.path()).ok())
        .collect()
}

/// A stop given while a machine can't be reached holds though the news that
/// the run began comes only after it, with the link.
#[test]
fn a_stop_holds_when_the_run_s_beginning_is_heard_of_after_it() {
    let world = World::new("mg19", 1);
    let (home, there) = (&world.home, &world.boxes[0]);
    let _there = there.run();
    let _home = home.run();
    let client = home.client();
    let (project, main, main_file) = project(&client, home, "Late");
    tick(&client, &project, "box", &there.folder(), false);
    start_on(&client, home, &main, "Late", "quick first", "box");
    reports(&home.scratch, &main_file, 1);
    let session = (thread(&client, &project, "Late")["session"]
        .as_str()
        .unwrap())
    .to_string();
    let box_client = there.client();
    attach(&box_client, &session);
    let file = file_of(&box_client, &session);
    let sent = tool(
        &client,
        &home.scratch,
        &main,
        "project_message_thread",
        json!({"to": "Late", "message": "slower-boot second"}),
    );
    assert_eq!(sent["ok"], true, "{sent}");
    wait("it was given there", || {
        (log(&there.scratch, false).iter())
            .filter(|line| line.starts_with(&format!("deliver {file} ")))
            .count()
            == 2
    });
    there.cut();
    wait("its rows say the link is down", || {
        !thread(&client, &project, "Late")["offline"].is_null()
    });
    let stopped = ask(
        &client,
        json!({"type": "project_thread", "id": "s1", "project": project,
            "thread": session, "do": "stop"}),
    );
    assert_eq!(stopped["type"], "project_thread_done", "{stopped}");
    // Its run begins 3 s after it was given.
    std::thread::sleep(Duration::from_secs(4));
    there.mend();
    wait("it was stopped there", || {
        log(&there.scratch, false).contains(&format!("abort {file}"))
    });
    reports(&home.scratch, &main_file, 2);
}

/// A stop given, and a thread moved away, while a machine can't be reached
/// reach it though the home's server was killed meanwhile.
#[test]
fn what_waits_for_a_machine_outlives_the_home_s_server() {
    let world = World::new("mg18", 2);
    let home = &world.home;
    let (one, two) = (&world.boxes[0], &world.boxes[1]);
    let _one = one.run();
    let _two = two.run();
    let running = home.run();
    let client = home.client();
    let (project, main, main_file) = project(&client, home, "Waits");
    tick(&client, &project, "box", &one.folder(), false);
    tick(&client, &project, "box2", &two.folder(), false);
    start_on(&client, home, &main, "One", "quick one", "box");
    reports(&home.scratch, &main_file, 1);
    start_on(&client, home, &main, "Long", "hold-run long", "box");
    wait("it works", || {
        thread(&client, &project, "Long")["run"]["state"] == "busy"
    });
    let of =
        |name: &str| (thread(&client, &project, name)["session"].as_str().unwrap()).to_string();
    let (moved, stopped) = (of("One"), of("Long"));
    let box_client = one.client();
    attach(&box_client, &stopped);
    let file = file_of(&box_client, &stopped);
    one.cut();
    wait("its rows say the link is down", || {
        !thread(&client, &project, "Long")["offline"].is_null()
    });
    let stop = ask(
        &client,
        json!({"type": "project_thread", "id": "s1", "project": project,
            "thread": stopped, "do": "stop"}),
    );
    assert_eq!(stop["type"], "project_thread_done", "{stop}");
    let went = tool(
        &client,
        &home.scratch,
        &main,
        "project_update_thread",
        json!({"name": "One", "machine": "box2"}),
    );
    assert_eq!(went["ok"], true, "{went}");
    drop(running);
    one.mend();
    let _again = home.run();
    wait("the run was stopped there", || {
        log(&one.scratch, false).contains(&format!("abort {file}"))
    });
    wait("the other ended there", || {
        !guests_saved(one).contains(&moved)
    });
}

/// A thread moved away from a machine that can't be reached ends there once
/// it can.
#[test]
fn a_thread_moved_away_from_a_machine_away_ends_there_once_it_is_back() {
    let world = World::new("mg17", 2);
    let home = &world.home;
    let (one, two) = (&world.boxes[0], &world.boxes[1]);
    let _one = one.run();
    let _two = two.run();
    let _home = home.run();
    let client = home.client();
    let (project, main, main_file) = project(&client, home, "Away");
    tick(&client, &project, "box", &one.folder(), false);
    tick(&client, &project, "box2", &two.folder(), false);
    start_on(&client, home, &main, "One", "quick one", "box");
    reports(&home.scratch, &main_file, 1);
    let session = thread(&client, &project, "One")["session"]
        .as_str()
        .unwrap()
        .to_string();
    assert!(guests_saved(one).contains(&session));
    one.cut();
    wait("its rows say the link is down", || {
        !thread(&client, &project, "One")["offline"].is_null()
    });
    let moved = tool(
        &client,
        &home.scratch,
        &main,
        "project_update_thread",
        json!({"name": "One", "machine": "box2"}),
    );
    assert_eq!(moved["ok"], true, "{moved}");
    one.mend();
    wait("it ended on the first machine", || {
        !guests_saved(one).contains(&session)
    });
}
