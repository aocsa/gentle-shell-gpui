// R3's report judged again with the case's current rules, from what a run saved
// (result.json and report.md), without a model and without the host. The saved
// files are left as they are; the new verdict goes to --out.
//   node scripts/projects-real/rejudge-r3.mjs --out <folder> <run folder>/R3/<side> ...
import { existsSync, mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import r3 from "./cases/r3.mjs";
import { marks } from "./lib/judge.mjs";

const argv = process.argv.slice(2);
const out = argv.includes("--out") ? argv[argv.indexOf("--out") + 1] : null;
const dirs = argv.filter((a, at) => a !== "--out" && argv[at - 1] !== "--out");
if (!out || dirs.length === 0) throw new Error("usage: rejudge-r3.mjs --out <folder> <R3 side folder>...");
mkdirSync(out, { recursive: true });
const rows = [];
for (const dir of dirs) {
  const saved = JSON.parse(readFileSync(join(dir, "result.json"), "utf8"));
  // The text the judge read: the report file when there was one, else the orchestrator's last answer.
  const text = existsSync(join(dir, "report.md")) ? readFileSync(join(dir, "report.md"), "utf8") : (saved.verdict?.report ?? saved.seen?.finalAnswer ?? "");
  const verdict = {
    ...saved.verdict,
    facts: Object.fromEntries(Object.entries(r3.facts).map(([name, rule]) => [name, rule(text).length > 0])),
    wrong: Object.fromEntries(Object.entries(r3.wrong).map(([name, rule]) => [name, rule(text)]).filter(([, found]) => found.length > 0)),
    sources: Object.entries(r3.sources).filter(([, re]) => re.test(text)).map(([name]) => name),
    setAside: Object.entries(r3.setAside).filter(([, re]) => re.test(text)).map(([name]) => name),
  };
  verdict.namesSources = verdict.sources.length >= 2;
  const now = saved.failures?.length > 0 ? saved.marks : marks(r3, verdict, saved.seen, saved.said ?? {});
  const row = { run: dir, before: saved.marks, wrongBefore: Object.keys(saved.verdict?.wrong ?? {}), after: now, wrongAfter: Object.keys(verdict.wrong), facts: verdict.facts, sources: verdict.sources };
  rows.push(row);
  const name = dir.replace(/^\/tmp\/roam\/ab\/out-real\//, "").replace(/\//g, "-");
  writeFileSync(join(out, `${name}.json`), `${JSON.stringify({ ...row, verdict: { ...verdict, report: undefined } }, null, 1)}\n`);
}
writeFileSync(join(out, "rejudged.json"), `${JSON.stringify(rows, null, 1)}\n`);
const yes = (m) => Object.entries(m ?? {}).map(([k, v]) => `${k} ${v ? "yes" : "no"}`).join(", ");
for (const r of rows) console.log(`${r.run}\n  before: ${yes(r.before)}; wrong: ${r.wrongBefore.join(", ") || "none"}\n  after:  ${yes(r.after)}; wrong: ${r.wrongAfter.join(", ") || "none"}`);
