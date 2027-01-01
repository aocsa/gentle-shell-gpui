# Projects: how it works

A project is one long conversation with an **orchestrator**, which hands work to **threads**: agent sessions of their own that run at the same time. The plan, the slices and the A/B cases are in [`projects-plan.html`](projects-plan.html). This page is the contract between the parts.

The rules and the wording agents get are ported from [pi-roam-projects](https://github.com/benvinegar/pi-roam-projects) 0.9.1 (`2cbbdaa`, MIT, Ben Vinegar).

## Parts

| Part | Where | Owns |
| --- | --- | --- |
| Rules | `crates/core/src/projects/` | Record, limits, groups, prompt, news, report texts. No IO, no clock |
| Engine | `crates/server/src/projects/` | Saved projects, sessions of their agents, deliveries, worktrees, pull requests |
| Agent side | `crates/pi-rpc/src/extensions/projects.mjs` | A Pi extension that passes calls to the engine and puts its answers where Pi wants them. It decides nothing |
| App | `crates/app/src/features/projects/` | Sidebar section, panel, and what was seen on this computer |

Only the engine changes a project. Everyone else asks it.

## Saved state

One file per project, `<state>/projects/<id>.json`, written atomically and readable by the owner only (`saved::write_private`). It has a `version` (1), the rules' record, and what the engine needs to go on after a restart:

- the orchestrator and each thread: session id, session file, folder, machine, name, whether it is put away, its run state, when it last did something;
- for each of them, what it was last told of the project (`told`);
- **deliveries** not yet confirmed.

A file that can't be read is kept and reported, never overwritten.

## Sessions

The engine starts a project's sessions itself with the extension and `GENTLE_PROJECT=1` in their environment. A session that belongs to a project gets both again whenever it is started anew: after a restart, a wake-up or a profile change. Apart from that it is an ordinary served session: clients attach to it, write in it, and answer its questions with the messages that exist already.

## Agent ↔ engine

**Agent to engine.** The extension calls `ctx.ui.input("gentle-projects:call", <JSON>)`. Pi sends that as an `extension_ui_request` on the agent's stdout. `pi-rpc` keeps requests with that title away from attached clients; the server answers them. Who is asking is known from the session, never from the JSON.

Request: `{"v":1,"op":"…","args":{…}}`. Answer, as the dialog's `value`: `{"ok":true,"result":{…}}` or `{"ok":false,"error":"…"}`. `error` is the text the agent reads.

| `op` | When | `args` | `result` |
| --- | --- | --- | --- |
| `hello` | `session_start` | `{}` | `{role:"orchestrator"\|"thread", tools:[names], off:[patterns of tools to switch off]}` |
| `begin` | `before_agent_start` | `{fresh}`: no section is in the conversation's head since a compaction or a new branch | `{section, news?}`: the frozen text to add to the system prompt |
| `news` | before the person's message is added, and on each `tool_result` | `{at:"message"\|"tool"}` | `{text?}`: absent when nothing changed |
| `check` | `tool_call` | `{tool, input}` | `{block?: reason, input?}`: `input` has the arguments to change, such as a command put into the thread's worktree |
| `ran` | `tool_result` of `bash`, threads only | `{command, output}` | `{}` |
| `tool` | a project tool is called | `{tool, input, call}` | `{text}` |
| `delivered` | a delivery is in the conversation | `{id}` | `{}` |

`begin` returns the same bytes every time until the section must be written anew. News already given is not given again. `news` is confirmed by the next call of any kind, so a call lost to a crash is repeated.

**Engine to agent.** The engine sends the prompt `/gentle-projects:deliver <JSON>` with `{id, kind, from, session?, text, outcome?, when:"steer"|"followUp", turn}`; `session` is the sender's, so that its line in the chat finds its thread after a rename. Pi runs an extension's command at once, also while the agent works. The extension adds it with `pi.sendMessage`, `customType: "gentle-projects"`, `details: {id, kind, from, session, outcome}` and `triggerTurn: turn`, and then calls `delivered`.

| `kind` | To | What |
| --- | --- | --- |
| `task` | thread | What the orchestrator gives it: at its start, or later |
| `heard` | orchestrator | What came into a thread without the orchestrator asking, in quotes |
| `report` | orchestrator | A thread's answer. `outcome`: `answered`, `failed` or `stopped` |
| `pull` | thread | News of its pull request |

**Once.** A delivery is saved before it is sent and dropped once `delivered` arrives. After a restart the engine looks for the id in the session file (`details.id`) before it sends again. Order within one target is kept: one with `turn: false` waits for those before it, and those after it wait until it is in the conversation.

## Tools

All are registered by the extension; `hello` says which a role gets.

| Tool | Who | Input |
| --- | --- | --- |
| `project_start_thread` | orchestrator | `name`, `task`, `model?`, `machine?`, `folder?`, `wait?` |
| `project_message_thread` | both (a thread only to `main`) | `to`, `message`, `wait?` |
| `project_stop_thread` | orchestrator | `name`, `archive?` |
| `project_update_thread` | orchestrator | `name`, `new_name?`, `model?`, `machine?`, `folder?` |
| `project_threads` | both | `archived?`; gives each thread's group, line and last answer |
| `project_note` | both | `line?`, `status?`, `pull_request?`, `steps?`, `done?` |
| `project_add_files` | both | `paths` |
| `project_show_artifact` | both | `artifact` |
| `project_remember` | both | `line` |
| `project_edit_memory` | both | `old`, `new` |
| `project_make_worktree` | both | `repo`, `branch` |
| `project_remove_worktree` | both | `folder` |

`wait` exists only to be refused with the reason, as in the original. Questions to a person use Gentle Shell's own `ask_user_question`, which waits inside the call. Gentle Shell's subagent and `orchestrator_*` tools are off for an orchestrator, since they compete with threads.

## Runs and reports

A run goes from an agent's start to `agent_settled`. For each run of a thread the engine keeps what came in: tasks from the orchestrator, words a person typed, questions with their answers, pull request news. At its end the rules decide:

- only the orchestrator's task came in: `report`;
- only other things came in: `heard`, then `report`;
- both: `heard` ("while it worked on what you gave it") with `turn: false`, so that it waits in the conversation, then `report`;
- stopped by the orchestrator: nothing. Stopped by a person, or failed: `report` with that outcome.

**After a crash** work goes on, as in the original. At its start the engine looks at each agent whose run was going: if the conversation file ends with its final answer, the run ended and is reported as answered. Otherwise the agent is started again and told, by a delivery, to go on where it stopped; what had come into the run still counts as come into it. A run that is cut short this way three times without a new entry in its conversation is ended as failed, and told of once, so that one that brings the server down doesn't do so for ever.

## Worktrees

Under `~/.gentle-shell-projects/<repository folder>/<branch with / as ->`, numbered from `-2` when taken. Clones go to `~/.gentle-shell-projects/.clones/<owner>-<name>`. A marker file `gentle-shell-projects` in the worktree's git dir says that we made it. Removal follows the plan's rules, and the branch always stays.

A session keeps its process folder when it gets a worktree, so `check` puts each later call of that thread there: `bash` starts in the worktree, and a relative path of `read`, `edit`, `write`, `grep`, `find` and `ls` means one in it. The tool's answer names the folder and the panel shows it. Once a call was moved this way, calls are refused rather than run elsewhere while the engine can't answer.

## Artifacts

Pi Roam has documents, widgets and boards. Here an artifact is a **file** of one of the kinds the app can show: a Markdown file (`document`), an HTML page (`widget`) or a canvas (`board`). Agents make them as files and name them to `project_add_files` or `project_show_artifact`; the full path, with its machine, is the id. `project_show_artifact` refuses one that doesn't exist or is of another kind, and adds it to the project's files. The view lists them with name, kind, machine, who added it, when, and a `version` that changes with the file (its time and size), so that a changed page waits for a press again. A file that went away stays in the list as missing. A page runs in the app's sandbox for agent-written HTML, and only once it was opened.

## Other machines

A project lives on one computer, its **home**. A thread on another machine is a session of that machine's own `gentle-shell-server`, started with the Projects extension that server carries. So both need a version with this feature; an older one is refused with that reason. `CHOOSES_START` stays as it is: the home never sends extensions, a prompt or an environment.

**Places.** A new project may use only its home. The Machines tab ticks others: `place` edits with the machine's name, a folder there, and whether builds run in Boxery VMs. Starting or moving a thread anywhere else is refused with the original's words. The last place threads can start on can't be unticked.

**Link.** The home's engine keeps one relay connection to each machine that has open threads, over the address the app's list has for it (`pi_rpc::remote::ssh` or `tailnet`, as the hub does; a paired machine can't be used, since its key is the app's). It tries again, waiting longer each time, while threads are open there.

**Guest sessions.** Behind the capability `"project_guests": 1`, for the machine's owner only:

| From the home | Meaning |
| --- | --- |
| `project_guest_start {id, home, thread, name, folder?, model?}` | Starts a session for thread `thread` of project `home`. Given again with the same `thread`, it answers with the session it has |
| `project_guest_follow {id, home, after}` | From now on, news of all guests of that home, from entry `after` of its journal on |
| `project_guest_answer {call, ok, result?, error?}` | The answer to an agent's call |
| `project_guest_do {id, thread, do, …}` | `deliver`, `stop`, `rename`, `close`, `answer` a question, `set_model`, `move` |

| To the home | Meaning |
| --- | --- |
| `project_guest_call {call, thread, op, args}` | An agent's call, for the home's engine to decide |
| `project_guest_event {entry, thread, event}` | One entry of the journal: a run began or ended and how, with its answer; words a person wrote there; a question opened or settled; a stop |

The machine saves its **journal** before it sends an entry, and keeps it until the home says it has it (`after`). So a run that ends while the link is down is told once it is back, once and in order. An agent's call made while the link is down waits up to 30 seconds for it, then fails with words the agent can read.

Worktrees are made where the thread is: the guest's server runs `make` and `remove` itself and tells the home the folder. `moved_input` runs there too. Pull requests are followed from the home with the home's `gh`, as in the original.

A machine whose link is down shows so on its threads' rows. Their last known state stays.

## Client messages

Behind the capability `"projects": 1` in `hello`, for the machine's owner. Every request has an `id` and gets one answer with it, or `{"type":"error","id","message"}`.

| Request | Answer |
| --- | --- |
| `project_list` | `{projects:[summary]}` |
| `project_create {name, folder?, launch?}` | `{project, session}` |
| `project_adopt {session, name?, launch?}` | `{project, session}`. Refused for a thread, or a project already |
| `project_get {project}` | `{project: view}`: the record, and each thread with what the groups need |
| `project_edit {project, edit}` | `{revision}`; `edit` is one change of the record, tagged by `do`: `name`, `instructions`, `memory`, `add_files`, `remove_file`, `pin`, `place`, `reacts`, `add_view`, `view`, `remove_view` |
| `project_thread {project, thread, do}` | `{revision}`; `stop`, `resolve`, `reopen`, `rename` |
| `project_refresh_pulls {project}` | `{}` |
| `project_remove {project}` | `{}`. Ends its sessions. Conversations, files and branches stay |

`projects_changed {project, revision}` goes to every client that asked for a list. Paired devices get neither the capability nor these messages. The client asks again for what it shows. What a person has seen, and which tabs are open, is the app's own.

## Times

`GENTLE_PROJECTS_WATCH_MS` sets how often pull requests are read (default 120000), for tests only.
