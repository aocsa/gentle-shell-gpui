// The table of a set of runs: median and range per scenario and policy (never a mean of three), and every run's row.
//   node scripts/projects-speed/summarize.mjs <out folder>     # writes summary.md beside rows.jsonl
import { existsSync, readdirSync, readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { row } from "./row.mjs";

const out = process.argv[2];
// Rows from each run's result.json (rows.jsonl may hold a rerun twice).
const rows = readdirSync(out)
  .filter((n) => existsSync(join(out, n, "result.json")))
  .map((n) => row(JSON.parse(readFileSync(join(out, n, "result.json"), "utf8"))));
const median = (xs) => {
  const s = xs.filter((x) => typeof x === "number").sort((a, b) => a - b);
  if (s.length === 0) return null;
  return s.length % 2 ? s[(s.length - 1) / 2] : (s[s.length / 2 - 1] + s[s.length / 2]) / 2;
};
const cell = (xs, digits = 0) => {
  const s = xs.filter((x) => typeof x === "number");
  if (s.length === 0) return "–";
  const f = (x) => x.toFixed(digits);
  return s.length === 1 ? f(s[0]) : `${f(median(s))} (${f(Math.min(...s))}–${f(Math.max(...s))})`;
};
const cols = [
  ["right result, s", (r) => r.right],
  ["all rest, s", (r) => r.rested],
  ["rest without waits on the runner, s", (r) => r.restedWithoutWaits],
  ["first word, s", (r) => r.firstWord],
  ["quick question wait, s", (r) => r.quickWait],
  ["cost, $", (r) => r.costMain + r.costThreads, 2],
  ["threads", (r) => r.threads],
];
const lines = [`| scenario | policy | runs (measured) | ${cols.map((c) => c[0]).join(" | ")} | hidden all pass | copy untouched | fits the rule |`, `|${"---|".repeat(cols.length + 6)}`];
for (const s of ["S-one", "S-three", "S-mix"]) {
  for (const p of ["T", "N", "I"]) {
    const all = rows.filter((r) => r.scenario === s && r.policy === p);
    if (all.length === 0) continue;
    const m = all.filter((r) => r.measured);
    const [pass, tests] = [m.filter((r) => r.hidden && r.hidden.split("/")[0] === r.hidden.split("/")[1] && r.hidden !== "0/0").length, m.length];
    lines.push(`| ${s} | ${p} | ${all.length} (${m.length}) | ${cols.map(([, get, d]) => cell(m.map(get), d ?? 0)).join(" | ")} | ${pass} of ${tests} | ${m.filter((r) => r.copyUntouched).length} of ${tests} | ${m.filter((r) => r.fitsRule).length} of ${tests} |`);
  }
}
const keys = Object.keys(rows[0] ?? {});
const every = [`| ${keys.join(" | ")} |`, `|${"---|".repeat(keys.length)}`, ...rows.sort((a, b) => a.run.localeCompare(b.run)).map((r) => `| ${keys.map((k) => String(r[k] ?? "–").replace(/\|/g, "/")).join(" | ")} |`)];
const text = `# ${out}\n\nMedian (range) of the measured runs.\n\n${lines.join("\n")}\n\n## Every run\n\n${every.join("\n")}\n`;
writeFileSync(join(out, "summary.md"), text);
console.log(text);
