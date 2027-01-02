# Projects: how it works

A project is one long conversation with an **orchestrator**, which hands work to **threads**: agent sessions of their own that run at the same time. The orchestrator plans, starts threads and passes their reports on; each thread does one piece of work and reports back. A person can open any thread, reply in it and answer its questions. What the person sees is in [`features.md`](features.md#projects--an-orchestrator-that-splits-work-into-threads). This page says how it works, then the contract between the parts.

The rules and the wording agents get are ported from [pi-roam-projects](https://github.com/benvinegar/pi-roam-projects) 0.9.1 (`2cbbdaa`, MIT, Ben Vinegar), the Pi Roam plugin this page calls **the original**. Where ours differs on purpose, [Differences from the original](#differences-from-the-original) says how and why. Its licence: [`crates/core/src/projects/LICENSE.pi-roam-projects`](../crates/core/src/projects/LICENSE.pi-roam-projects).

## Parts

| Part | Where | Owns |
| --- | --- | --- |
| Rules | `crates/core/src/projects/` | Record, limits, groups, prompt, news, report texts. No IO, no clock |
| Engine | `crates/server/src/projects/` | Saved projects, sessions of their agents, deliveries, questions, worktrees, pull requests, other machines |
| Agent side | `crates/pi-rpc/src/extensions/projects.mjs` | A Pi extension that passes calls to the engine and puts its answers where Pi wants them. It decides nothing |
| App | `crates/app/src/features/projects/` | Sidebar section, panel, and what was seen on this computer |

Only the engine changes a project. Everyone else asks it. It runs in `gentle-shell-server`, so projects go on with the app closed.

## Where a project lives

A project lives on one machine, chosen under **Runs on** when it is made: this computer, or a machine of the app's list whose server runs projects (its `hello` says `"projects": 1`). That machine's server makes it, in a folder of that machine picked with that machine's folder browser (`~` is the home there), and runs its orchestrator and all its threads. The app reaches that server as it reaches the machine for anything else, over SSH or the tailnet; to the server the app is one more client of its owner, so servers need nothing of their own for it.

- **The list.** The sidebar's Projects lists the projects of all machines together, the newest activity first; when there is more than one machine, each names its machine. The app asks each machine for its own list and keeps them apart, so one machine never changes what another one's project shows.
- **Everything else.** The panel, its questions and edits, the chat of the orchestrator and of each thread, and the project's files, documents, pictures and pages talk to the project's machine. Adding a file picks it on that machine. The panel's title names the machine.
- **Offline.** The projects of a machine that can't be reached stay in the list, grey, as last seen. They go on there meanwhile.
- **Too old.** A machine whose server doesn't run projects shows in **Runs on** but can't be chosen, and says it needs an update.
- **Who may.** Only a machine's owner uses its projects: its own programs, a login over SSH, and its owner over the tailnet. A paired device is not told that the server runs projects. A caller the tailnet only identifies is told, but each request is answered `{"type":"error","id":…,"message":"only this machine's owner may use its projects"}`.
- **Closing the app.** Closing the app, or this computer, changes nothing for a project on another machine: its threads go on and report to its orchestrator there. Opened again, the app shows where things are.
- A project doesn't move to another machine.

## Sessions

A thread starts with the model its orchestrator's conversation last ran with and the thinking effort the orchestrator has at that moment, as the original copies them, or with the model it is given. Once it has answered, its conversation keeps both, and what a person chooses there. It starts in the permission mode its orchestrator's session has then.

The engine starts a project's sessions itself, with the extension and `GENTLE_PROJECT=1` in their environment. A session that belongs to a project gets both again whenever it is started anew: after a restart, a wake-up or a profile change. Apart from that it is an ordinary served session: clients attach to it, write in it, and answer its questions with the messages that exist already.

**In the app.** While tabs list in the sidebar, a project's orchestrator and threads list only in Projects and in the Project panel: never among the workspace's tabs, nor in what is drawn from that list (its counts, the rail, the keyboard's steps, Search tabs, the Command center). The app knows them by their sessions, and keeps the sessions of the listed projects for its next start, so they stay apart from the first frame. Such a tab has no row and no close button, so the app lets go of the ones it no longer needs: never the shown tab, nor one that holds something unsent; an orchestrator stays while its project is the one its workspace shows, and of threads the four last shown stay. Their sessions go on in the server, and Projects or the panel open them again. With horizontal tabs there is no Projects section, and the strip draws them as any tab.

## What agents are told

The wording agents get is the original's, with a few lines of ours beside the sentences they bear on (`crates/core/src/projects/prompt.rs`). Ours say:

- For the orchestrator, that these rules come before Gentle Shell's own on working inline, and when it does work itself: only one short task, or two or three tiny ones asked together (a few files in all, no wide research, about half a minute of its own work), while no thread works and nothing else waits. A long build or test doesn't make a task long: it runs in the background, and the orchestrator is free meanwhile. It says in a sentence what it is about to do. Anything else goes to threads, several bigger pieces at once; work that turns out longer than thought is handed to a thread, so the person's messages never wait long.
- That it never changes the person's own copy of a repository unless they ask: it makes a worktree of its own, works and commits there, and says where the result is (see "Worktrees").
- For small tasks: a brief that is short but complete (aim, limits, files, what to report), a thread's report of a few sentences (outcome, branch, what is open), no review assessment of Gentle Shell's and no note that says nothing new in such a thread, and an orchestrator that passes a clear report on in its own words and checks only the claims that matter.

Gentle Shell's subagent and `orchestrator_*` tools are off for an orchestrator, since they compete with threads. Its `ask_user_question` and `ask_user_choice` are off for both roles: they ask with `project_ask`.

Gentle Shell's verification reminder (`lib/verifier-settle-reminder.ts` of gentle-pi) comes when a run's final message declares `Risk: item N` and no verifier was started; it then asks the agent to start one. It has no switch for one session: it is off only for delegated children (`GENTLE_PI_AGENTS_CHILD=1`), which changes much more than this. A change of no high risk is declared `Risk: none` and gets no reminder; a thread is never told to leave out a risk it found.

## Runs and reports

A run goes from an agent's start to `agent_settled`. For each run of a thread the engine keeps what came in: tasks from the orchestrator, words a person typed, questions with their answers, pull request news. At its end the rules decide:

- only the orchestrator's task came in: `report`;
- only other things came in: `heard`, then `report`;
- both: `heard` ("while it worked on what you gave it") with `turn: false`, so that it waits in the conversation, then `report`;
- stopped by the orchestrator: nothing. Stopped by a person, or failed: `report` with that outcome. A failure also names what still waited for the thread, which is then not given to it.

A person's words reach the agent as they chose to send them, steered into the run or queued after it. Words read before the run's final answer count for that run; words read after it make the next one. An agent's calls are taken in the order it made them, so threads started together stand in that order.

**After a crash** work goes on. At its start the engine looks at each agent whose run was going: if the conversation file ends with its final answer, the run ended and is reported as answered. Otherwise the agent is started again and told, by a delivery, to go on where it stopped; what had come into the run still counts as come into it. A thread cut before its agent wrote any conversation is given everything that came in again, in order, a person's words as a person's. One that someone had stopped ends as stopped instead. A conversation that is there but can't be read counts as going on, so nothing in it is done again. A run that is cut short this way three times without a new entry in its conversation is ended as failed, and told of once, so that one that brings the server down doesn't do so for ever.

## Questions

`project_ask {question, choices?, why?}` answers at once with the question's id, and the agent ends its turn, as in the original: so the orchestrator hears that a thread waits, several questions can be open, and none is lost with a restart. The engine saves each question with the project before anyone sees it, and keeps it until it is settled. `question` and the answer have 1 to 4000 characters; `choices` are 2 to 10 of up to 400 each, and a person may always answer in their own words.

A person answers or declines with `project_answer`, from the panel or from a card in the agent's own chat. The first one counts; a later one is told that it is settled. Questions stay through a stop, resolving, reopening and a restart. The view has them as `ThreadView.questions` and, for the orchestrator's own, `ProjectView.questions`, each with `options` and `why` and without a `method`; a dialog of Gentle Shell has its `method`. For the orchestrator's, `project_answer` takes its session as `thread`. Both count in `ProjectSummary.needs`.

In the conversation the call itself stays as a card with its state ("Waiting on you", "Answered", "Declined") and, once settled, the answer; it has no controls, and an answer shown there isn't shown a second time. Long texts and choices scroll in their own bounds, so that Submit stays in sight. The answer goes to the agent as a delivery of kind `answer`, which starts a run or joins the one going on, and counts as come into that run, so the next report quotes question and answer.

A dialog of Gentle Shell itself in a thread, such as the permission for a guarded command, waits inside its call as in any chat. It too puts the thread under "Waiting on you", and is answered by the same `project_answer`.

## Code reviews

Gentle AI asks, in each thread with a risky change, whether to review its code: "Gentle AI can review this change before you call it done." It is a dialog of Gentle Shell (`select`) with three options, and the thread waits for the person. Its own contract (gentle-pi, `lib/review-consent-ui.ts`) says what each grants: the first reviews this one change, the second skips the code review of this one change and grants nothing, the third belongs to the Pi host and allows later reviews in one session and repository. Only a code review is skipped this way, never a task or a test.

**State.** The record has `reviews`: `ask` (default, and what a file from before it reads as) or `skip`, and `skipped`, the code reviews answered with their skip: `{thread, name, dialog, at, risk, target}`, the newest last, at most 200. Both are omitted while `ask` and empty. Only the person changes `reviews`, with `project_edit` `{"do":"reviews","reviews":"ask"|"skip"}` (any other value is refused). No agent tool or call can, and agents are never told of it: no news, the same section.

**Recognising the question** (`gentle_core::projects::reviews`, used by the engine and the app). All must hold: method `select`; the title contains the host's ownership text (`\nOwnership: The first two actions are provider-owned and apply only to this candidate. The third action is owned by the Pi host.`); exactly three options; the third is the host's own, word for word (`3. Always allow (this session and repository)\nEffect: Reviews this change and allows later reviews in this session and repository; revoke anytime.`); the second's label (its first line without `2. `) is one of Gentle AI's skips, "Skip this time" or "Not now, just this once", and the first's isn't. Anything else, a changed wording included, stays the person's question.

**Rule.** While `skip`, such a question of the orchestrator or of a thread on the project's home machine is answered by the engine with the second option's exact full string, its `Effect:` line included. The host asks the engine before it keeps the dialog (`Projects::skips_review`, under its state lock, taking only the engine's lock), sends the answer to the agent and keeps nothing: the session is never listed as waiting, the panel never shows it, and `ThreadView.questions` never has it. The skip is kept in `skipped` and saved on a thread of its own. Choosing `skip` also answers the review questions already open in those sessions, as a client's answer does. `ask` holds from the next question on. After a restart `skip` still holds; a question whose dialog is in `skipped` is never answered a second time.

**Never.** A review, "Always allow", the review mode (`gentle-ai review mode …`) and Gentle AI's or Pi's own stores stay the person's. Threads on other machines keep asking: the person decided on the home machine, not there. A guest thread of another machine's project running here isn't answered either.

**App.** The card of a recognised question, in the chat and under the thread's row, shows the provider's three options word for word and in order, then ours: "Don't ask for code reviews in this project", which counts only with the skipping choice (in the panel it is off until that one is chosen; in a chat's dialog pressing it moves the choice there). Submit, or choosing the skip, then also sends the edit. The settings behind the gear have "Code reviews by Gentle AI: Ask each time / Don't ask in this project". When some were skipped, the Threads tab has one quiet line, "3 code reviews skipped", which opens their list (thread, when, risk, newest first) with "Ask again from now on". A server that refuses the edit leaves "Ask each time" and says why under it.

**Limits.** The agent's own stream still reaches an attached client, with the dialog's end right after it. The app holds a recognised question of a home session of a project that skips back for up to 2 s: not shown, not counted, no notification; if no end came by then, it shows as any other (when the project isn't known yet, at once). Other clients, the phone or the browser, may show it for that moment.

## Worktrees

Under `~/.gentle-shell-projects/<repository folder>/<branch with / as ->`, numbered from `-2` when taken. Clones go to `~/.gentle-shell-projects/.clones/<owner>-<name>`, made under a hidden name first, so one cut short is never used. A marker file `gentle-shell-projects` in the worktree's git dir says that we made it. Only a worktree made here can be removed, never a clone, and never while it holds uncommitted work (untracked files count) or ignored files that an install or a build doesn't make again. The branch always stays.

A session keeps its process folder when it gets a worktree, so `check` puts each later call of that thread there: `bash` starts in the worktree, and a relative path of `read`, `edit`, `write`, `grep`, `find` and `ls` means one in it. The tool's answer names the folder and the panel shows it. Once a call was moved this way, calls are refused rather than run elsewhere while the engine can't answer.

The answer says at once what a thread would otherwise look up: `{folder, base, commit, fresh, copy?, uncommitted?, more?, note}`. `commit` is where the worktree starts; for a repository named by its folder, `copy` is that repository's own folder and `uncommitted` the first ten of its uncommitted changes as `git status` names them (`more`: how many besides), none of which the worktree holds, as `note` says in a sentence. A repository named by its GitHub address has no `copy`. Git is asked without the locks it would otherwise take in the person's copy.

**The orchestrator's own.** An orchestrator that does a short task in a repository makes a worktree as a thread does, and its calls move there the same way. Tiny tasks it does together may share one, with a commit each. The worktree counts until that run ends (`agent_settled`) or it removes it: the next run, a plain question about the project or a further task, starts in its own folder again, and a further task gets a branch and a worktree of its own. Words that join a run while it goes on are part of it, so for a new task in the same run it makes another worktree, which replaces the first. After a crash the run goes on in it. It can still reach an earlier worktree by its full path. While a thread works, or has work come in that it hasn't started on, the orchestrator's `project_make_worktree` is refused with a sentence that says to start a thread.

**What the engine guards.** An agent's `edit` and `write` whose file is in a git repository outside a worktree marked as ours (the person's copy, or one made by hand) are refused with one sentence: make a worktree, or, when the person asked for it, ask them with `project_ask` and offer the choice "Yes, change my copy"; an orchestrator may also start a thread. The person's pick of exactly that choice, which an agent can't make, lets that agent's `edit` and `write` into any repository until the run the answer comes into ends; it isn't saved, so after a restart it asks again. The person's own words in a message don't count: the engine can't tell a request from a mention. A path that doesn't exist yet counts where it would be made, links are followed, and files in no repository (documents, pages) stay allowed. On another machine no pick opens a copy: the person decides at home. If the engine can't answer, the extension lets nothing run that can change a file. What a command does is not guarded: it can change any file in ways no check before it can see, so there the prompt and the worktree it starts in keep agents out of the person's copy.

## Pull requests

A thread names its pull requests with `project_note`, and the engine also finds those `gh pr create` opened. The home follows them with its `gh`, every two minutes and when a person asks (`project_refresh_pulls`). When the project's setting says so, news (failed checks, conflicts, reviews) goes to the thread that opened the pull request as a `pull` delivery, once each. The panel shows each thread's pull requests by state, the newest first.

## Artifacts

The original has documents, widgets and boards. Here an artifact is a **file** of one of the kinds the app can show: a Markdown file (`document`), an HTML page (`widget`) or a canvas (`board`: `.canvas`, `.canvas.json`). Agents make them as files and name them to `project_add_files` or `project_show_artifact`; the full path, with its machine, is the id. `project_show_artifact` refuses one that doesn't exist or is of another kind, and adds it to the project's files. The view lists them with name, kind, machine, who added it, when, and a `version` that changes with the file (its time and size), so that a changed page waits for a press again. A file that went away stays in the list as missing. A file of the project's machine is shown, read from that machine; one of another machine, or one that can't be read, says so instead. A page runs in the app's sandbox for agent-written HTML, and only once it was opened.

## Other machines

A project that already has threads or places on other machines keeps them, and this part is for such projects. A new project can't be given another machine (see [Where a project lives](#where-a-project-lives)).

Such a project lives on one computer, its **home**. A thread on another machine is a session of that machine's own `gentle-shell-server`, started with the Projects extension that server carries. So both need a version with this feature; an older one is refused with that reason. `CHOOSES_START` stays as it is: the home never sends extensions, a prompt or an environment. An orchestrator always runs at home.

**Places.** Only a project that already has threads or places on other machines has a Machines tab, and it goes on working: it ticks machines with `place` edits with the machine's name, a folder there, and whether builds run in Boxery VMs. A project that uses only its home has no Machines tab, so it can't be given another machine. Starting or moving a thread anywhere else is refused with the original's words. The last place threads can start on can't be unticked, and the first tick of another machine ticks the home as well, as in the original.

**Model.** A thread there runs with the model its home names (its own, else the orchestrator's) when that machine has it, else with that machine's default. With no model there at all it fails at its start and says why.

**Link.** The home's engine keeps one relay connection to each machine that has open threads, over SSH or the tailnet, with the hub's code. A place's machine id is the one in the app's list, which is the address (`ssh://[user@]host[:port]`, `tailscale://host:port`), so the app tells the server nothing more and no key crosses. A paired machine can't be used, since its key is the app's. It tries again, waiting longer each time, while threads are open there.

The machine saves a **journal** of what happens to its guests before it sends an entry, and keeps it until the home says it has it. So a run that ends while the link is down is told once it is back, once and in order. It keeps at most 10,000 entries. A machine that lost its saved guests, or has an older copy, numbers its journal on from what the home says it has, so nothing it says next is taken for an entry the home has already. An agent's call made while the link is down waits up to 25 seconds for it, less than the extension's own limit, then fails with words the agent can read.

A call still waiting when the link comes back is sent again. The home saves the id of each call in `project-home.json` before it decides it, and keeps its answer, so a copy sent again is answered with that answer and never decided a second time. It keeps each for 20 minutes at least, longer than an agent waits for an answer. If the home's server restarted since it began a call, a copy is not decided again: the agent reads that the home restarted while it handled the call, so it may have taken effect, and to check before it asks again. If the home can't save the id, it does nothing and says why. A call that was sent when the link dropped waits up to 25 seconds for the next link, as any call does, then fails with the same advice: it may have taken effect.

A stop given while the machine can't be reached goes to it when the link is back, before anything else, unless that run ended meanwhile. A thread moved away from a machine that can't be reached ends there once it can be. Both are saved, so a restart of the home keeps them.

A model the home names for a thread while its machine can't be reached goes to it when the link is back, once, before anything else is sent to it. A model that machine already has from the home is not given again, so a choice made there since stays.

Worktrees are made where the thread is: the guest's server runs `make` and `remove` itself, answers what the worktree starts from as at home, and tells the home the folder. `moved_input` runs there too. Pull requests are followed from the home with the home's `gh`, as in the original.

A machine whose link is down shows so on its threads' rows. Their last known state stays. A thread moved to another machine starts a new conversation there, and can't be moved while it works.

## Differences from the original

Differences on purpose:

| Original | Ours | Why |
| --- | --- | --- |
| A project's threads run on the machines a person ticks in its Machines tab | A project lives on one machine, chosen when it is made, and its orchestrator and all its threads run there. Only a project that already uses other machines keeps that tab | The machines don't share files, so a thread on another machine can't see the project's folder, and agents had to ask the person to tick machines. One machine per project is simpler to follow |
| A thread's agent stays at home; only its commands run on the other machine | In a project that uses other machines, the whole thread runs on the other machine | That is how Gentle Shell's remote sessions work |
| Worktrees in `~/.pi-projects` | In `~/.gentle-shell-projects`, with the same layout inside | Neither app can remove the other's work |
| Documents, widgets and boards | Markdown files, HTML pages and canvases | The closest things Gentle Shell already shows |
| Viewers, participants and editors share a project | One person, the server's owner | Gentle Shell has no shared accounts |
| Agents run any command | Gentle Shell's safety rules hold in threads too, such as no reading of secret files and no force push | A project must not be a way around them |
| After a crash the answer failed, and a report on its way was not answered | The agent starts again and goes on where it stopped, and the report is answered | Our agents end with the server. The work and the report come out the same |
| Messages queued for an agent reach it all at once | They reach it one after another, and still make one run | That is how every Gentle Shell chat works |
| The orchestrator may do itself "what takes a few seconds" | It does one short task, or two or three tiny ones, only while no thread works and nothing else waits, and then in a worktree of its own. Anything else goes to threads | Gentle Shell tells its agents to do small work inline, and an orchestrator would then change the person's copy. A thread costs a small task about a minute more |
| Agents' edits can reach the person's copy | Their `edit` and `write` there are refused until the person picks "Yes, change my copy" | The person's copy changes only when they ask |
| The worktree tool answers its folder, branch and whether it is fresh | It also answers the commit it starts from and the uncommitted changes of the person's copy, none of which it holds | A thread spent a turn finding that out |
| Phone layout in the browser | Layout for a narrow window | It is a desktop app |
| Nothing asks for code reviews | Gentle AI may ask in a thread with a risky change. "Don't ask for code reviews in this project" answers each later one on the home machine with Gentle AI's own skip | Otherwise every thread with a risky change stops until someone answers. The skip grants nothing |

## Saved state

One file per project, `<state>/projects/<id>.json`, written atomically and readable by the owner only (`saved::write_private`). It has a `version` (1), the rules' record, and what the engine needs to go on after a restart:

- the orchestrator and each thread: session id, session file, folder, machine, name, whether it is put away, its run state, when it last did something;
- for each of them, what it was last told of the project (`told`);
- open questions;
- **deliveries** not yet confirmed.

A file that can't be read is kept and reported, never overwritten; so is a folder of projects that can't be read. What a person has seen, and which tabs are open, is the app's own (`projects.json` in the app's folder).

## Agent ↔ engine

**Agent to engine.** The extension calls `ctx.ui.input("gentle-projects:call", <JSON>)`. Pi sends that as an `extension_ui_request` on the agent's stdout. `pi-rpc` keeps requests with that title away from attached clients; the server answers them. Who is asking is known from the session, never from the JSON.

Request: `{"v":1,"op":"…","args":{…}}`. Answer, as the dialog's `value`: `{"ok":true,"result":{…}}` or `{"ok":false,"error":"…"}`. `error` is the text the agent reads.

| `op` | When | `args` | `result` |
| --- | --- | --- | --- |
| `hello` | `session_start` | `{}` | `{role:"orchestrator"\|"thread", tools:[names], off:[patterns of tools to switch off]}` |
| `begin` | `before_agent_start` | `{fresh}`: no section is in the conversation's head since a compaction or a new branch | `{section, news?}`: the frozen text to add to the system prompt |
| `news` | before the person's message is added, and on each `tool_result` | `{at:"message"\|"tool"}` | `{text?}`: absent when nothing changed |
| `check` | `tool_call` | `{tool, input}` | `{block?: reason, input?}`: `input` has the arguments to change, such as a command put into the agent's worktree; `block` also keeps an agent's `edit` and `write` out of the person's copy |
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

`wait` exists only to be refused with the reason, as in the original.

## Client messages

Behind the capability `"projects": 1` in `hello`, for the machine's owner. The app sends each request to the server of the project's machine. Every request has an `id` and gets one answer with it, or `{"type":"error","id","message"}`.

| Request | Answer |
| --- | --- |
| `project_list` | `{projects:[summary]}` |
| `project_create {name, folder?, launch?}` | `{project, session}` |
| `project_adopt {session, name?, launch?}` | `{project, session}`. Refused for a thread, or a project already |
| `project_get {project}` | `{project: view}`: the record, and each thread with what the groups need |
| `project_edit {project, edit}` | `{revision}`; `edit` is one change of the record, tagged by `do`: `name`, `instructions`, `memory`, `add_files`, `remove_file`, `pin`, `place`, `reacts`, `reviews` (`{"reviews":"ask"\|"skip"}`, see "Code reviews"), `add_view`, `view`, `remove_view` |
| `project_thread {project, thread, do}` | `{revision}`; `stop`, `resolve`, `reopen`, `rename` |
| `project_answer {project, thread, dialog, value\|confirmed\|cancelled}` | `{}`. Answers a thread's question wherever the thread runs |
| `project_refresh_pulls {project}` | `{}` |
| `project_remove {project}` | `{}`. Ends its sessions. Conversations, files and branches stay |

`projects_changed {project, revision}` goes to every client that asked for a list. Paired devices get neither the capability nor these messages. The client asks again for what it shows.

## Guest sessions

What a home and another machine say to each other about the threads that run there. Behind the capability `"project_guests": 1`, for the machine's owner only. `home` is a random id of the home's server (`<state>/project-home.json`), and a connection reaches only the guests of the home it follows.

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

## Times

`GENTLE_PROJECTS_WATCH_MS` sets how often pull requests are read (default 120000), for tests only.
