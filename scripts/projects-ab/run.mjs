// Runs A/B cases of Projects against the original (side A: Pi Roam with
// pi-roam-projects) and ours (side B: gentle-shell-server with the app).
//
//   node scripts/projects-ab/run.mjs --side a|b|both --case A2,B1|all [--out <folder>] [--jobs N]
//
// `--jobs N` runs N cases side by side, each with folders and ports of its
// own; a line is printed as each case ends, and the results keep the plan's
// order.
//
// Writes each case's traces, screenshots and requests, `results.json`,
// `summary.md` and `report.html` to the output folder (outside the
// repository; default /tmp/roam/ab/out-<time>). Retries nothing. Exits non-zero
// on any gap, failure or blocked case.
import { mkdirSync, writeFileSync } from "node:fs";
import { basename, join, resolve } from "node:path";
import { CASES } from "./cases/index.mjs";
import { assertSafePath, PATHS } from "./lib/env.mjs";
import { compareTraces, verdictOf } from "./lib/compare.mjs";
import { runCase } from "./lib/run-case.mjs";
import { writeReport } from "./report.mjs";

function parse(argv) {
  const args = { side: "a", case: "all", out: undefined, jobs: "1" };
  for (let at = 0; at < argv.length; at++) {
    const name = argv[at].replace(/^--/, "");
    if (!(name in args)) throw new Error(`unknown option ${argv[at]}`);
    args[name] = argv[++at];
  }
  if (!["a", "b", "both"].includes(args.side)) throw new Error("--side is a, b or both");
  return args;
}

const args = parse(process.argv.slice(2));
const wanted = args.case === "all" ? CASES : args.case.split(",").map((id) => CASES.find((one) => one.id === id.trim()) ?? id);
const unknown = wanted.filter((one) => typeof one === "string");
if (unknown.length > 0) throw new Error(`no such case: ${unknown.join(", ")}`);
const out = resolve(args.out ?? join(PATHS.root, `out-${new Date().toISOString().replace(/[:.]/g, "-")}`));
if (out.startsWith(resolve("."))) throw new Error("the output folder must be outside the repository");
mkdirSync(out, { recursive: true });
// A run's folders are its own, so two runs at once never share one.
const root = join(PATHS.root, "runs", basename(out));
assertSafePath(join(root, "x"));

const sides = args.side === "both" ? ["a", "b"] : [args.side];
const modules = Object.fromEntries(await Promise.all(sides.map(async (side) => [side, await import(`./side-${side}.mjs`)])));
const jobs = Math.max(1, Number(args.jobs) || 1);

/** The kind of a verdict, without its count or "protocol only": same, on purpose, differs, failed, blocked, passed. */
export const kindOf = (verdict) => verdict.replace(/ \([^)]*\)/, "").replace(/ — protocol only$/, "");

/** Runs one case on every side asked for (in its slot's ports) and answers its row. */
async function runRow(spec, slot) {
  const row = { case: spec.id, title: spec.title, group: spec.id[0], sides: {} };
  const where = (index) => ({ root, out, port: PATHS.firstPort + 10 * slot + index + 1 });
  for (const [index, side] of sides.entries()) row.sides[side] = await runCase(spec, modules[side], where(index));
  const statusOf = (r) => (r.status === "passed" ? "passed" : r.status === "blocked" ? "blocked" : "failed");
  if (sides.length === 1) {
    row.verdict = statusOf(row.sides[sides[0]]);
  } else {
    const [a, b] = [row.sides.a, row.sides.b];
    if (a.trace && b.trace) row.diffs = compareTraces(a.trace, b.trace);
    if (a.status === "blocked" || b.status === "blocked") row.verdict = "blocked";
    else if (a.status !== "passed" || b.status !== "passed") row.verdict = "failed";
    else row.verdict = verdictOf(row.diffs);
    // The original isn't always steady: where the sides differ in a case marked so, side A runs twice more and is
    // compared each time; a run of A that matches B settles it, and the report says how many did.
    if (spec.unsteady && !["same", "on purpose", "blocked"].includes(kindOf(row.verdict))) {
      const tries = [{ verdict: row.verdict, a: a.status }];
      for (let n = 2; n <= 3; n++) {
        const again = await runCase({ ...spec, id: spec.id }, modules.a, where(0));
        const diffs = again.trace && b.trace ? compareTraces(again.trace, b.trace) : null;
        tries.push({ verdict: again.status === "passed" && b.status === "passed" ? verdictOf(diffs) : "failed", a: again.status, diffs });
      }
      const matched = tries.filter((t) => ["same", "on purpose"].includes(t.verdict));
      row.unsteady = tries.map((t) => `${t.verdict} (side A ${t.a})`);
      // A case whose result changes from run to run is unsteady, with how often it matched; never same.
      const varies = new Set(tries.map((t) => `${t.verdict}|${t.a}`)).size > 1;
      if (varies) row.verdict = `unsteady (${matched.length} of ${tries.length} match)`;
    }
    // What went through the protocol for more than the host's part isn't compared: it says so, and never counts.
    if (b.through === "protocol") row.verdict = `${row.verdict} — protocol only`;
  }
  for (const side of Object.values(row.sides)) delete side.trace;
  return row;
}

const rows = new Map();
const order = wanted.map((spec) => spec.id);
const save = () => {
  const done = order.filter((id) => rows.has(id)).map((id) => rows.get(id));
  writeFileSync(join(out, "results.json"), `${JSON.stringify({ sides, results: done }, null, 1)}\n`);
  return done;
};
let next = 0;
await Promise.all(
  Array.from({ length: Math.min(jobs, wanted.length) }, async (_, slot) => {
    for (;;) {
      const spec = wanted[next++];
      if (spec === undefined) return;
      const row = await runRow(spec, slot);
      rows.set(spec.id, row);
      save();
      const said = Object.entries(row.sides)
        .map(([side, r]) => `${side}: ${r.status}${r.through ? ` (${r.through})` : ""} ${Math.round((r.ms ?? 0) / 1000)} s`)
        .join(", ");
      const why = Object.entries(row.sides).flatMap(([side, r]) => r.failures.map((f) => `  - ${side}: ${f.split("\n").slice(0, 3).join(" ").slice(0, 400)}`));
      console.log([`${spec.id} ${row.verdict} (${said})`, ...why].join("\n"));
    }
  }),
);
const results = save();

const counts = results.reduce((all, row) => {
  const key = kindOf(row.verdict) + (row.verdict.endsWith("protocol only") ? " — protocol only" : "");
  return { ...all, [key]: (all[key] ?? 0) + 1 };
}, {});
const lines = [
  `# A/B run: side ${args.side}`,
  "",
  `${results.length} cases: ${Object.entries(counts).map(([verdict, n]) => `${n} ${verdict}`).join(", ")}`,
  "",
  "| Case | Verdict | Notes |",
  "| --- | --- | --- |",
  ...results.map((row) => {
    const notes = Object.entries(row.sides)
      .flatMap(([side, s]) => s.failures.map((f) => `${side}: ${f.split("\n")[0]}`))
      .concat((row.diffs ?? []).filter((d) => !d.accepted).map((d) => `differs at ${d.where}`))
      .concat(row.unsteady ? [`side A run 3 times: ${row.unsteady.join(", ")}`] : [])
      .join("; ")
      .replace(/\|/g, "\\|");
    return `| ${row.case} | ${row.verdict} | ${notes} |`;
  }),
];
writeFileSync(join(out, "summary.md"), `${lines.join("\n")}\n`);
writeReport(out);
console.log(`\n${lines.slice(2, 3).join("")}\nOutput: ${out}`);
// Only same and on purpose (or passed, for one side) pass; anything through the protocol alone doesn't.
const bad = results.some((row) => !["same", "on purpose", "passed"].includes(row.verdict));
process.exitCode = bad ? 1 : 0;
