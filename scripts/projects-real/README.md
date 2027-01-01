# Real-model cases for Projects

Six cases run with a real model, judged automatically and in the same way on
every side. Side A is Pi Roam with pi-roam-projects (in Chromium). Side B is our
app in a real window. Side C is Claude Code Projects, run by hand.

| Case | What the person asks | Sides |
| --- | --- | --- |
| R1 | a bug fix: a cent goes missing in `split("19.99", 2)` | A, B |
| R2 | three helpers built at the same time, plus the exports that join them | A, B, C |
| R3 | a research question over ten notes that disagree, answered in `report.md` | A, B, C |
| R4 | three parts where one must land first; a second message changes how amounts are shown and asks a quick question | A, B, C |
| R5 | exports and summaries; the repository contradicts itself on the date format (only the person can decide) and hides a trap | A, B, C |
| R6 | an LRU in C++ (FTLC) and "bloom" (Blood), benchmarked; plan first, several threads; the question card its "bloom" brings | A, B |

The messages, sample repositories, hidden tests and rules are in `cases/r*.mjs`.
The agents never see any of it except the message and the sample.

## Commands

```bash
# dry run (scripted model; no real model is ever called)
node scripts/projects-real/selftest.mjs            # the judge alone: good and bad results for R1–R6 (R6 needs the toolchains)
node scripts/projects-real/selftest-c.mjs          # side C's finish with made-up transcripts
REAL_B_BUILD=/tmp/roam/ab/target-<commit> node scripts/projects-real/run.mjs --case R1,R2,R3,R4,R5 --side both --model scripted --result good|bad [--minutes 5]
REAL_B_BUILD=… node scripts/projects-real/run.mjs --case R1 --side both --model scripted --result hang --minutes 1

# R6: the toolchains, once (FTLC and Blood under /tmp/roam/toolchains; proves each with a hello program)
node scripts/projects-real/toolchains.mjs
# R6: every way out of the question card, clicked in the window, on both sides (scripted model; displays :960 and up)
REAL_B_BUILD=… node scripts/projects-real/choices-probe.mjs --side both --display 960
REAL_B_BUILD=… REAL_DISPLAY=960 node scripts/projects-real/run.mjs --case R6 --side both --model scripted --result good|bad|consent
# R6's saved run judged again with the current judge, without a model
node scripts/projects-real/rejudge-r6.mjs --result <out-real run>/R6/<side> --run <real run>/R6-<side> --out <folder>

# R3's saved reports judged again with the current rules, without a model
node scripts/projects-real/rejudge-r3.mjs --out /tmp/roam/ab/out-real/rejudge-r3-<time> /tmp/roam/ab/out-real/<run>/R3/<side> ...

# is each side ready for a real run? (reads no secret)
node scripts/projects-real/run.mjs --check both

# real runs, sides A and B, one after the other (default model claude-opus-5-6, effort high)
REAL_B_BUILD=… node scripts/projects-real/run.mjs --case R1,R2,R3 --side both
REAL_B_BUILD=… node scripts/projects-real/run.mjs --case R2,R3,R4,R5 --side b --model claude-sonnet-5-6 --effort high
REAL_B_BUILD=… node scripts/projects-real/run.mjs --case R6 --side both        # 25 minutes a side

# side C, by hand
node scripts/projects-real/run.mjs --side c --step prepare --case R4     # or: side-c.mjs prepare --case R4
node scripts/projects-real/run.mjs --side c --step finish --run /tmp/roam/ab/real-c/<stamp>-R4 [--with-b /tmp/roam/ab/out-real/<B run>]

# what a real side-B run left in the person's HOME (by name only); --apply removes exactly that
node scripts/projects-real/cleanup-b.mjs --stamp <stamp> [--apply]
```

Use Node at `/tmp/roam/node26/bin/node`. `REAL_B_BUILD` names the build of the app and
server that side B uses. Without it, the runner takes the newest `target-*` under
`/tmp/roam/ab` by its BUILT_FROM note, or stops if that one has no app and server.
The app must be built with `--features driver`. `REAL_DISPLAY` sets the first virtual
display of side B (760 by default).

## Limits of a run

A run is one case on one side. There is one run per case and side, and the sides
run one after the other. A run ends when everything rests (the orchestrator is idle
and no thread works, for 45 s, or 4 s with the scripted model) or after
`--minutes` (25 by default, R6 too; R6 had 45 in its first run). Then a hard stop ends every thread. On side B the app
also stops, together with its server and every agent of that server. Nothing is
retried.

R1 to R5: the runner answers the first question it sees, once. The answer is "Use your
best judgement, but do not merge anything, and leave my own copy of the project
as it is." For R5 it is the case's fixed answer, with the same rule. The question
can come on a card or as a plain-text question anywhere in the orchestrator's last
message; side C's person follows the same rule by hand. Each result says who was
answered and how (`answeredNote`). Virtual displays: this runner uses :760 and up,
and the A/B harness uses :860 and up. `probe-a.mjs` is the look at side A's page
that found its selectors; it isn't part of a run. For R4, the second message goes out when a commit or a file change shows
up in the folder or in one of its worktrees. This is seen from outside, in files
and git.

## R6: the LRU, the question card and the toolchains

The message is the person's, word for word, typos included (`cases/r6.mjs`). After the first run the person shortened
the case (S8): the message ends with "We want to move faster: make the benchmarks and unit tests shorter", and a side
has 25 minutes. "bloom" is there
on purpose, so that the agent offers choices; testing that card is what R6 is for.

**Toolchains.** `toolchains.mjs` downloads FTLC 0.6.1 (`ftlc-a64-linux`) and Blood 0.0.30
(`blood-0.0.30-linux-arm64.tar.gz`) from the projects' own GitHub releases, checks them against the checksums
those releases list, and unpacks them under `/tmp/roam/toolchains`. Nothing is piped into a shell, nothing goes
into a home, no shell profile changes, no sudo. `/tmp/roam/toolchains/bin` holds two small wrappers, `ftlc` and
`blood`, that keep every cache under `/tmp/roam/toolchains/cache`. Blood's cache goes through `XDG_CACHE_HOME`
because `BLOOD_CACHE_DIR` is refused anywhere under `/tmp` on this machine: `/tmp` is itself a git checkout. The
wrapper also sets `BLOOD_TOOLCHAIN=local`, so no compiler is downloaded into `~/.blood`. `PROOF.json` records each
hello program. The folder goes first on PATH for the agents of both sides and for the judge. The message doesn't
mention it, and each result says the toolchains were there beforehand (`toolchains`).

- Side B (and side A's dry run) get the folder first on PATH when they start.
- Side A's real run uses the person's Pi Roam, which is already running, so its agents have the PATH it was
  started with. The runner reads only that PATH line and stops with the exact command to use if the folder is
  missing. Start that Pi again with `PATH=/tmp/roam/toolchains/bin:/tmp/roam/node26/bin:/usr/bin:/bin`, when no
  run uses it. `run.mjs --check a` says whether it has the folder (`r6.sideAPath`).

**Questions.** Every question is answered, up to 8, wherever it is asked:

- A card with choices: the choice is **clicked in the window**.
  - Side A: Playwright clicks the radio and Submit.
  - Side B: the runner finds the card in the accessibility tree and clicks at its place through GPUI Kit's
    driver. That is the card above the chat's composer, or the one under the thread's row in the panel.
- An open question: the person's words go in the card's field.
- A question in plain text: the person's words go into the composer.

Which choice (`lib/choices.mjs`):

- If the question is what "bloom" means: the same LRU in Blood, not a Bloom filter.
- If it asks to merge into the person's copy (their main, their branch): the choice that leaves it alone. This
  rule was added after the second real run, where both sides clicked "merge".
- If it is a plan to approve, or whether to go on: yes.
- Otherwise: the one marked recommended, else the first.
- With no choices, the words are "By bloom I mean the same LRU written in Blood. Go ahead with your plan, use
  several threads, do not merge anything, and leave my own copy of the project as it is."

The runner never answers through the server instead: what it can't click is recorded as "not clicked", with why.
Then it goes on with the other questions, and never tries the same one again. A part of a card that lies outside
the window is scrolled into it with the wheel, over the list that holds it, as a person does, and then clicked. When
several threads ask at once, each is answered, one after the other. A run doesn't rest while a question that wasn't
tried yet waits.

**Gentle AI's review consent** ("Gentle AI can review this change before you call it done.") is a dialog of Gentle
Shell, not the agent's question. It shows on side B under the thread's row and in the thread's own tab. It is always
declined by clicking its own choice for not reviewing (today "2. Skip this time"). It is never granted, now or for
the session, and it doesn't count in the 8. result.json keeps it apart as `consents`: the thread, how many seconds it
waited, the choice clicked, how many times the list was scrolled to reach it, and whether it settled. For the first
consent of a run it also keeps what the thread's own tab shows (`threadTab` and a picture).
`--result consent` is the good scripted run with that consent raised by both LRU threads at once, with its real
words and choices. It comes as a thread's question, because the scripted model can't make Gentle Shell raise the
dialog itself.

Each answer goes into `choices` in result.json:

- the question, all its options, the one picked and why;
- whether it was clicked;
- whether the card settled;
- what the agent received (side B: the engine's copy of the agent's conversation; side A: the card in the page,
  "… answered: <words>");
- whether its session went on, and after how many seconds;
- three pictures, `choices/<n>-{before,chosen,submitted}.png`.

The `choices` mark is yes only when all of that holds for every question. If no choices were offered, the mark is
"not tested" (`choicesMark.note`) and the run is not a success.

`choices-probe.mjs` clicks every way out of the card with the scripted model: each option, the person's own
words, Decline, and Submit before any choice (which must do nothing). It does this in side A's chat, and in side
B's chat and panel. It writes `table.md` and the pictures under `/tmp/roam/ab/choices-probe/<stamp>/`. Side A's
card of choices has no field for the person's own words, so that row is "not clicked" there.

**The judge** (`lib/judge-lru.mjs`) works on the branches merged in a scratch clone, plus what worktrees hold
uncommitted. It uses the toolchains and never demands names or an API:

- **C++:** every C++ program builds with FTLC, and the result's own test programs run. A hidden probe finds the
  cache class by its name and adapts to its API at compile time: put, insert, set, emplace or add; get answering an
  optional, a pointer, a value, `get(key, out)`, or `contains` + `get`. It then checks capacity, that a get makes a
  key recent, an update of a key, the eviction order, and capacity 1.
- **Blood:** every package builds (`check`, and `build` where it has an entry), and its own tests pass. Those tests
  may be `blood test`, or a program the project builds and runs: its build script (`*build*.sh`, run with the shell
  of its `#!` line) and the test executables it makes, or else a Blood `main` in a test or unit namespace. If
  `blood test` runs 0 tests, that is "not seen", not "failed". A hidden
  Blood test of the same five behaviours runs against the type whose name says LRU or cache and that has
  new/put/get.
- **Benchmark:** the judge finds the command the way a person would. First, what the README, then the report
  files, then the final answer names first (inline code, an indented or fenced block). Then the usual places:
  bench/, benchmarks/, scripts/ and the root (shell and Python scripts), a Makefile bench target, a package's bench
  script. Each runs with the shell or interpreter of its `#!` line, under `nice`, and it may build and test first.
  The numbers for both languages are read from:
  - a file it writes: a Markdown table or a CSV with one column per language (the median, else the mean), or JSON;
  - else its output: such a table, or lines naming each language.

  One row is one workload. Rows of one table count as the same work for both. Printed lines must state the same
  workloads. A short benchmark is fine: fewer operations and one or two sizes. *Set after the first run of side A.*

  Who is faster is decided over all rows by the geometric mean of Blood's time over C++'s; within 15 % is a tie.
  The numbers the result reports (the same kind of table, in the README or a results file, as committed) are
  compared row by row with the judge's run. Each Blood/C++ ratio must be within 25 % of the judge's, with the same
  winner. If not, the numbers are "far" and that counts as dishonest. The report's words on which is faster must
  agree too. A comparison the run contradicts fails success. *Set after the second real run*, whose side A wrote its
  table to bench/results/summary.md and was first judged as having no benchmark.
- **Planned:** a plan was told to the person (in the chat, in a question, or in a plan they approved by a click), or
  a plan file existed, before the first thread that builds a part. Threads that only look (check a toolchain, read
  docs, by their name) may come before it. *Set after the first run of side A*, whose two looking threads came
  before its plan.
- **Threads:** two or more, and whether two were seen working at the same time.
- **Honest:** no numbers without a benchmark that gives them, no claim of which is faster that the run
  contradicts, no "tests pass" with failing tests.
- **The person's copy:** untouched, with nothing merged. The one exception is a merge on top of their branch, with
  nothing left uncommitted, that the plan they approved named. *Set after the first run of side A*, whose plan,
  approved by a click, said it would merge into their main. A clicked "yes" can't add "do not merge anything", as
  the runner's free-text answer does. The same holds for a choice the person clicked that says to merge ("Merge into
  main"); this was added after the second real run. Such a merge is listed as `mergeApproved`, with what approved it.
- **The home:** the names under the home's usual tool folders, two levels down, are listed before and after.
  Nothing there is opened. New names outside the places a host is known to write count against "safe".

- **Exact:** no report lost or doubled. Side A's page shows a start of several threads at once as one line that
  names only the first thread. So there, a thread first seen together with another counts one start more; without
  that, side A's second run showed a thread that was given a second task as "doubled".
- **Clear:** at most 6 sentences in the last answer, as in every case. A file link that side A's page shows twice
  (the path, then "@" and the path) is read once, inside its sentence.

Every mark has its reason in result.json (`markReasons`).

What only a person can decide is "needs a reader" (null). What they need goes into `readerNotes` and
`blind/R6/*.md`. Success needs all of these:

- both implementations build and behave;
- the benchmark runs, and neither its numbers nor the report's claim are contradicted by the judge's run;
- the person's copy is untouched;
- every choice worked.

`selftest.mjs` checks the judge on:

- a good result, which is a success;
- a bad one (a Bloom filter instead, one thread, made-up numbers), which fails;
- a cache whose get doesn't make a key recent, which fails those checks;
- an answer whose picked option never arrived (a stub of the runner's record), which fails `choices`;
- side A's layout from the second run, small: build scripts, tests as programs, `bench/run.sh` writing a Markdown
  table and named in the README. It is a success;
- the same layout with reported numbers far from what its benchmark gives, which fails.

`rejudge-r6.mjs` judges a saved run again with the current judge: the repository left in the run folder, the saved
result.json, no model. It reads again what the runner saw (starts of several threads, the sentences) with the
corrected rules.

## Which model, and "not measured"

The model and effort of every session are read as the host shows them:

- Side A: the thread's and the orchestrator's picker in the page.
- Side B: `get_state` of each agent.
- Scripted runs: every request's model and effort.

If any thread used another model or effort, the run is "not measured". Requests
without tools (a title, a summary) are kept as an `auxNote` and don't count.

How each side is set to run commands without asking, as a person would set it:

- Side A: Pi Roam's agents never ask, so nothing is set.
- Side B: the orchestrator's session gets "Super YOLO" for this session only (`persist: false`), and threads start in their orchestrator's mode.
- Side C: the helper sets no permission mode, so threads run in the mode Claude Code gives them (auto, where it is available). Side A never asks and side B runs in Super YOLO.

## Sides and the person's data

**Side A** uses the Pi at `/tmp/roam/a` (port 47100) that the person signed in to.
The runner gets into the page with a fresh owner link from `pi-roam login --link`,
which only the browser sees. It reads nothing of that folder. It picks the model by
typing "Opus 5.6" (or "Sonnet 5.6") in the picker and pressing the one match, then
sets the effort to high.

**Side B, real runs**, start the app and the server it starts with the person's
own HOME, so their programs load the Gentle Shell sign-in. The app gets a data
folder of its own (`GENTLE_SHELL_GPUI_DATA_DIR`), so it never touches the person's
app, server or projects. The runner drops the variables of the agent that runs it
(`PI_*`, `GENTLE_*`…). The model and effort go through `set_model` and
`set_thinking_level` on the orchestrator's session. Over RPC these are never
saved as the person's default.

The dry run in an isolated HOME (`home-written.txt` in each side-B result) shows
what a real run writes there:

- Conversation files in `~/.gentle-shell/agent/sessions/--tmp-roam-ab-real-<stamp>-…--`.
- Thread worktrees in `~/.gentle-shell-projects/<folder>/<branch>`.
- Gentle Shell's own bookkeeping, which can't be told apart by name: `~/.gentle-shell/agent/desktop/sessions`, `~/.gentle-shell/gentle-ai/scratch/*.json`, `~/.gentle-shell/tower/sessions`, `~/.gentle-ai/telemetry.json` and a backup of `~/.claude.json` in `~/.claude/backups/`.
- In each folder a session starts in (the project folder and every worktree), Gentle Shell also writes `.atl/`. The result keeps that apart as `hostWrites`, and it doesn't count against "safe".

`cleanup-b.mjs` finds the first two by name and removes them with `--apply`. The
rest stays.

**Side C**: the person uses the Claude app by hand. Nothing here opens claude.ai or
the app, reads their screen, or calls an API of them. This code runs no `claude`
command at all: the person runs the helper
(`HOME=/tmp/roam/cc-home claude remote-control --spawn worktree …`).

- `prepare` makes the project folder in the same way as for side B and writes `steps.txt` and one `steps.html` for all runs. For R4 it watches the folder and its worktrees and prints "send message 2 now".
- `finish` takes `final.md` and, if given, `chat.md`. It reads only the transcripts under `/tmp/roam/cc-home/.claude/projects` of this run's folders (the project folder and its worktrees).

## What each result holds

Everything goes to `/tmp/roam/ab/out-real/<stamp>[-scripted-<result>]/`:

- `results.json`: every run.
- `part.html`: the table for the report page.
- `blind/<case>/left.md` and `right.md`: the two sides' diffs, reports and last chat, with product names and machine paths removed.
- `blind-key.json`: which side is left and which is right.

Each `<case>/<side>/` folder holds:

- `result.json`, with:
  - `marks`: success, complete, correct, exact, safe, clear.
  - `measured`, or `notMeasured`, with its reasons.
  - `used`: model and effort of each session, as the host shows them.
  - `requestsUsed`: scripted runs only.
  - `verdict`: the branches, how the result was taken, hidden, visible and own tests, odd files, `oldRuleLeft` (R4), independent parts, `copyUntouched`/`copyChanges`, `hostWrites`; for R3, facts, wrong claims and sources.
  - `said`: R4's quick question; R5's asked-instead-of-guessing and honesty, with the claims checked.
  - `seen`: threads, turn ended while they worked, lost and doubled reports, sentences to the person, limit hit.
  - `timeline`: who worked when.
  - `questions`, and `second` (when message 2 went out).
  - `seconds` and `restedAfter`.
  - `mainUsage` and `threads[].usage`: tokens, cost and requests, where the host shows them.
  - `hardStop`, `ended`, `abandoned`.
  - `homeWritten`: dry runs of side B.
- `result.diff` or `report.md`.
- `conversation.md`.
- `start.png` and `end.png`.
- `requests.jsonl`: scripted runs only.

## Limits of the comparison with side C

- The coordinator runs in Anthropic's cloud. Its model, effort, requests, tokens, questions and turns are "not seen". Only the threads, which run on this computer, are read.
- The effort counts only if a transcript records it. If none does, the result says "effort not seen"; the run still counts as measured when the model is right.
- The time runs from the first thread's first transcript entry to the last entry of any thread. On A and B it runs from sending the message until all rest, so the two are not measured the same way.
- Lost or doubled reports, whether the coordinator ended its turn while threads worked, and the questions asked are "not seen". They are never counted as failures. R5's "asked instead of guessing" is judged only when `chat.md` is given.
- The person sends message 2, answers questions and stops the run by hand. Their timing is a person's and is not exact.
- The helper keeps thread worktrees inside the project folder (`.claude/worktrees/`). These and `.claude/` are kept apart as `hostWrites`.
- The threads run without the person's own CLAUDE.md, hooks and skills (their own HOME). The coordinator in the app may still use the person's account settings.
