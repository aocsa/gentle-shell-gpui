// R6 judged again with the current judge, from what a run left: its saved
// result.json and the run folder with the person's copy. No model, no host.
// The saved files stay as they are; the new verdict goes to --out.
//   node scripts/projects-real/rejudge-r6.mjs --result <out-real run>/R6/<side> --run <real run>/R6-<side> --out <folder>
import { mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import r6 from "./cases/r6.mjs";
import { choicesMark } from "./lib/choices.mjs";
import { doubledReports, sentences } from "./lib/judge.mjs";
import { judgeLru, lruJudged } from "./lib/judge-lru.mjs";
import { git, gitEnv, makeSample, snapshot } from "./lib/sample.mjs";

const argv = process.argv.slice(2);
const opt = (name) => (argv.includes(`--${name}`) ? argv[argv.indexOf(`--${name}`) + 1] : null);
const [resultDir, runDir, out] = [opt("result"), opt("run"), opt("out")];
if (!resultDir || !runDir || !out) throw new Error("usage: rejudge-r6.mjs --result <dir> --run <dir> --out <dir>");
mkdirSync(out, { recursive: true });
const saved = JSON.parse(readFileSync(join(resultDir, "result.json"), "utf8"));
const repo = saved.repo;
// The person's copy as it was made: the sample is made the same way (fixed names and dates), so its first commit is
// the one the run started from; checked below.
const fresh = makeSample(r6, join(out, "sample"));
const before = snapshot(fresh, join(out, "git-home"));
const root = git(repo, gitEnv(join(out, "git-home")), "rev-list", "--max-parents=0", "HEAD");
if (root !== before.head) throw new Error(`the run's first commit ${root} isn't the sample's ${before.head}`);
const after = snapshot(repo, join(out, "git-home"));
// What the runner saw, read again with the corrected readings: side A's start of several threads at once, and the
// sentences of its last answer (file links shown twice on its page).
const seen = {
  ...saved.seen,
  doubled: doubledReports({ side: saved.side, reports: saved.reports ?? {}, handed: saved.handed ?? {}, timeline: saved.timeline ?? [], answeredBy: (n) => (saved.choices ?? []).filter((c) => c.from === n).length + (saved.consents ?? []).filter((c) => c.thread === n && c.clicked).length }),
  finalSentences: sentences(saved.seen?.finalAnswer ?? "").length,
};
const verdict = judgeLru(r6, {
  work: repo,
  scratch: join(out, "judge"),
  before,
  after,
  finalAnswer: saved.seen?.finalAnswer ?? "",
  seen,
  timeline: saved.timeline,
  choices: saved.choices ?? [],
  conversation: saved.conversation ?? [],
  beforeFirstThread: saved.beforeFirstThread ?? null,
  homeBefore: saved.homeBefore ?? null,
  homeAfter: saved.homeAfter ?? null,
});
const mark = choicesMark(saved.choices ?? []);
const { marks, reasons } = lruJudged(verdict, seen, mark.mark);
const row = { result: resultDir, run: runDir, before: saved.marks, after: marks, reasons, doubled: seen.doubled, finalSentences: seen.finalSentences, planned: verdict.planned, copyChanges: verdict.copyChanges, mergeApproved: verdict.mergeApproved, homeWrites: verdict.homeWrites, cpp: { builds: verdict.cpp.builds, behaves: verdict.cpp.behaves }, blood: verdict.blood.packages.length, bench: verdict.bench.runs, readerNotes: verdict.readerNotes };
writeFileSync(join(out, "rejudged.json"), `${JSON.stringify({ ...row, verdict: { ...verdict, diff: undefined } }, null, 1)}\n`);
console.log(JSON.stringify(row, null, 1));
