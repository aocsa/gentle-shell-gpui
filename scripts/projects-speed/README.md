# Small tasks: done by the orchestrator itself or in a thread? (S9, S10)

**Answer:** for short work, the orchestrator itself is 1.5 to 4.5 times faster than a thread and costs about a third or less. What counts is the agent's own work: a long test in the background leaves it free. Threads stay right for bigger pieces that run side by side (R6, the LRU case).

## Results

Real runs with Opus 5.6 at high effort, our side only, three per cell. Seconds until all rested, without waits on the runner: median (range).

| Scenario | Before (T): all in threads | New rule | All in the main session (I) |
| --- | --- | --- | --- |
| One small task | 46 (40–51), $0.68 | **13 (11–15), $0.19** | 13 (12–15), $0.19 |
| Three tiny tasks asked together | 99 (56–112), $1.21 | **22 (18–26), $0.24** | 23 (22–24), $0.25 |
| A small task during a longer one | 124 (122–125), $1.23 | **79 (77–79), $0.42** | 79 (79–80), $0.42 |

The hidden tests passed and the person's copy stayed untouched in all 30 runs of this table. First words to the person: 9 to 18 s before, 3 to 4 s with the new rule. A quick question in the middle waited 3 s before, 1 s with it.

The new rule grew in steps. The third row first took 165 s (114–217): the small task and the longer one each went to a thread, and in one run Gentle Shell's own verifier took 90 s. Since the longer one was 25 s of work and a 40 s test, the rule now counts the agent's own work only (cf6b8e1c), and that row was measured again. The first two rows were measured with 21c129ec.

What the numbers don't show: three runs can't tell small differences apart; the verifier that Gentle Shell starts by itself makes single runs up to 110 s longer (two of the three 'before' runs with three tasks had it, the one without took 56 s); bigger tasks weren't measured here; one computer, one model. One run of the third row was stopped too early by the runner, which took an agent waiting for its background test for a finished one; it was repeated (speed-mix2), and the runner now waits longer.

Data: `/tmp/roam/ab/out-speed/speed-real` (27 runs) and `speed-mix2` (3 runs).

## Part 1: where a thread's extra time goes

Source: the conversation files of the saved runs (one clock, every entry timed), read with `explain.mjs`. Zero is
the person's message in the orchestrator's file. The `app.log` of these runs holds only two Mesa lines and
`server.log` one line, so neither has timing. The runner's "rested" numbers are rounded up to its 10 s poll.

**R2, three helpers.** Inline (out-real/opus-R2-R3): done at 21.6 s. That is a look at the repo (5.0 s), writing and
testing (13.4 s) and the final words (3.1 s). With a thread (out-real/opus-second): the final words come at 62.1 s.

| Part | s | Note |
| --- | --- | --- |
| orchestrator writes the brief | 8.1 | 969 tokens out; inline's first turn took 4.9 s for 489 |
| thread process start (start_thread → first request) | 1.4 | |
| thread's first request writes its prompt cache again | 3.1 | about 25k tokens |
| thread compares its worktree with the person's copy | 3.6 | make_worktree itself takes 0.1 s |
| the work | 24.1 | 3007 tokens out, test first; inline took 13.4 s for 1790 |
| commit | 3.1 | inline didn't commit: it wrote into the person's copy |
| review assessment and progress note | 3.7 | gentle_review assess, project_note |
| the thread's report | 7.2 | 844 tokens; the relay itself takes 0.1 s |
| orchestrator checks the branch | 2.8 | |
| orchestrator's own summary | 4.6 | 472 tokens |

After that it asked whether to merge, in plain text. The runner's poll took 10 s to answer, and the turn that
followed took 5.2 s. So of the runner's 82 s against 30 s: about 40 s is the thread path, about 15 s is the question
(it asked because a branch now existed) and about 10 s is polling.

**R3, research.** Inline (out-real/opus-R3): 17.5 s. With a thread (out-real/opus-second): 51.1 s. That is the brief
(10.7 s, 1186 tokens), the start (1.3 s), the thread (29.1 s: a cold first request 2.5, reading 2.6, writing 12.9,
re-checking quotes 3.8, the report 7.2) and the orchestrator (9.9 s: check 2.4, resolving the thread 2.4, summary 5.1).

**R1 (thread only).** Of the 175 s the thread took before its report, 126 s went to Gentle Shell's own
"Verification reminder" after the thread declared a risk: an independent verifier subagent ran for 109 s, with about
17 s of turns around it. An orchestrator can't start subagents; a thread can.

**What a thread does better.** The first word to the person comes sooner (R2: 10.4 s against 21.6; R3: 12.5 against
17.5), because the orchestrator answers while the thread works.

**What could be cut without changing where the work runs** (seconds per small task):

| Cut | s |
| --- | --- |
| a shorter brief | 3–6 |
| a process and prompt started ahead | 1.3 + about 2 |
| make_worktree answering the base and dirty state itself, so the thread skips its comparing turn | about 3.5 |
| a short report, passed on as it is, instead of checking it again and summing it up twice | 5–8 |
| no review assessment or notes on tiny threads | about 3 |
| no verifier reminder on threads | up to 110 (Gentle Shell's harness) |

Together that is about 15–20 s of the 35–40 s extra. What stays is a second agent reading the context again, and
the handoff of the report.

## Part 2: the measure

Policies, one build each (`--builds`):

- **T:** today's build (`/tmp/roam/ab/target-last`, cc8a65da), no instruction.
- **N:** the new build, no instruction.
- **I:** the new build. The project's instructions (the person's words, sent as the Context tab sends them,
  `project_edit` `do: instructions`) tell it to do everything itself in a worktree of its own (`INSTRUCTIONS` in
  `run.mjs`).

Scenarios (`scenarios.mjs`): small Node repos with hidden tests.

| Scenario | What is asked |
| --- | --- |
| S-one | `clamp` and its test |
| S-three | three independent small changes, in one message |
| S-mix | CSV export (several files, a 40 s suite); then, once work shows, a small fix; 15 s later, a quick question |

Each run:

- Model: Opus 5.6 at high effort.
- At most 10 minutes. The run ends when everything has rested for 30 s.
- Runs go in a rotated order (`plan.json`), so no policy always comes first.
- Questions get scripts/projects-real's one answer ("… do not merge anything …"), at most 3.

Per run (`result.json`, a row in `rows.jsonl`), from the conversation files and git:

- `right`: seconds until the hidden tests first pass on the branches as they stood at a commit's time.
- `rested`: the last entry of any session.
- `restedWithoutWaits`: the same, minus the time the agents waited on the runner's answer (ask-to-merge and its
  polling).
- `firstWord`: the orchestrator's first message of at least 3 words.
- `quickWait`: from the quick question to the first answer holding the fact.
- Tokens and cost, for the orchestrator and for the threads.
- The hidden tests, and whether the person's copy is untouched.
- Threads started, and whether the orchestrator worked itself.
- `fitsRule`: whether the placement fits the rule "one short task and nothing else going on → itself; else
  threads".
- The load average at the start and at the end.

A run is "not measured" if any of these holds:

- it failed;
- it hit the limit;
- a session ran another model or effort;
- for I, it started a thread or didn't work in a worktree of its own.

```bash
node scripts/projects-speed/explain.mjs /tmp/roam/ab/out-real/opus-second/R2/b      # part 1
node scripts/projects-speed/run.mjs --model scripted --only S-mix:I:1                # rehearsal
node scripts/projects-speed/run.mjs --builds T=/tmp/roam/ab/target-last,N=<new>,I=<new> --stamp speed-real
node scripts/projects-speed/summarize.mjs /tmp/roam/ab/out-speed/speed-real
node scripts/projects-real/cleanup-b.mjs --stamp speed-real                           # what the runs left in HOME
```

## Options

Chosen by the person: the dynamic rule (C) with quicker threads (D), widened twice by what the numbers showed: a few tiny tasks together, and a long test or build in the background.

| Option | One small | Three tiny | Small during longer | Person's wait | Risk to the person's copy |
| --- | --- | --- | --- | --- | --- |
| A. All in threads (before) | 46 s | 99 s | 124 s | short | none seen |
| B. All in the main session | 13 s | 23 s | 79 s | short here; long for bigger work | the engine refuses `edit` and `write` there; `bash` can't be guarded |
| **C and D. Dynamic, quicker threads (built)** | **13 s** | **22 s** | **79 s** | short | as B |

## Limits

- Three repeats show a median and a range, not a spread you can trust. A difference smaller than the range isn't
  shown to exist.
- The scenarios are small Node repos; big repositories and slow setups aren't covered.
- Times come from the entries' end stamps. The person sees streamed words up to a few seconds earlier.
- The cost of Gentle Shell's verifier subagents isn't in the session stats; only their count and seconds are.
