// Prints each case's differences between the sides, both texts, from a run's
// results: `node scripts/projects-ab/diffs.mjs <output-folder> [case…]`.
import { readFileSync } from "node:fs";
import { join } from "node:path";

const [out, ...only] = process.argv.slice(2);
if (out === undefined) throw new Error("usage: node scripts/projects-ab/diffs.mjs <output-folder> [case…]");
const { results } = JSON.parse(readFileSync(join(out, "results.json"), "utf8"));
const show = (value) => (typeof value === "string" ? value : JSON.stringify(value)).slice(0, 700);
for (const row of results) {
  if (only.length > 0 && !only.includes(row.case)) continue;
  const failures = Object.entries(row.sides).flatMap(([side, r]) => r.failures.map((f) => `${side}: ${f.split("\n")[0]}`));
  console.log(`== ${row.case} ${row.verdict}${failures.length ? `\n   ${failures.join("\n   ")}` : ""}`);
  for (const diff of row.diffs ?? []) {
    console.log(`  ${diff.where}${diff.accepted ? ` (accepted: ${diff.accepted})` : ""}\n    A: ${show(diff.a)}\n    B: ${show(diff.b)}`);
  }
}
