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
    return `${diffs ? verdictOf(diffs) : was.replace(/ — protocol only$/, "")}${protocol}`;
  };
  // The two sides compared again from the traces the run saved, by today's comparison and rules.
  const compareAgain = (row, run) => {
    const base = row.rerunFrom ?? out;
    const dir = row.runs ? join(base, `run${run.run}`) : base;
    const [a, b] = ["a", "b"].map((side) => join(dir, row.case, side, "trace.json"));
    if (!existsSync(a) || !existsSync(b)) return;
    const notes = {};
    run.diffs = compareTraces(JSON.parse(readFileSync(a, "utf8")), JSON.parse(readFileSync(b, "utf8")), undefined, notes);
    if (notes.chatCut) run.chatCut = notes.chatCut;
    else delete run.chatCut;
    if (notes.chatUnread) run.chatUnread = true;
  };
  for (const row of saved.results) {
    for (const run of row.runs ?? [row]) {
      compareAgain(row, run);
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
