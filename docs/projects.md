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

A thread starts with the model and thinking effort its orchestrator has at that moment, as the original copies them, or with the model it is given; once it has answered, its conversation keeps both and what a person chooses there. The engine starts a project's sessions itself with the extension and `GENTLE_PROJECT=1` in their environment. A session that belongs to a project gets both again whenever it is started anew: after a restart, a wake-up or a profile change. Apart from that it is an ordinary served session: clients attach to it, write in it, and answer its questions with the messages that exist already.

## Agent ↔ engine

**Agent to engine.** The extension calls `ctx.ui.input("gentle-projects:call", <JSON>)`. Pi sends that as an `extension_ui_request` on the agent's stdout. `pi-rpc` keeps requests with that title away from attached clients; the server answers them. Who is asking is known from the session, never from the JSON.

Request: `{"v":1,"op":"…","args":{…}}`. Answer, as the dialog's `value`: `{"ok":true,"result":{…}}` or `{"ok":false,"error":"…"}`. `error` is the text the agent reads.

| `op` | When | `args` | `result` |
| --- | --- | --- | --- |
| `hello` | `session_start` | `{}` | `{role:"orchestrator"\|"thread", tools:[names], off:[patterns of tools to switch off]}` |
| `begin` | `before_agent_start` | `{fresh}`: no section is in the conversation's head since a compaction or a new branch | `{section, news?}`: the frozen text to add to the system prompt |
| `news` | before the person's message is added, and on each `tool_result` | `{at:"message"\|"tool"}` | `{text?}`: absent when nothing changed |
| `check` | `tool_call` | `{tool, input}` | `{block?: reason, input?}`: `input` has the arguments to change, such as a command put into the agent's worktree; `block` also keeps an orchestrator's `edit` and `write` out of the person's copy |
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
| `answer` | both | A person's answer to its question, or that they declined |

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
| `project_ask` | both | `question`, `choices?`, `why?` |
| `project_make_worktree` | both | `repo`, `branch` |
| `project_remove_worktree` | both | `folder` |

`wait` exists only to be refused with the reason, as in the original. Gentle Shell's subagent and `orchestrator_*` tools are off for an orchestrator, since they compete with threads, and its `ask_user_question` and `ask_user_choice` are off for both.

The wording agents get is the original's, with a few lines of ours beside the sentences they bear on (`crates/core/src/projects/prompt.rs`):

- For the orchestrator, that these rules come before Gentle Shell's own on working inline, and when it does work itself: only one short task, or two or three tiny ones asked together (a few files in all, no long build or test, no wide research, about half a minute), while no thread works and nothing else waits. It says in a sentence what it is about to do. Anything else goes to threads, several bigger pieces at once; work that turns out longer than thought is handed to a thread, so the person's messages never wait long.
- That it never changes the person's own copy of a repository unless they ask: it makes a worktree of its own, works and commits there, and says where the result is (see "Worktrees").
- For small tasks: a brief that is short but complete (aim, limits, files, what to report), a thread's report of a few sentences (outcome, branch, what is open), no review assessment of Gentle Shell's and no note that says nothing new in such a thread, and an orchestrator that passes a clear report on in its own words and checks only the claims that matter.

Gentle Shell's verification reminder (`lib/verifier-settle-reminder.ts` of gentle-pi) comes when a run's final message declares `Risk: item N` and no verifier was started; it then asks the agent to start one. It has no switch for one session: it is off only for delegated children (`GENTLE_PI_AGENTS_CHILD=1`), which changes much more than this. A change of no high risk is declared `Risk: none` and gets no reminder; a thread is never told to leave out a risk it found.

## Questions

`project_ask {question, choices?, why?}` answers at once with the question's id, and the agent ends its turn, as in the original: so the orchestrator hears that a thread waits, several questions can be open, and none is lost with a restart. The engine saves each question with the project until it is settled. `question` and the answer have 1 to 4000 characters; `choices` are 2 to 10 of up to 400 each, and a person may always answer in their own words.

A person answers or declines with `project_answer`, from the panel or from a card in the agent's own chat. The first one counts; a later one is told that it is settled. The view has them as `ThreadView.questions` and, for the orchestrator's own, `ProjectView.questions`, each with `options` and `why` and without a `method`; a dialog of Gentle Shell has its `method`. For the orchestrator's, `project_answer` takes its session as `thread`. Both count in `ProjectSummary.needs`. In the conversation the call itself stays as a card with its state ("Waiting on you", "Answered", "Declined") and, once settled, the answer; it has no controls, and an answer shown there isn't shown a second time. Long texts and choices scroll in their own bounds, so that Submit stays in sight. The answer goes to the agent as a delivery of kind `answer`, which starts a run or joins the one going on, and counts as come into that run, so the next report quotes question and answer.

A dialog of Gentle Shell itself in a thread, such as the permission for a guarded command, waits inside its call as in any chat. It too puts the thread under "Waiting on you", and is answered by the same `project_answer`.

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

The answer says at once what a thread would otherwise look up: `{folder, base, commit, fresh, copy?, uncommitted?, more?, note}`. `commit` is where the worktree starts; for a repository named by its folder, `copy` is that repository's own folder and `uncommitted` the first ten of its uncommitted changes as `git status` names them (`more`: how many besides), none of which the worktree holds, as `note` says in a sentence. A repository named by its GitHub address has no `copy`. Git is asked without the locks it would otherwise take in the person's copy.

**The orchestrator's own.** An orchestrator that does a short task in a repository makes a worktree as a thread does, and its calls move there the same way. The worktree counts until that run ends (`agent_settled`) or it removes it: the next run, a plain question about the project or a further task, starts in its own folder again, and a further task gets a branch and a worktree of its own. Words that join a run while it goes on are part of it, so for a new task in the same run it makes another worktree, which replaces the first. After a crash the run goes on in it. It can still reach an earlier worktree by its full path. While a thread works, or has work come in that it hasn't started on, the orchestrator's `project_make_worktree` is refused with a sentence that says to start a thread.

**What the engine guards.** An orchestrator's `edit` and `write` whose file is in a git repository outside a worktree marked as ours (the person's copy, or one made by hand) are refused with one sentence: make a worktree, or start a thread, or, when the person asked for it, ask them with `project_ask` and offer the choice "Yes, change my copy". The person's pick of exactly that choice, which an agent can't make, lets the orchestrator's `edit` and `write` into any repository until the run the answer comes into ends; it isn't saved, so after a restart it asks again. The person's own words in a message don't count: the engine can't tell a request from a mention. A path that doesn't exist yet counts where it would be made, links are followed, and files in no repository (documents, pages) stay allowed. If the engine can't answer, the extension refuses an orchestrator's `edit` and `write` too. Threads' calls are not guarded this way: their prompt and their worktree keep them out. `bash` is not guarded at all: a command can change any file in ways no check before it can see, so the prompt alone keeps the orchestrator's commands out of the person's copy.

## Artifacts

Pi Roam has documents, widgets and boards. Here an artifact is a **file** of one of the kinds the app can show: a Markdown file (`document`), an HTML page (`widget`) or a canvas (`board`: `.canvas`, `.canvas.json`). Agents make them as files and name them to `project_add_files` or `project_show_artifact`; the full path, with its machine, is the id. `project_show_artifact` refuses one that doesn't exist or is of another kind, and adds it to the project's files. The view lists them with name, kind, machine, who added it, when, and a `version` that changes with the file (its time and size), so that a changed page waits for a press again. A file that went away stays in the list as missing. A page runs in the app's sandbox for agent-written HTML, and only once it was opened.

## Other machines

A project lives on one computer, its **home**. A thread on another machine is a session of that machine's own `gentle-shell-server`, started with the Projects extension that server carries. So both need a version with this feature; an older one is refused with that reason. `CHOOSES_START` stays as it is: the home never sends extensions, a prompt or an environment.

**Places.** A new project may use only its home. The Machines tab ticks others: `place` edits with the machine's name, a folder there, and whether builds run in Boxery VMs. Starting or moving a thread anywhere else is refused with the original's words. The last place threads can start on can't be unticked, and the first tick of another machine ticks the home as well, as in the original.

**Link.** The home's engine keeps one relay connection to each machine that has open threads, over SSH or the tailnet, with the hub's code. A place's machine id is the one in the app's list, which is the address (`ssh://[user@]host[:port]`, `tailscale://host:port`), so the app tells the server nothing more and no key crosses. A paired machine can't be used, since its key is the app's. It tries again, waiting longer each time, while threads are open there.

**Guest sessions.** Behind the capability `"project_guests": 1`, for the machine's owner only. `home` is a random id of the home's server (`<state>/project-home.json`), and a connection reaches only the guests of the home it follows:

| From the home | Meaning |
| --- | --- |
| `project_guest_start {id, home, thread, name, folder?, model?, effort?}` | Starts a session for thread `thread` of project `home`. Given again with the same `thread`, it answers with the session it has: `project_guest_started {session, folder}` |
| `project_guest_follow {id, home, after}` | From now on, news of all guests of that home, from entry `after` of its journal on. Sent again with a later `after` it says what the home has. Answer: `project_guest_following {guests:[{thread, busy, questions}]}` |
| `project_guest_answer {call, ok, result?, error?}` | The answer to an agent's call |
| `project_guest_do {id, thread, do, …}` | `deliver`, `stop`, `rename`, `close`, `answer` a question, `set_model`, `move`. Answer: `project_guest_done` |

| To the home | Meaning |
| --- | --- |
| `project_guest_call {call, thread, op, args}` | An agent's call, for the home's engine to decide |
| `project_guest_event {entry, thread, event}` | One entry of the journal: a run began, its messages and its end, words a person wrote there, a question opened or settled, a delivery that arrived, a worktree, or a run cut short by a crash |

The machine saves its **journal** before it sends an entry, and keeps it until the home says it has it (`after`). So a run that ends while the link is down is told once it is back, once and in order. It keeps at most 10,000 entries. An agent's call made while the link is down waits up to 25 seconds for it, less than the extension's own limit, then fails with words the agent can read.

Worktrees are made where the thread is: the guest's server runs `make` and `remove` itself, answers what the worktree starts from as at home, and tells the home the folder. `moved_input` runs there too. An orchestrator always runs at home. Pull requests are followed from the home with the home's `gh`, as in the original.

A machine whose link is down shows so on its threads' rows. Their last known state stays. A thread moved to another machine starts a new conversation there, and can't be moved while it works.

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
| `project_answer {project, thread, dialog, value\|confirmed\|cancelled}` | `{}`. Answers a thread's question wherever the thread runs |
| `project_refresh_pulls {project}` | `{}` |
| `project_remove {project}` | `{}`. Ends its sessions. Conversations, files and branches stay |

`projects_changed {project, revision}` goes to every client that asked for a list. Paired devices get neither the capability nor these messages. The client asks again for what it shows. What a person has seen, and which tabs are open, is the app's own.

## Times

`GENTLE_PROJECTS_WATCH_MS` sets how often pull requests are read (default 120000), for tests only.
