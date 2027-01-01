// Runs A/B cases of Projects against the original (side A: Pi Roam with
// pi-roam-projects) and ours (side B: gentle-shell-server with the app).
//
//   node scripts/projects-ab/run.mjs --side a|b|both --case A2,B1|all [--out <folder>]
//
// Writes each case's traces, screenshots and requests, `results.json`,
// `summary.md` and `report.html` to the output folder (outside the
// repository; default /tmp/roam/ab/out-<time>). Retries nothing. Exits non-zero
// on any gap, failure or blocked case.
import { mkdirSync, writeFileSync } from "node:fs";
import { join, resolve } from "node:path";
import { CASES } from "./cases/index.mjs";
import { assertSafePath, PATHS } from "./lib/env.mjs";
import { compareTraces, verdictOf } from "./lib/compare.mjs";
import { runCase } from "./lib/run-case.mjs";
import { writeReport } from "./report.mjs";

function parse(argv) {
  const args = { side: "a", case: "all", out: undefined };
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
const root = join(PATHS.root, "runs");
assertSafePath(join(root, "x"));

const sides = args.side === "both" ? ["a", "b"] : [args.side];
const modules = Object.fromEntries(await Promise.all(sides.map(async (side) => [side, await import(`./side-${side}.mjs`)])));
const results = [];
for (const spec of wanted) {
  const row = { case: spec.id, title: spec.title, group: spec.id[0], sides: {} };
  for (const [index, side] of sides.entries()) {
    process.stdout.write(`${spec.id} side ${side} … `);
    const result = await runCase(spec, modules[side], { root, out, port: PATHS.firstPort + 10 * (index + 1) });
    row.sides[side] = result;
    console.log(`${result.status} (${Math.round((result.ms ?? 0) / 1000)} s)${result.failures.length ? `\n  - ${result.failures.join("\n  - ").slice(0, 3000)}` : ""}`);
  }
  if (sides.length === 2 && row.sides.a.status === "passed" && row.sides.b.status === "passed") {
    row.diffs = compareTraces(row.sides.a.trace, row.sides.b.trace);
    row.verdict = verdictOf(row.diffs);
  } else if (sides.length === 2) {
    row.verdict = Object.values(row.sides).some((s) => s.status === "blocked") ? "blocked" : "gap";
  } else {
    const only = row.sides[sides[0]];
    row.verdict = only.status === "passed" ? "passed" : only.status;
  }
  for (const side of Object.values(row.sides)) delete side.trace;
  results.push(row);
  writeFileSync(join(out, "results.json"), `${JSON.stringify({ sides, results }, null, 1)}\n`);
}

const counts = results.reduce((all, row) => ({ ...all, [row.verdict]: (all[row.verdict] ?? 0) + 1 }), {});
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
      .concat((row.diffs ?? []).filter((d) => !d.accepted).map((d) => `gap at ${d.where}`))
      .join("; ")
      .replace(/\|/g, "\\|");
    return `| ${row.case} | ${row.verdict} | ${notes} |`;
  }),
];
writeFileSync(join(out, "summary.md"), `${lines.join("\n")}\n`);
writeReport(out);
console.log(`\n${lines.slice(2, 3).join("")}\nOutput: ${out}`);
const bad = results.some((row) => !["same", "on purpose", "passed"].includes(row.verdict));
process.exitCode = bad ? 1 : 0;
