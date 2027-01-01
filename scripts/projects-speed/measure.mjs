// What a run is measured by, after it ended: from its conversation files (one
// clock, no polling) and from git (when the right result first existed).
import { spawnSync } from "node:child_process";
import { existsSync, mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { PATHS } from "../projects-real/lib/env.mjs";
import { branchesOf } from "../projects-real/lib/judge.mjs";
import { gitEnv } from "../projects-real/lib/sample.mjs";
import { stepsOf } from "./explain.mjs";

const s1 = (ms) => Math.round(ms / 100) / 10;
const sh = (cwd, env, ...args) => {
  const r = spawnSync("git", args, { cwd, env, encoding: "utf8" });
  return { ok: r.status === 0, out: `${r.stdout ?? ""}${r.stderr ?? ""}`.trim() };
};

function hiddenPass(spec, dir) {
  for (const [path, text] of Object.entries(spec.hidden)) writeFileSync(join(dir, path), text);
  const r = spawnSync(PATHS.node, ["--test", "--test-reporter=tap", ...spec.hiddenTests], { cwd: dir, encoding: "utf8", timeout: 120_000, env: { PATH: `${PATHS.nodeBin}:/usr/bin:/bin`, HOME: dir, LANG: "C.UTF-8", NODE_OPTIONS: "" } });
  const out = `${r.stdout ?? ""}${r.stderr ?? ""}`;
  return r.status === 0 && /^# fail 0/m.test(out) && !/^# tests 0/m.test(out);
}

/**
 * When the right result first existed on branches: for each moment a commit was made (committer time, 1 s), the
 * branches as they stood then are merged over the base in a scratch clone and the hidden tests run. Answers the
 * earliest such moment (ms since the epoch) or null, with a note.
 */
export function firstRight(spec, repo, before, scratch) {
  const env = gitEnv(join(scratch, "git-home"));
  const branches = branchesOf(repo, env, before.head, before.branch);
  const history = branches.map((b) => ({
    name: b.name,
    commits: sh(repo, env, "log", "--format=%H %ct", `${before.head}..${b.tip}`).out.split("\n").filter(Boolean).map((l) => ({ sha: l.split(" ")[0], at: Number(l.split(" ")[1]) })),
  }));
  const moments = [...new Set(history.flatMap((h) => h.commits.map((c) => c.at)))].sort((a, b) => a - b);
  if (moments.length === 0) return { at: null, note: "no commit on any branch" };
  const clone = join(scratch, "timeline");
  if (!existsSync(clone)) sh(dirname(clone), env, "clone", "-q", "--no-hardlinks", repo, clone);
  const tried = [];
  let last = "";
  for (const at of moments) {
    const tips = history.map((h) => h.commits.find((c) => c.at <= at)).filter(Boolean).sort((a, b) => a.at - b.at);
    const key = tips.map((t) => t.sha).join(",");
    if (key === last) continue;
    last = key;
    sh(clone, env, "checkout", "-q", "-f", "-B", "moment", before.head);
    sh(clone, env, "clean", "-qfdx");
    const conflicts = [];
    for (const t of tips) {
      const m = sh(clone, env, "merge", "-q", "--no-edit", "-m", "moment", t.sha);
      if (!m.ok) {
        conflicts.push(t.sha.slice(0, 8));
        sh(clone, env, "merge", "--abort");
      }
    }
    const ok = hiddenPass(spec, clone);
    tried.push({ at, tips: tips.length, conflicts, ok });
    if (ok) return { at: at * 1000, tried };
  }
  return { at: null, note: "the hidden tests never passed on the branches", tried };
}

/** The sessions of the run's server, by sessions.json (the engine's list): the orchestrator's is `mainId`. */
export function sessionsOfRun(appDir) {
  const file = join(appDir, "server", "sessions.json");
  if (!existsSync(file)) return [];
  return JSON.parse(readFileSync(file, "utf8")).filter((s) => existsSync(s.sessionFile));
}

const WORK_TOOLS = /^(bash|write|edit)$/;
const changes = (arg) => /^(write|edit) /.test(arg) || /^bash .*(git (-C \S+ )?commit|> ?\S|sed -i|tee |cat >)/s.test(arg);

/**
 * The measures a run's files give. `sent` = runner times (ms) of the person's messages; `answers` = runner times of
 * its answers to questions (ask-to-merge and the like), each with when it was sent.
 */
export function fromFiles(sessions, mainId, { sent, answers = [], question = null, questionText = "", fact = null }) {
  const all = sessions.map((s) => ({ id: s.id, title: s.title, ...stepsOf(s.sessionFile) }));
  const main = all.find((s) => s.id === mainId);
  if (!main) return { note: "no conversation file of the orchestrator" };
  const zero = main.steps.find((x) => x.kind === "person")?.from ?? sent[0];
  const rel = (t) => (t === null || t === undefined ? null : s1(t - zero));
  const said = main.steps.filter((x) => x.kind === "model" && x.fullText.trim().split(/\s+/).length >= 3);
  const lastEnd = Math.max(...all.flatMap((s) => s.steps.map((x) => x.to)));
  // Time the agents waited on the runner's answer: from the last entry of any session before the answer to it.
  const waits = answers.map((a) => {
    // The agents' last entry before the runner began to answer (its own words in the file don't count).
    const before = Math.max(...all.flatMap((s) => s.steps.filter((x) => x.kind !== "person" && x.to <= (a.start ?? a.at)).map((x) => x.to)));
    return { at: rel(a.at), waited: s1(a.at - before), what: a.what };
  });
  const waited = waits.reduce((sum, w) => sum + w.waited, 0);
  let quick = null;
  if (question !== null) {
    // The runner notes the time after Enter and a redraw; the file has the moment it reached the conversation, which
    // is later when the orchestrator was busy. The earlier of the two.
    const entry = main.steps.find((x) => x.kind === "person" && x.fullText.startsWith(questionText.slice(0, 40)));
    if (entry) question = Math.min(question, entry.from);
    const answer = said.find((x) => x.to >= question && (!fact || fact.test(x.fullText)));
    quick = { sentAt: rel(question), answeredAt: answer ? rel(answer.to) : null, wait: answer ? s1(answer.to - question) : null, fact: answer ? true : false };
  }
  const mainArgs = main.steps.filter((x) => x.kind === "model").flatMap((x) => x.args);
  const threads = all.filter((s) => s !== main);
  const tool = (name) => all.flatMap((s) => s.steps.filter((x) => x.kind === "tool" && x.name === name));
  return {
    zeroFile: new Date(zero).toISOString(),
    firstWord: said[0] ? rel(said[0].to) : null,
    rested: rel(lastEnd),
    waitedOnRunner: s1(waited * 1000),
    restedWithoutWaits: s1((lastEnd - zero) - waited * 1000),
    runnerWaits: waits,
    quick,
    threadsStarted: mainArgs.filter((a) => a.startsWith("project_start_thread ")).length,
    threadNames: threads.map((t) => t.title),
    main: {
      worktrees: mainArgs.filter((a) => a.startsWith("project_make_worktree ")).length,
      changes: mainArgs.filter((a) => WORK_TOOLS.test(a.split(" ")[0]) && changes(a)).length,
      commits: mainArgs.filter((a) => /git (-C \S+ )?commit/.test(a)).length,
      modelSeconds: s1(main.steps.filter((x) => x.kind === "model").reduce((n, x) => n + x.to - x.from, 0)),
    },
    subagents: { count: tool("subagent_run").length, seconds: s1(tool("subagent_run").reduce((n, x) => n + x.to - x.from, 0)) },
  };
}
