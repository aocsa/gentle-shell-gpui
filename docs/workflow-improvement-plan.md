# Workflow sessions: harder A/B cases and improvement plan

Status: proposed on 2026-12-26, nothing here is built. It compares this app (commit `6ce3b22e`, engine `aecd04d`) with AI Helper, from the source of both, a look at AI Helper's screens and two A/B series.

**In short:** the results of both apps are about equally good, so the next gains are in daily use. Do these four first: make every text copyable, retry unreadable answers automatically, tell the person when a run needs them, and show time and cost. Measure with person tasks, not only with graded answers.

## What the first two series could not show

- The cases were easy: small projects of 3 to 6 files, and both apps scored about 90 out of 100.
- Each case ran once.
- They drove the engines, not the screens. They say nothing about clicks, reading, copying or finding your way back.

## Part 1. Harder A/B cases

### A. Quality on harder work

Run by the kit (`workflow-ab-kit`), three times each, graded blind.

| Case | Size | What it tests |
| --- | --- | --- |
| `plan-second-worker` | 20 files | Finding the hidden risk: two workers taking the same job |
| `plan-webhook-retry` | 16 files | Failure rules: order, repeats, when to give up |
| `plan-partial-refund` | 19 files | Money, rounding and rules that touch many places |
| `review-route-permissions` | 31 files | One wrong permission in a large, tidy change |
| `review-cart-stock` | 32 files | A concurrency defect described as a speed-up |
| `review-invoice-totals` | 39 files | A small arithmetic difference in a big move |
| Build of `plan-partial-refund` | several phases | Whether a longer build stays on plan. Needs its own hidden checks |

The cases exist and have not been run in either app. The three reviews need one test pull request each.

**Cost:** AI Helper cost $2.40 to $3.30 for each small plan, $4.50 for a small build and about $1.10 for a small review. Expect $75 or more for its side of this table, and an unknown amount for ours, which reports none.

### B. Daily use of the screens

The same nine tasks in both apps. Count clicks, typed words, seconds and dead ends (going somewhere and having to come back). Most of them can reuse runs that already exist.

| # | Task | What we want to learn |
| --- | --- | --- |
| U1 | Copy the goal, one answer, one plan section, a file path, a command, an error and the run id into another app | Is everything copyable, and how many steps does it take? |
| U2 | Two runs in two projects. One starts waiting while you work elsewhere | How long until you notice? |
| U3 | Leave with three questions open, come back later and answer them | Is anything lost? Is it clear what is missing? |
| U4 | Read an eight-section plan, find one decision, ask to change only that, then see what changed | Finding, asking for a change, trusting the result |
| U5 | During a build with several phases: say what runs now, for how long and at what cost. Then stop it, correct it and go on | Control while agents work |
| U6 | Break it: cut the connection, restart the service, get an unreadable answer | Is it clear what happened and what to do? |
| U7 | Review a 30-file change: correct two comments, drop three, send the rest to be fixed, check the fix | Whole review loop |
| U8 | Open yesterday's run: what was decided, what did it cost, what is next? | Taking work up again |
| U9 | One real task from plan to reviewed code, in a project you know | Everything together, judged by the person who owns the project |

U1 to U8 can be driven by a script or an agent in both apps, so they can be repeated after each change. U9 needs you.

**After each task, write one line:** which app was better, why, and what to change. That list decides the order of the plan below.

## Part 2. Where we stand

| | This app | AI Helper |
| --- | --- | --- |
| Copy | Only text that looks like Markdown, and a few buttons | Almost nothing. Some titles can't even be selected |
| Unreadable model answer | The plan stops until you press Retry. Builds already retry | A failed agent also stops and asks |
| Told that a run needs you | A mark on the tab, not for paused, failed or finished runs. No sound or notification | A red number in the app. Nothing outside it |
| What agents do now | The last six file reads, a count of turns | Live text, tool calls and a list of agents |
| Time | Not shown | Only for finished turns |
| Cost | Not shown | Live estimate, budget bar, cost per agent |
| Correct a run while it works | No | Yes, in a chat box, without stopping it |
| Ask for changes to a plan | Only when it waits for approval, for the whole plan | At any time, for one section or all of it, and by editing the text |
| What changed between versions | No | No |
| Save or share a plan | Save the sections to a folder | No |
| Build progress | A list in text, tests with output | Stage and round, no list of tasks |
| Reading a change | Plain colored text in pages | File list, side by side, "Viewed" marks |
| Moving between review comments | No | Next and previous |
| Models | Shown, changeable only for reviewers | Model and effort for every role |
| Connection lost, restart | Recovers by itself, never sends twice | Recovers, asks before going on |
| Remote machines | Built in, project folders and files follow the tab | Built in |

**Not worth copying from AI Helper:** 10 to 11 px text, details that exist only in a tooltip, notices that vanish on refresh, and separate views for the run, its plan and its review. Our single conversation is easier to follow.

## Part 3. The plan

Each step says what it touches. "Engine" means a change in `gentle-workflows` and an update on each machine.

### Phase 1. Nothing gets in your way

1. **Every text can be copied.** *(app)*
   - Any text in a workflow tab can be selected: goal, answers, questions, option cards, step names, errors, notices, comments, paths and details.
   - Right-click gives **Copy**, and **Copy all** for the whole block. Each message and document shows a Copy button on hover, as in chats.
   - A folded document copies whole, a diff copies without its `+` and `-`, and details copy the full commit and the run id.
   - Done when a test walks through every text of each of the six workflows and finds none that can't be copied.
   - Built as one shared piece, so new screens get it for free. Agent text stays harmless: copying never opens or runs anything.
2. **Retry an unreadable answer once, by itself.** *(engine)* The plan says that it is trying again and why. If the second one fails too, it stops as today. It stopped two of our three plans.
3. **Tell me when a run needs me.** *(app)* The notification and sound that chats have, also for runs that paused, failed or finished. The mark on the tab says which. One notification for each event, and none while you are looking at the tab.
4. **Time.** *(app)* How long the current step has been running, and how long each finished step took.

### Phase 2. See and steer the work

5. **Cost.** *(engine and app)* Per run, per step and per agent, with a limit that pauses and asks. First check that Pi reports it: we have not confirmed that.
6. **What agents are doing.** *(app first, then engine)* A list of agents with their state, current tool and time. The engine already sends part of this. Live text needs a change in how it reads Pi.
7. **Correct a run while it works.** *(engine and app)* "Tell the agents…" in the box below, delivered at the next safe point. It never answers a pending question by mistake, and it looks different from "Ask on the side", which changes nothing.
8. **A board for builds.** *(app)* Phases and tasks with their state, time, tests and output, in the progress panel.

### Phase 3. Work with the results

9. **Plans you can work on.** *(engine and app)* Ask for a change on a selected passage or section, see what changed since the last version, and search. Mentioned files open, and diagrams are drawn instead of listed.
10. **Reading changes and reviews.** *(app)* Use the app's own diff viewer: file list, side by side, comments on lines, next and previous comment.
11. **Starting a run.** *(app, some engine)* Model and effort for each role, a goal draft that survives a restart, attached files, and a check of sign-in before paying for anything.
12. **Following a pull request.** *(engine and app)* New commits, replies and checks. The largest step; decide after U7.

## Order of work

1. Do U1 to U8 once in both apps, as a starting point. This is mostly free.
2. Build phase 1. It needs no more study.
3. Repeat U1, U2, U3, U6 and U8.
4. Run the quality cases (A) once phase 1 is in, so automatic retries don't distort them.
5. Decide phases 2 and 3 from what the tasks showed.

## How we know it worked

| Measure | Now | Goal |
| --- | --- | --- |
| Texts in a workflow tab that can't be copied | Most that aren't Markdown | None |
| Plans that stop because of an unreadable answer | 2 of 3 | Fewer than 1 in 20 |
| Time until you notice a waiting run while in another app | Until you look | Under 10 seconds |
| Steps to say what runs, for how long and at what cost | Not possible | One look |
| Clicks and dead ends in U1 to U8 | To be measured | No worse than AI Helper in any task |

## Decisions for the owner

- **Phase 1 now, or after the starting measurements?** Recommended: measure first. It is short, and otherwise there is no "before".
- **Should the engine work happen here?** Another session also changes `gentle-workflows`. Recommended: a separate branch, as for `feat/watch`.
- **A spending limit for the quality cases.** Recommended: $100 for AI Helper's side, asked again before going over.
