# Proposal: faster remote workflows

Status: steps 1, 2 and 3 are built; how they work now is in [integrations](integrations.md#what-a-poll-asks). Step 1b is not built. Written 2026-12-26 against commit `89168b14`, and "today" below means that commit.

Measured on `zeno-01`, from a change in the engine to its new state in the app, with a round trip of 0.18 s:

| | Changes | Typical | Nine of ten within |
| --- | --- | --- | --- |
| Before (nine requests, one after another) | 90 | 3.4 s | 6.7 s |
| Step 1 | 94 | 0.8 s | 1.4 s |
| Step 2 | 94 | 0.29 s | 0.52 s |

Checking a real plan of 5 to 12 KB before showing it takes under 5 ms. One of 200 KB takes 142 ms, over the 100 ms target below; step 1b would be for that.

Step 2 needs an engine with `runs.watch`, and step 3 a `gentle-shell-server` with the workflow messages, which no official release has yet. Without them the app keeps asking, over its own ssh connection.

**Do it in this order: ask for less and ask together, then let the engine announce changes. Leave routing through `gentle-shell-server` for later, because it adds almost no speed.**

This is about how quickly the screen updates. The agents won't work any faster, because their time goes to the model.

## Why it is slow today

Every second, an open workflow tab sends about nine requests **one after another**, and each one waits for a full round trip to the machine. Many of them ask for things that rarely change, such as the workflow templates and what the engine supports.

Measured once from a Mac to `zeno-01`, with a round trip of 0.19 s:

| What | Time |
| --- | --- |
| Open SSH and get the bridge's greeting | 0.51 s |
| Catalog, template, run list, run and events, one after another | 0.97 s |
| The same five requests sent together | 0.38 s |

Remote chats feel faster because `gentle-shell-server` sends each update as it happens. Workflows use the same kind of service and SSH bridge, but the app has to keep asking.

## What each step gains

| | Delay before you see a change | What has to change |
| --- | --- | --- |
| Today | About 2 to 3 s | – |
| **Step 1:** ask less, ask together | About 0.5 to 1.5 s | The app only |
| **Step 2:** the engine announces changes | About 0.3 to 0.5 s | The engine and the app |
| Step 3: route through `gentle-shell-server` | No real change | The app, that server, and maybe the engine |

These delays are estimates based on the timings above. Each step has to be measured before the next one starts.

## Step 1: ask less, ask together

- **Check once per connection** what the engine supports, instead of on every update.
- **Load templates only** on the "New workflow" screen, or when they change.
- **Ask only for new events** (`runs.events` with the last `seq`), not the whole history each time.
- **Send the rest at the same time.** The connection already handles up to 64 requests at once; the screen just doesn't use that.

An open run would then need about two requests per update, sent together. Implementation and optimization runs also read their records, so they need a few more. It works with the engines already installed.

## Step 2: the engine announces changes

```mermaid
sequenceDiagram
  participant App
  participant Bridge as gentle-workflows bridge
  participant Engine as Workflow service
  App->>Bridge: watch this run
  Bridge->>Engine: one connection that stays open
  Note over Engine: an agent finishes a step
  Engine-->>App: "run X changed"
  App->>Engine: runs.get and new events, sent together
  Engine-->>App: the new state
  Note over App: still checks by itself every 15 to 30 s
```

- **The note carries no content on purpose.** If one gets lost, nothing breaks: the app still checks by itself every 15 to 30 seconds.
- **Agent progress needs its own note,** because it changes without the run's `seq` changing. Those notes are limited to about one per second.
- **Older engines and apps keep working.** The engine says in its greeting whether it supports this; otherwise the app keeps asking as in step 1.

**The main risk is a connection that looks alive but isn't.** The app counts any incoming line as a sign of life, so steady notes could hide a request that never gets an answer. It also closes a link after 60 s without requests, even if notes arrive. Both rules have to change.

## Step 3: through `gentle-shell-server`, later if at all

**What it gains**
- One SSH connection instead of two, about 0.5 s when opening a machine.
- It could reach machines paired without SSH.

**What it costs**
- The server is released from the main repository. The change has to be accepted there, or you install your own build on every machine.
- Updating the server interrupts the chats running on that machine.
- Its existing `exec` can't carry a stream, so it needs new messages on both sides.
- It reverses a decision in the approved plan, which was to use the workflow engine's own bridge.

It is only worth doing to run workflows on machines you can't reach by SSH.

## What must stay true

- A remote tab never reads or runs anything on the local computer.
- An action is never sent twice, including after a lost connection.
- An old answer never replaces a newer one.
- Losing a note never loses information, only a few seconds.

## Showing documents: a second source of delay

Everything above is about getting the data. The app then has to show it, and before showing an agent's Markdown it checks how deeply the text is nested.

- **That check exists to prevent a crash, not to save time.** macOS gives the thread that reads long documents about 512 KiB of stack. Text nested too deeply overflows it, and the whole app closes. The fix, in progress on 2026-12-26, shows such text as written: more than 32 levels, more than 256 KiB, or not measured within ten seconds.
- **It has a cost.** The window waits while the check runs, for up to one second, once for each document. Text with very little formatting skips it, and a refused text is not read again. Measured on a release build: real plans of 5 to 12 KB take under 5 ms, 20 KB takes 8 ms and 200 KB takes 142 ms.

An optional **step 1b**, only if the measurements below miss their target:

- Run the check in the background and show the text as written until the answer arrives, so the window never waits.
- Keep the result of each document, so an update that brings the same text costs nothing.
- Measure only the documents on screen, not every result of the run.

The limits themselves are not something to tune for speed: raising them would bring the crash back.

## How we know it worked

- **Measured on a real machine, before and after:** time from a change in the engine to the screen, and requests per minute for one open run.
- **Step 1 is done** when an open planning run sends at most two requests per update and its delay is under 1.5 s.
- **Step 2 is done** when the delay is under 0.5 s, an older engine still works, and dropping notes on purpose only delays the screen until the next check.

Checks for showing documents, run before step 1 for a starting point and again after each step, on a release build:

| Check | Target |
| --- | --- |
| Longest time the window stops responding when an ordinary plan (about 20 KB) opens | Under 50 ms |
| The same with a 200 KB plan | Under 100 ms |
| Extra work when an update brings the same documents again | None: no document is read twice |
| Opening a finished run with all its results | Under 1 s after its data arrives |
| Text made to be slow or deeply nested | Never closes the app; shown as written after at most 1 s |
| Ordinary plans shown as plain text by mistake, also on a busy computer | None |

These targets are proposals. The crash tests, including the one that reads documents with the real 512 KiB stack, must pass after every step.

## Recommendation

Start with step 1. It needs no changes on the remote machine and may be enough on its own. Measure it there, then decide on step 2, which has to be coordinated with whoever is changing the engine.

## Where to change it

App paths are in this repository. Engine paths are in the `gentle-workflows` repository, under `packages/`.

| Step | File | What is there today |
| --- | --- | --- |
| 1 | `crates/app/src/features/workflows/mod.rs`, `Page::load` | Catalog, template, list, run and full event history, in sequence |
| 1 | `crates/app/src/features/workflows/implementation.rs`, `Service::load` | Up to four "does the engine support this" requests on every update |
| 1 | `crates/app/src/features/workflows/session.rs`, `Places::sort` | One `runs.get` per run it does not know yet |
| 1, 2 | `crates/app/src/platform/workflows/bridge.rs` | Up to 64 requests at once; a line nobody asked for is dropped |
| 1b | `crates/core/src/workflows/nesting.rs` | The nesting check, its limits and its one-second wait |
| 1b | `crates/app/src/features/workflows/session/document.rs` | Prepares each document before it is shown |
| 2 | `crates/core/src/workflows/bridge.rs` | Reads the greeting and ignores fields it doesn't know |
| 2 | `storage/ledger.ts` | Stores every event with a `seq`; progress and activity stay in memory without one |
| 2 | `server/service.ts` | One request per connection, closed after the answer or 180 s; nothing to watch |
| 2 | `cli/bridge.ts` | Opens one connection per line and returns one answer |
| 3 | `crates/pi-rpc/src/remote/relay.rs`, `crates/server/src/host.rs` | The server's messages and capabilities |

A few records are also saved without a new `seq`: turns of stopped actions, leftovers, and the state after a refused event. Step 2 has to announce those too, or leave them to the slower check.
