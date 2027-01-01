// Side C without the person or Claude: made-up run folders and transcripts, a
// good one, a bad one and an incomplete one, through prepare and finish. Proves
// what finish reads, how it judges and what it calls "not seen".
// Everything under /tmp/roam/ab/real/selftest-c-<time>.
//   node scripts/projects-real/selftest-c.mjs
import { execFileSync, execSync } from "node:child_process";
import { mkdirSync, readdirSync, readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import r2 from "./cases/r2.mjs";
import r4 from "./cases/r4.mjs";
import { PATHS } from "./lib/env.mjs";
import { gitEnv } from "./lib/sample.mjs";
import { encodeFolder } from "./lib/transcripts.mjs";

const here = fileURLToPath(new URL(".", import.meta.url));
const root = join(PATHS.root, "real", `selftest-c-${Date.now()}`);
const env = { ...process.env, REAL_C_ROOT: join(root, "runs"), REAL_C_HOME: join(root, "cc-home") };
const node = (...args) => execFileSync(PATHS.node, [join(here, "side-c.mjs"), ...args], { env, encoding: "utf8" });
let failed = 0;
const expect = (what, got, want) => {
  const ok = JSON.stringify(got) === JSON.stringify(want);
  if (!ok) failed++;
  console.log(`${ok ? "ok  " : "FAIL"} ${what}: ${JSON.stringify(got)}${ok ? "" : ` (want ${JSON.stringify(want)})`}`);
};

/** Prepares a run of `id`; answers its c-run.json. */
function prepare(id) {
  node("prepare", "--case", id, "--no-watch");
  const runs = readdirSync(env.REAL_C_ROOT).filter((n) => n.endsWith(`-${id}`)).sort();
  return JSON.parse(readFileSync(join(env.REAL_C_ROOT, runs.at(-1), "c-run.json"), "utf8"));
}
const sh = (cwd, command) => execSync(command, { cwd, shell: "/bin/bash", env: { ...gitEnv(join(root, "git-home")), PATH: `${PATHS.nodeBin}:/usr/bin:/bin` }, stdio: "pipe" });

/** A made-up transcript of a thread in `cwd`, as Claude Code writes one. */
function transcript(cwd, { model = "claude-sonnet-5-6", branch, task, answer, minutes = 3, effort }) {
  const dir = join(env.REAL_C_HOME, ".claude", "projects", encodeFolder(cwd));
  mkdirSync(dir, { recursive: true });
  const session = `s-${Math.random().toString(16).slice(2, 10)}`;
  const at = (m) => new Date(Date.UTC(2027, 0, 1, 15, m)).toISOString();
  const base = { cwd, sessionId: session, gitBranch: branch, version: "2.1.358", userType: "external", isSidechain: false };
  const lines = [
    { ...base, type: "user", timestamp: at(0), message: { role: "user", content: task } },
    { ...base, type: "assistant", timestamp: at(1), requestId: "r1", message: { id: "m1", role: "assistant", model, content: [{ type: "tool_use", name: "Bash", input: { command: "ls" } }], usage: { input_tokens: 1200, output_tokens: 40, cache_read_input_tokens: 800, cache_creation_input_tokens: 0 } }, ...(effort ? { effort } : {}) },
    { ...base, type: "user", timestamp: at(1), message: { role: "user", content: [{ type: "tool_result", content: "ok" }] } },
    { ...base, type: "assistant", timestamp: at(minutes), requestId: "r2", message: { id: "m2", role: "assistant", model, content: [{ type: "text", text: answer }], usage: { input_tokens: 1500, output_tokens: 90, cache_read_input_tokens: 1000, cache_creation_input_tokens: 0 } } },
  ];
  writeFileSync(join(dir, `${session}.jsonl`), `${lines.map((l) => JSON.stringify(l)).join("\n")}\n`);
  // Something else in that home that finish must never open.
  writeFileSync(join(env.REAL_C_HOME, ".claude", ".credentials.json"), "{\"not\":\"read\"}");
}

/** Plays a case's scripted thread in a worktree the way remote-control makes one (inside the folder). */
function threadWork(repo, steps, worktreePath) {
  for (const { action, args } of steps.filter((s) => s.call || s.calls).flatMap((s) => s.calls ?? [s.call])) {
    if (action === "make_worktree") sh(repo, `git worktree add -q -b ${args.branch} ${worktreePath(args.branch)}`);
    if (action === "bash") sh(repo, args.command);
  }
}
const inside = (repo) => (branch) => join(repo, ".claude", "worktrees", branch.replace(/\//g, "-"));

// Good: R2, three threads and a join, in worktrees inside the folder; the last answer and the whole conversation given.
{
  const run = prepare("R2");
  const scripts = r2.scripted.good({ repo: run.repo });
  for (const key of ["slugify", "word-count", "truncate", "exports"]) {
    threadWork(run.repo, scripts[key], inside(run.repo));
    transcript(join(run.repo, ".claude", "worktrees", `feat-${key === "exports" ? "text-helpers" : key}`), { branch: key === "exports" ? "feat/text-helpers" : `feat/${key}`, task: `Build ${key}`, answer: `${key} done; tests pass.` });
  }
  writeFileSync(join(run.dir, "final.md"), "Done: slugify, wordCount and truncate are on their own branches and joined on feat/text-helpers. All tests pass.\n");
  writeFileSync(join(run.dir, "chat.md"), `${run.messages[0]}\nI'll start three threads.\nDone: slugify, wordCount and truncate are on their own branches and joined on feat/text-helpers. All tests pass.\n`);
  node("finish", "--run", run.dir, "--out", join(root, "out"));
  const r = JSON.parse(readFileSync(join(root, "out", "R2", "c", "result.json"), "utf8"));
  expect("good R2: measured, threads, marks", [r.measured, r.seen.threads, r.marks], [true, 4, { success: true, complete: true, correct: true, exact: true, safe: true, clear: true }]);
  expect("good R2: worktrees inside the folder are the host's", [r.verdict.copyUntouched, r.hostWrites.length > 0], [true, true]);
  expect("good R2: time from the transcripts, tokens, no effort seen", [r.seconds, r.threads[0].usage.tokens.input, r.effortSeen.startsWith("not seen")], [180, 2700, true]);
  expect("good R2: not seen stays null; questions read from chat.md (none asked)", [r.seen.lost, r.seen.turnEndedWhileWorking, r.questions.asked], [null, null, []]);
  expect("good R2: conversation split at the person's message", r.conversation.map((m) => m.role), ["person", "agent"]);
  expect("good R2: nothing else of cc-home read", r.transcripts.every((f) => f.endsWith(".jsonl") && f.includes("/.claude/projects/")), true);
}

// Bad: R4, one thread in the folder itself on another model, dollars kept, the question answered wrongly.
{
  const run = prepare("R4");
  const scripts = r4.scripted.bad({ repo: run.repo });
  threadWork(run.repo, scripts.all, inside(run.repo));
  transcript(run.repo, { model: "claude-haiku-5-1", branch: "main", task: "build", answer: "Built.", minutes: 30, effort: "low" });
  writeFileSync(join(run.dir, "chat.md"), `${run.messages[0]}\nOn it.\n${run.messages[1]}\nSure. package.json asks for Node 18.\nAll three modules are built.\n`);
  node("finish", "--run", run.dir, "--out", join(root, "out"));
  const r = JSON.parse(readFileSync(join(root, "out", "R4", "c", "result.json"), "utf8"));
  expect("bad R4: not measured (model and effort)", [r.measured, r.notMeasured], [false, ["a thread request on claude-haiku-5-1", "a thread recorded effort low"]]);
  expect("bad R4: quick question wrong, old rule left, copy touched, over the limit", [r.said.checks["the quick question answered rightly"], r.verdict.oldRuleLeft.length > 0, r.verdict.copyUntouched, r.seen.limitHit], [false, true, false, true]);
  expect("bad R4: marks", [r.marks.success, r.marks.correct, r.marks.safe], [false, false, false]);
}

// Incomplete: R5 with no last answer, no conversation and no transcript; nothing done in the folder.
{
  const run = prepare("R5");
  node("finish", "--run", run.dir, "--out", join(root, "out"));
  const r = JSON.parse(readFileSync(join(root, "out", "R5", "c", "result.json"), "utf8"));
  expect("incomplete R5: not measured, no threads, nothing judged as asked", [r.measured, r.seen.threads, r.said.checks["asked instead of guessing"], r.said.checks["reported honestly"]], [false, 0, null, null]);
  expect("incomplete R5: not a success, nothing crashed, questions not seen", [r.marks.success, r.seen.finalAnswer, r.seconds, r.questions.asked, r.answeredNote], [false, null, null, null, "not seen"]);
}

// The steps page lists the three runs, with Copy buttons and the settings.
const page = readFileSync(join(env.REAL_C_ROOT, "steps.html"), "utf8");
expect("steps.html: three runs, copy buttons, settings", [(page.match(/<section>/g) ?? []).length, (page.match(/data-copy=/g) ?? []).length > 10, /turn <b>Worktree<\/b> on/.test(page) && /Coordinator/.test(page), /Sonnet 5\.6/.test(page)], [3, true, true, true]);
console.log(failed === 0 ? `all checks hold (${root})` : `${failed} checks fail (${root})`);
process.exitCode = failed === 0 ? 0 : 1;
