// Scores a run's saved results again, after the scorecard or a case's own
// declarations changed while the run went on: every run's checks, as saved,
// are judged anew where a case now says why (its `copyChanges`, its `silent`
// threads) or where a named amendment below says the harness misread a block.
// Each change is listed with its reason, in the results and on the page.
//
//   node scripts/projects-ab/rescore.mjs <output-folder> [page.html] [folders of entries run again…]
//
// Entries run again (their whole rows, every run) take the place of the first ones; the page says so.
import { copyFileSync, existsSync, readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { CASES } from "./cases/index.mjs";
import { marksOf } from "./lib/check.mjs";
import { HOST_WRITES, scriptWords } from "./lib/outcome.mjs";
import { compareTraces, verdictOf } from "./lib/compare.mjs";
import { scoreOf } from "./lib/score.mjs";
import { writeReport } from "./report.mjs";

/** Blocks the harness read as "other" that are the host's own way to show work or a failure, on side A's page. */
const AMENDMENTS = [
  {
    why: "Side A shows a tool's result as a row of its own (\"Started subagent Alpha, Failed\"): activity, not another kind of block",
    holds: (check) => /^the chat shows no block of another kind: "Started subagent /.test(check.what),
  },
  {
    why: "Side A says in a row of its own that a turn failed when its link closed (after a restart): the host's notice to the person",
    holds: (check) => /^the chat shows no block of another kind: "The answer failed /.test(check.what),
  },
];

/** Seen in the runs, and said so. */
const SEEN = [
  "G1: a thread's first request can carry news ahead of its task when the memory changes within the moment it starts (on side B, under load, while the engine gives the thread its model). That is the original's own order, and the thread gets both in the same request, so nothing is lost. The scripted model took such a request for the orchestrator's until it looked for the task in every message; those runs of side B are not measured, and G1 ran three times again.",
];

const kindOf = (verdict) => verdict.replace(/ \([^)]*\)/, "").replace(/ — protocol only$/, "");

/**
 * Side A's page was read, until the fix, with `innerText`, which answers all the text of an element that isn't drawn
 * and none of a row the page hasn't drawn yet (content-visibility). Traces read since say so with the fact
 * "page-reader"; in the older ones two readings are known wrong, each proved on a live page of side A, and amended:
 */
export const READER_AMENDMENTS = {
  words:
    "Side A's old reader took a report's words from under its line, where the original hides them (`.report ~ * { display: none }`, pi-roam-projects src/chat/thread-lines.module.css:98; its own test thread-lines.e2e.test.ts:250 checks they aren't visible). The pictures (A2, run 1) show only the thread's name, and the visible-only reader reads no words there on a live page (out-visible-proof, A2): the words are left out of side A's old traces.",
  answers:
    "Side A's old reader read no words in an answer the page hadn't drawn yet (rows out of sight skip their content), so side A's old traces lack answers the page shows (C4: its end.png shows Answer (10) and (11), its trace has answers up to 4). The visible-only reader reads every answer on a live page (probe of C4, G7, G18-6). Where both sides' orchestrator took as many turns and side A read fewer answers, the conversations are compared without the orchestrator's answers.",
  first:
    "Side A's old reader read no first name on a line of several threads the page hadn't drawn yet (G17: \"8 threads\" with no name, where the visible-only reader reads \"R5N1\" on a live page, probe of G17). Where side A's old trace has such a line, the lines of several threads are compared by their count only, on both sides.",
};

const hasReaderFact = (trace) => (trace.entries ?? trace).some((e) => e.type === "fact" && e.name === "page-reader");
const lastChatLines = (entries) => entries.filter((e) => e.type === "chat").at(-1)?.lines ?? [];
const mainTurns = (entries) => entries.find((e) => e.type === "turns" && e.to === "main")?.count;

/** Side A's old trace with its reports' words left out: answers the trace and whether any words were there. */
export function withoutReportWords(trace) {
  let had = false;
  const entries = (trace.entries ?? trace).map((entry) => {
    if (entry.type !== "chat" && entry.type !== "threadchat") return entry;
    return {
      ...entry,
      lines: entry.lines.map((item) => {
        if (item.kind !== "report" || !("text" in item)) return item;
        if ((item.text ?? "").trim()) had = true;
        const { text: _, ...rest } = item;
        return rest;
      }),
    };
  });
  return { trace: { ...trace, entries }, had };
}

const withoutAnswers = (trace) => ({
  ...trace,
  entries: trace.entries.map((entry, at, all) =>
    entry.type === "chat" && entry === all.filter((e) => e.type === "chat").at(-1) ? { ...entry, lines: entry.lines.filter((item) => item.kind !== "agent") } : entry,
  ),
});

const withoutFirstNames = (trace) => ({
  ...trace,
  entries: trace.entries.map((entry) =>
    entry.type === "chat" ? { ...entry, lines: entry.lines.map((item) => (item.kind === "handed" && "first" in item ? (({ first: _, ...rest }) => rest)(item) : item)) } : entry,
  ),
});

/**
 * The two traces compared, with side A's old readings amended: `notes` as compareTraces gives them, and `amended`,
 * the names of the READER_AMENDMENTS used.
 */
export function compareAmended(a, b, notes = {}) {
  const amended = [];
  if (!Array.isArray(a) && !hasReaderFact(a)) {
    const stripped = withoutReportWords(a);
    a = stripped.trace;
    if (stripped.had) amended.push("words");
    const [ea, eb] = [a.entries, b.entries ?? b];
    const fewer = lastChatLines(ea).filter((i) => i.kind === "agent").length < lastChatLines(eb).filter((i) => i.kind === "agent").length;
    if (fewer && mainTurns(ea) !== undefined && mainTurns(ea) === mainTurns(eb)) {
      a = withoutAnswers(a);
      b = withoutAnswers(Array.isArray(b) ? { entries: b } : b);
      amended.push("answers");
    }
    if (lastChatLines(a.entries).some((item) => item.kind === "handed" && "first" in item && !item.first)) {
      a = withoutFirstNames(a);
      b = withoutFirstNames(Array.isArray(b) ? { entries: b } : b);
      amended.push("first");
    }
  }
  return { diffs: compareTraces(a, b, undefined, notes), amended };
}

export function rescore(out, reruns = []) {
  const path = join(out, "results.json");
  if (!existsSync(join(out, "results.saved.json"))) copyFileSync(path, join(out, "results.saved.json"));
  // Always from the results as the run saved them, with the entries run again (their whole rows) in their place.
  const saved = JSON.parse(readFileSync(join(out, "results.saved.json"), "utf8"));
  for (const again of reruns) {
    const other = JSON.parse(readFileSync(join(again, "results.json"), "utf8"));
    for (const row of other.results) {
      const at = saved.results.findIndex((one) => one.case === row.case);
      if (at >= 0) saved.results[at] = { ...row, rerunFrom: again };
    }
  }
  const changes = [];
  /** Side A's old readings amended, by case and run (READER_AMENDMENTS). */
  const readerChanges = [];
  const judge = (id, side, result) => {
    if (id === "G1" && side === "b" && result?.notMeasured && /gate code/.test(result.failures.join(" "))) {
      result.notMeasured = "the scripted model took the thread's first request, which had news ahead of its task, for the orchestrator's (fixed; G1 ran again)";
    }
    if (!result?.checks) return;
    const spec = CASES.find((one) => one.id === id);
    for (const check of result.checks.filter((one) => !one.held)) {
      let why = null;
      if (spec?.copyChanges && /^your copy untouched/.test(check.what)) why = `${id} changes the copy on purpose: ${spec.copyChanges}`;
      const silent = check.what.match(/^(.+), at rest, reported$/)?.[1];
      if (silent && spec?.silent?.includes(silent)) why = `${id}: ${silent} reports nothing by the case's design`;
      // Gentle Shell's own three files, written in any folder its session starts in: kept apart as the host's
      // writes, not a change to the person's copy (a rule set after the first results showed them).
      const listed = check.what.match(/^your copy untouched: (.+) changed$/)?.[1]?.split(", ");
      if (listed && listed.every((file) => HOST_WRITES.includes(file))) {
        result.hostWrites = [...new Set([...(result.hostWrites ?? []), ...listed])];
        why = "only Gentle Shell's own .atl files, which it writes in any folder a session of it starts in: kept apart as hostWrites (rule set after the first results)";
      } else if (listed) result.hostWrites = [...new Set([...(result.hostWrites ?? []), ...listed.filter((file) => HOST_WRITES.includes(file))])];
      // The check as corrected after the first results: a name started under several keys (two projects' "Alpha",
      // a name used again) may report in the words of any of them.
      const report = check.what.match(/^(.+)'s report in its agent's words: "(.*)"$/);
      if (why === null && report && spec) {
        const base = { repo: { work: "/work" }, home: "/home", worktrees: "/worktrees", env: {}, gh: {}, dir: "/dir" };
        const { says, keyOfName } = scriptWords(spec.model(base));
        const words = (keyOfName.get(report[1]) ?? []).flatMap((key) => [...(says.get(key) ?? [])]);
        if (words.some((one) => one.startsWith(report[2]))) why = "the check as corrected: a name started under several keys reports in the words of any of them";
      }
      why ??= AMENDMENTS.find((one) => one.holds(check))?.why ?? null;
      if (why === null) continue;
      check.held = true;
      check.amended = why;
      changes.push({ case: id, side, check: check.what, why });
      result.failures = result.failures.filter((failure) => !failure.startsWith(check.what));
    }
    // F3 on side B read no artifact where the window showed "Open Launch plan.md, Document, …": the harness's
    // reader knew only other kind words. Those runs say nothing of the side: not measured, to run again.
    if (id === "F3" && side === "b" && result.checks.some((one) => one.what === "the artifact stays" && !one.held) && !result.notMeasured) {
      result.notMeasured = "the harness's reader missed the artifact (kind word \"Document\"); the project and the window had it";
      changes.push({ case: id, side, check: "the artifact stays", why: result.notMeasured });
    }
    result.marks = marksOf(result.checks);
    if (["passed", "failed"].includes(result.status)) result.status = result.failures.length === 0 ? "passed" : "failed";
  };
  const verdictOfRun = (sides, diffs, was) => {
    if (was === "blocked") return was;
    const protocol = was.endsWith("protocol only") ? " — protocol only" : "";
    const statuses = Object.values(sides).map((side) => side.status);
    if (statuses.some((status) => status === "blocked")) return `blocked${protocol}`;
    if (statuses.some((status) => status !== "passed")) return `failed${protocol}`;
    if (!diffs) return `${was.replace(/ — protocol only$/, "")}${protocol}`;
    // Differences where the original itself gave, in another of its runs, what side B shows are its unsteadiness,
    // not ours: such a run is "unsteady in the original" when they are all it has left.
    const left = diffs.filter((diff) => diff.accepted === undefined);
    if (left.length > 0 && left.every((diff) => diff.unsteadyIn !== undefined)) return `unsteady in the original (${left.length})${protocol}`;
    const real = left.filter((diff) => diff.unsteadyIn === undefined).length;
    return `${real === 0 ? verdictOf(diffs) : `differs (${real})`}${protocol}`;
  };
  /** The traces of a run, as saved. */
  const tracesOf = (row, run) => {
    const base = row.rerunFrom ?? out;
    const dir = row.runs ? join(base, `run${run.run}`) : base;
    const [a, b] = ["a", "b"].map((side) => join(dir, row.case, side, "trace.json"));
    if (!existsSync(a) || !existsSync(b)) return null;
    return { a: JSON.parse(readFileSync(a, "utf8")), b: JSON.parse(readFileSync(b, "utf8")) };
  };
  // A difference left in a run is the original's own unsteadiness when side A, in another run of the same entry, shows
  // there just what side B shows in this one: side B is compared with each other run of side A, and a place that is
  // the same there is marked with that run.
  const markUnsteady = (row) => {
    if (!row.runs || row.runs.length < 2) return;
    const traces = new Map(row.runs.map((run) => [run.run, tracesOf(row, run)]));
    for (const run of row.runs) {
      const left = (run.diffs ?? []).filter((diff) => diff.accepted === undefined);
      if (left.length === 0 || !traces.get(run.run)) continue;
      for (const other of row.runs.filter((one) => one.run !== run.run && traces.get(one.run))) {
        const there = new Set(compareAmended(traces.get(other.run).a, traces.get(run.run).b).diffs.filter((diff) => diff.accepted === undefined).map((diff) => diff.where));
        for (const diff of left) if (diff.unsteadyIn === undefined && !there.has(diff.where)) diff.unsteadyIn = other.run;
      }
      // News is told when a change meets an agent's next request: how changes made at one moment are grouped into
      // news, and so how many news messages there are, depends on timing. Where the original's own runs tell a
      // conversation different news, a difference of side B in that conversation's news is the original's
      // unsteadiness too, as long as everything else it was told is the same, in the same order.
      const said = (trace, to) => (trace.entries ?? trace).filter((e) => e.type === "received" && e.to === to).map((e) => ({ kind: e.kind, from: e.from, ...(e.outcome ? { outcome: e.outcome } : {}), text: e.text }));
      const apart = (list) => JSON.stringify(list.filter((e) => e.kind !== "news"));
      for (const diff of left.filter((one) => one.unsteadyIn === undefined && one.section === "received")) {
        const to = diff.where.match(/^received\[(.*)\]\[\d+\]$/)?.[1];
        if (to === undefined) continue;
        const mine = traces.get(run.run);
        if (apart(said(mine.a, to)) !== apart(said(mine.b, to))) continue;
        const runs = row.runs.map((one) => one.run).filter((one) => traces.get(one));
        const pair = runs.flatMap((x) => runs.filter((y) => y > x).map((y) => [x, y])).find(([x, y]) => JSON.stringify(said(traces.get(x).a, to)) !== JSON.stringify(said(traces.get(y).a, to)));
        if (pair) diff.unsteadyIn = `news to ${to}: side A's runs ${pair[0]} and ${pair[1]} differ`;
      }
    }
  };
  // The two sides compared again from the traces the run saved, by today's comparison and rules.
  const compareAgain = (row, run) => {
    const base = row.rerunFrom ?? out;
    const dir = row.runs ? join(base, `run${run.run}`) : base;
    const [a, b] = ["a", "b"].map((side) => join(dir, row.case, side, "trace.json"));
    if (!existsSync(a) || !existsSync(b)) return;
    const notes = {};
    const { diffs, amended } = compareAmended(JSON.parse(readFileSync(a, "utf8")), JSON.parse(readFileSync(b, "utf8")), notes);
    run.diffs = diffs;
    for (const name of amended) readerChanges.push({ case: row.case, run: run.run, name });
    if (notes.chatCut) run.chatCut = notes.chatCut;
    else delete run.chatCut;
    if (notes.chatUnread) run.chatUnread = true;
  };
  for (const row of saved.results) {
    for (const run of row.runs ?? [row]) compareAgain(row, run);
    markUnsteady(row);
    for (const run of row.runs ?? [row]) {
      for (const [side, result] of Object.entries(run.sides)) judge(row.case, side, result);
      run.verdict = verdictOfRun(run.sides, run.diffs, run.verdict);
    }
    if (row.runs) {
      Object.assign(row, { sides: row.runs[0].sides, verdict: row.runs[0].verdict, diffs: row.runs[0].diffs, chatCut: row.runs[0].chatCut, chatUnread: row.runs.some((one) => one.chatUnread) });
      const verdicts = new Set(row.runs.map((one) => kindOf(one.verdict)));
      const statuses = new Set(row.runs.map((one) => Object.values(one.sides).map((side) => side.status).join("|")));
      row.disagree = verdicts.size > 1 || statuses.size > 1;
      if (row.disagree) row.verdict = `unsteady (${row.runs.filter((one) => ["same", "on purpose"].includes(kindOf(one.verdict))).length} of ${row.runs.length} match)`;
    }
  }
  // Each reader amendment once per entry, with the runs it was used in.
  for (const name of Object.keys(READER_AMENDMENTS)) {
    const cases = [...new Set(readerChanges.filter((one) => one.name === name).map((one) => one.case))];
    for (const id of cases) {
      const runs = readerChanges.filter((one) => one.name === name && one.case === id).map((one) => one.run);
      changes.push({ case: id, side: "a", check: `${{ words: "the chat: a report's words under its line", answers: "the chat: the orchestrator's answers", first: "the chat: the first name on a line of several threads" }[name]} (run ${runs.join(", ")})`, why: READER_AMENDMENTS[name] });
    }
  }
  saved.amended = changes;
  // What the runs showed that isn't a failure of a side, said once for the page.
  saved.seen = SEEN;
  saved.score = scoreOf(saved.results, saved.sides);
  writeFileSync(path, `${JSON.stringify(saved, null, 1)}\n`);
  return changes;
}

if (process.argv[1] === new URL(import.meta.url).pathname) {
  const [out, page, ...reruns] = process.argv.slice(2);
  if (out === undefined) throw new Error("usage: node scripts/projects-ab/rescore.mjs <output-folder> [page.html] [folders of entries run again…]");
  const changes = rescore(out, reruns);
  console.log(`${changes.length} checks judged anew`);
  console.log(writeReport(out, page));
}
