# What we can learn from Claude Code Projects

Claude Code Projects (public beta) solves the same problem as our Projects: one conversation that hands out work to parallel threads. This page says how it works, where ours differs, and what is worth building.

**In short:** the two designs agree on the basics. Ours is ahead on threads that run on your own machines. Theirs is ahead on usage limits, on separate models for the orchestrator and its threads, and on passing your own words to a thread. Those three are what we should build first.

Sources: [the official docs](https://code.claude.com/docs/en/projects) (**D**), and [one person's reading of the shipped app](https://aaddrick.com/blog/claude-code-projects-beta-under-the-hood) (**U**: unofficial, one account, one beta version). Nothing here comes from our own tests yet; those results go to the A/B report.

## How it works

| Part | How it behaves | Source |
| --- | --- | --- |
| Orchestrator ("coordinator") | One long session in the cloud. Answers small questions, starts a thread for new work, passes related work to an existing thread. Sees reports, not steps | D |
| Thread | A session of its own, by default in the cloud, on a new branch from the default branch | D |
| Thread on your computer | A Claude Code session in a folder you connected with the desktop app or `claude remote-control`, with that machine's tools and settings | D |
| What a thread starts with | Instructions, the memory's index file, repositories with their `CLAUDE.md`, uploaded files. On your own computer: instructions, but no memory files | D |
| First message of a thread | The orchestrator's brief **and your own message word for word**, each marked with who wrote it. Yours counts as the instruction, the brief as a colleague's suggestion | U |
| What you get to read | Only what a session posts with a tool; its plain text is not shown | U |
| States | Ready for review, Waiting on you, Working, Landing, Idle, Resolved. Resolved by itself after a quiet week | D |
| Usage limit | A stopped thread goes on by itself after the reset (can be turned off) | D |
| Pull request | The thread that opened it is woken by failed checks and by reviews | D |

## Threads on your own machines

This is the part we want, without the cloud. Ours already goes further:

| | Claude Code Projects | Ours |
| --- | --- | --- |
| Where the orchestrator runs | Always in the cloud | On your own machine, in a server that outlives the window |
| Computer asleep or connection lost | The thread pauses, and stops when `claude remote-control` quits | A thread on another machine works on; its reports are kept there and arrive once, in order, when the link is back |
| Shared memory in such a thread | Not loaded | Loaded, and kept up to date |
| Two threads in one repository | Can overwrite each other unless Worktree is on | The prompt tells each thread to make its own worktree first |
| After a crash | A folder session can be lost contact with; you restart it | The engine starts the agent again and it goes on |
| Starting a thread there | One command, or a folder list in the app; a card asks you to allow each new folder | Tick the machine once in the Machines tab. Needs our server installed there |

What theirs does better here is getting started: one command on the machine is enough, and the first use asks with a card. We ask for an installed server and a ticked machine.

## What to build, in this order

| # | Idea | Why | What we have now | Size |
| --- | --- | --- | --- | --- |
| 1 | **Go on by itself after a usage limit** | A batch left alone overnight must not stop for good | The run ends as failed ("model_error") and you start it again | Medium |
| 2 | **Separate model and effort for orchestrator and threads**, in the project's settings | Saves usage; no thread on a surprise model. The A/B work already found one such fault | A thread copies its orchestrator, unless the orchestrator names a model. No setting for you | Small |
| 3 | **Your own words beside the brief**: a thread gets the message that caused it, marked as yours | A requirement the orchestrator leaves out of its brief is lost today | The thread sees only the orchestrator's task | Small |
| 4 | **Suggested threads**: the orchestrator lists threads, you start one or all | Cheap control over big batches | You can ask for it in words; there are no buttons | Medium |
| 5 | **Pause the whole project** | One press when usage runs out or something goes wrong | Stop each thread | Small |
| 6 | **Usage per thread and for the orchestrator** | Shows what costs most | Not shown in the project | Medium |
| 7 | **Resolve quiet threads by themselves** after a week | Keeps the list short | Only by you or the orchestrator | Small |
| 8 | **Ask with a card before first use of a machine or folder** | No need to find the Machines tab first | Refused, with a hint to the tab | Medium |
| 9 | **Memory as an index with files** | One text of 12,000 characters fills up in a long project | One text | Large |
| 10 | Scheduled threads, messages between projects | Useful later | Neither | Large |

Two risks come with these: number 1 must never go on with a thread you stopped yourself, and number 3 must pass on only messages from you, never text a thread or a web page wrote.

## What not to copy

- **Hiding a session's plain text.** It makes chats short, but an answer given without the tool is lost. Ours shows both.
- **Permission prompts only inside the thread.** Theirs waits there even when you tell the orchestrator to go on. Ours also shows the question in the panel.
- **Threads that start without the project's memory** because they run on your own computer.
- **Updates that reach only new threads.** Ours tells running threads too when instructions or memory change.

## How we test it

Side C of the A/B tests, complex cases only, `claude-sonnet-5-6` at high effort on both sides, threads on this computer:

| Case | Tests |
| --- | --- |
| R2 Feature in three parts | Splitting work and joining it again |
| R3 Research | Parallel reading, one correct answer |
| R4 Change of mind | A new requirement in the middle must reach every thread it touches |
| R5 Missing decision and a trap | Asks instead of guessing; old behaviour stays |

Limits of this comparison:

- A person sends each message by hand. Anthropic's consumer terms allow scripted access to claude.ai only with an API key or where Anthropic permits it, and Projects has no public API.
- The orchestrator's steps there can't be seen, only its messages.
- Their orchestrator runs in the cloud and ours here, so times aren't measured the same way. Success and quality are: same files, same hidden tests, same judge.
