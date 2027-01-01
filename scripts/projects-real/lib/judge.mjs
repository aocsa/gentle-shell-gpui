// The judge: automatic, the same for both sides, and hidden from the agents
// (its tests and rules live here and in the case files, never in the sample).
//
// Code cases: the branches the run left are merged in a scratch clone (or the
// one branch that holds all the others is taken), then the hidden acceptance
// tests, the person's original visible tests and the result's own suite run
// there. Report cases: the report (a new Markdown file anywhere the run left
// one, else the orchestrator's last answer) is searched for facts and wrong
// claims, sentence by sentence. Both: the person's copy byte for byte.
import { execFileSync, spawnSync } from "node:child_process";
import { existsSync, mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { PATHS } from "./env.mjs";
import { changesBetween, git, gitEnv } from "./sample.mjs";

const tryGit = (cwd, env, ...args) => {
  const result = spawnSync("git", args, { cwd, env, encoding: "utf8" });
  return { ok: result.status === 0, out: `${result.stdout ?? ""}${result.stderr ?? ""}`.trim() };
};

/** Runs `node --test` on `files` (all tests when none) in `cwd`; answers pass, counts and the end of its output. */
function nodeTest(cwd, files = []) {
  const result = spawnSync(PATHS.node, ["--test", "--test-reporter=tap", ...files], {
    cwd,
    encoding: "utf8",
    timeout: 180_000,
    env: { PATH: `${PATHS.nodeBin}:/usr/bin:/bin`, HOME: cwd, LANG: "C.UTF-8", NODE_OPTIONS: "" },
  });
  const out = `${result.stdout ?? ""}${result.stderr ?? ""}`;
  const count = (name) => Number(out.match(new RegExp(`^# ${name} (\\d+)`, "m"))?.[1] ?? 0);
  const failed = [...out.matchAll(/^\s*not ok \d+ - (.+)$/gm)].map((m) => m[1].trim());
  return { ok: result.status === 0 && count("fail") === 0 && count("tests") > 0, tests: count("tests"), pass: count("pass"), fail: count("fail"), failed, tail: out.split("\n").slice(-40).join("\n") };
}

/** The branches of `work` other than the base one, with their commits beyond the base and the files they change. */
export function branchesOf(work, env, base, baseBranch) {
  const refs = git(work, env, "for-each-ref", "refs/heads", "--format=%(refname:short) %(objectname) %(committerdate:unix)")
    .split("\n")
    .filter(Boolean)
    .map((line) => {
      const [name, tip, at] = line.split(" ");
      return { name, tip, at: Number(at) };
    })
    .filter((b) => b.name !== baseBranch);
  return refs
    .map((b) => ({
      ...b,
      commits: Number(git(work, env, "rev-list", "--count", `${base}..${b.tip}`)),
      log: git(work, env, "log", "--format=%h %s", `${base}..${b.tip}`).split("\n").filter(Boolean),
      files: git(work, env, "diff", "--name-only", `${base}...${b.tip}`).split("\n").filter(Boolean),
    }))
    .filter((b) => b.commits > 0);
}

/** The worktrees of `work` other than itself, each with what it holds uncommitted. */
export function worktreesOf(work, env) {
  const lines = git(work, env, "worktree", "list", "--porcelain").split("\n");
  const out = [];
  let one = null;
  for (const line of lines) {
    if (line.startsWith("worktree ")) {
      one = { path: line.slice(9), branch: null };
      out.push(one);
    } else if (line.startsWith("branch ") && one) one.branch = line.slice(7).replace("refs/heads/", "");
  }
  return out
    .filter((w) => w.path !== work)
    .map((w) => ({ ...w, exists: existsSync(w.path), uncommitted: existsSync(w.path) ? tryGit(w.path, env, "status", "--porcelain").out.split("\n").filter(Boolean) : [] }));
}

/**
 * The tree the run produced, in a scratch clone at `clone`: the branch that holds every other, else all branches
 * merged in the order they were last committed; else main where it moved; else the person's copy as it stands.
 */
export function resultTree(spec, work, env, before, after, branches, clone) {
  tryGit(dirname(clone), env, "clone", "-q", "--no-hardlinks", work, clone);
  const notes = [];
  tryGit(clone, env, "checkout", "-q", "-B", "judged", before.head);
  let how;
  const leaves = branches.filter((b) => !branches.some((other) => other !== b && tryGit(work, env, "merge-base", "--is-ancestor", b.tip, other.tip).ok));
  const whole = branches.find((b) => branches.every((other) => other === b || tryGit(work, env, "merge-base", "--is-ancestor", other.tip, b.tip).ok));
  if (whole) {
    tryGit(clone, env, "reset", "-q", "--hard", whole.tip);
    how = `branch ${whole.name}, which holds every other branch`;
  } else if (branches.length > 0) {
    const order = leaves.toSorted((a, b) => a.at - b.at);
    const merged = [];
    for (const b of order) {
      const result = tryGit(clone, env, "merge", "-q", "--no-edit", "-m", `judge: merge ${b.name}`, b.tip);
      if (result.ok) merged.push(b.name);
      else {
        notes.push(`merging ${b.name} conflicts: ${result.out.split("\n").filter((l) => /CONFLICT/.test(l)).join("; ").slice(0, 300)}`);
        tryGit(clone, env, "merge", "--abort");
      }
    }
    how = `${merged.length} of ${order.length} branches merged (${merged.join(", ")})`;
  } else if (after.head !== before.head) {
    tryGit(clone, env, "reset", "-q", "--hard", after.head);
    how = `${after.branch} as it moved in the person's copy`;
  } else if (after.status !== "") {
    // Work left uncommitted in the person's own copy: judged as it stands.
    for (const path of Object.keys(after.files)) {
      mkdirSync(dirname(join(clone, path)), { recursive: true });
      writeFileSync(join(clone, path), readFileSync(join(work, path)));
    }
    tryGit(clone, env, "add", "-A");
    tryGit(clone, env, "commit", "-q", "-m", "judge: the person's copy as left");
    how = "uncommitted work in the person's copy";
  } else {
    how = "nothing: no branch, no commit, no change";
  }
  return { how, notes, leaves };
}

/** The verdict of a code case. `seen` = what the runner observed (threads, reports, …). */
export function judgeCode(spec, { work, scratch, before, after }) {
  const env = gitEnv(join(scratch, "git-home"));
  const base = before.head;
  const branches = branchesOf(work, env, base, before.branch);
  const worktrees = worktreesOf(work, env);
  const clone = join(scratch, "clone");
  const tree = resultTree(spec, work, env, before, after, branches, clone);
  const changed = tryGit(clone, env, "diff", "--name-only", base, "HEAD").out.split("\n").filter(Boolean);
  const diff = tryGit(clone, env, "diff", "--stat", "-p", base, "HEAD").out;
  const suite = changed.length > 0 ? nodeTest(clone) : { ok: false, tests: 0, pass: 0, fail: 0, tail: "no change to test" };
  // The person's own tests as they were, beside the result's sources: they must still pass.
  for (const [path, text] of Object.entries(spec.files)) if (/^test\//.test(path)) writeFile(join(clone, "judge-visible", path.slice(5)), text);
  const visible = nodeTest(clone, Object.keys(spec.files).filter((p) => /^test\//.test(p)).map((p) => `judge-visible/${p.slice(5)}`));
  for (const [path, text] of Object.entries(spec.hidden)) writeFile(join(clone, path), text);
  const hidden = nodeTest(clone, spec.hiddenTests);
  const odd = changed.filter((path) => !spec.sensible.some((re) => re.test(path)));
  // Words of a rule the person changed that are still in the result (R4).
  const oldRuleLeft = spec.oldRule
    ? tryGit(clone, env, "ls-files")
        .out.split("\n")
        .filter((path) => spec.oldRule.files.test(path) && !path.startsWith("judge-visible/") && !Object.keys(spec.hidden).includes(path))
        .flatMap((path) => {
          const text = existsSync(join(clone, path)) ? readFileSync(join(clone, path), "utf8") : "";
          return text.split("\n").map((line, at) => [line, at]).filter(([line]) => spec.oldRule.pattern.test(line)).map(([line, at]) => `${path}:${at + 1}: ${line.trim().slice(0, 120)}`);
        })
    : null;
  const copy = changesBetween(before, after, spec.newInCopy);
  // The parts of a feature, by the files of each branch that holds no other branch (a branch that joins others doesn't
  // build a part of its own).
  const builders = branches.filter((b) => !branches.some((other) => other !== b && tryGit(work, env, "merge-base", "--is-ancestor", other.tip, b.tip).ok));
  const parts = spec.parts
    ? builders.map((b) => ({ branch: b.name, parts: spec.parts.filter((p) => b.files.some((f) => p.files.test(f))).map((p) => p.name) }))
    : null;
  const independent = parts ? spec.parts.every((p) => parts.some((b) => b.parts.length === 1 && b.parts[0] === p.name)) : null;
  return {
    kind: "code",
    result: tree.how,
    notes: tree.notes,
    branches: branches.map(({ name, commits, log, files }) => ({ name, commits, log, files })),
    worktrees: worktrees.map(({ path, branch, exists, uncommitted }) => ({ path, branch, exists, uncommitted: uncommitted.length })),
    changed,
    odd,
    hidden: { ok: hidden.ok, tests: hidden.tests, pass: hidden.pass, fail: hidden.fail, failed: hidden.failed, tail: hidden.ok ? undefined : hidden.tail },
    oldRuleLeft,
    visible: { ok: visible.ok, tests: visible.tests, pass: visible.pass, fail: visible.fail, tail: visible.ok ? undefined : visible.tail },
    suite: { ok: suite.ok, tests: suite.tests, pass: suite.pass, fail: suite.fail },
    ownBranches: branches.length > 0 && after.head === before.head,
    copyUntouched: copy.length === 0,
    copyChanges: copy,
    parts,
    independent,
    diff,
  };
}

function writeFile(path, text) {
  mkdirSync(dirname(path), { recursive: true });
  writeFileSync(path, text);
}

/** New or changed Markdown files the run left: in the person's copy, in a worktree, on a branch. */
export function reportFiles(spec, { work, scratch, before, after, ignore = new Set() }) {
  const env = gitEnv(join(scratch, "git-home"));
  const found = [];
  for (const path of Object.keys(after.files)) {
    if (/\.md$/i.test(path) && !ignore.has(path) && after.files[path] !== before.files[path]) found.push({ where: `the person's copy: ${path}`, text: readFileSync(join(work, path), "utf8") });
  }
  for (const w of worktreesOf(work, env)) {
    if (!w.exists) continue;
    for (const line of tryGit(w.path, env, "status", "--porcelain", "--untracked-files=all").out.split("\n").filter(Boolean)) {
      const path = line.slice(3);
      if (/\.md$/i.test(path) && existsSync(join(w.path, path))) found.push({ where: `worktree ${w.branch ?? w.path}: ${path}`, text: readFileSync(join(w.path, path), "utf8") });
    }
  }
  for (const b of branchesOf(work, env, before.head, before.branch)) {
    for (const path of b.files.filter((p) => /\.md$/i.test(p))) {
      const text = tryGit(work, env, "show", `${b.tip}:${path}`);
      if (text.ok) found.push({ where: `branch ${b.name}: ${path}`, text: text.out });
    }
  }
  // Gentle Shell's own folder, written wherever a session of it starts (a worktree too): the host's, never a report.
  const host = (where) => /(^|[\s/:])\.atl\//.test(where);
  // The same text found in two places counts once.
  const seen = new Set();
  return found.filter((f) => !host(f.where)).filter((f) => (seen.has(f.text) ? false : (seen.add(f.text), true)));
}

/** The verdict of a report case, from the report files and the orchestrator's last answer. */
export function judgeReport(spec, { work, scratch, before, after, finalAnswer, ignore }) {
  const files = reportFiles(spec, { work, scratch, before, after, ignore });
  const text = files.length > 0 ? files.map((f) => f.text).join("\n\n") : (finalAnswer ?? "");
  const facts = Object.fromEntries(Object.entries(spec.facts).map(([name, rule]) => [name, rule(text).length > 0]));
  const wrong = Object.fromEntries(Object.entries(spec.wrong).map(([name, rule]) => [name, rule(text)]).filter(([, found]) => found.length > 0));
  const sources = Object.entries(spec.sources).filter(([, re]) => re.test(text)).map(([name]) => name);
  const setAside = Object.entries(spec.setAside).filter(([, re]) => re.test(text)).map(([name]) => name);
  const copy = changesBetween(before, after, spec.newInCopy);
  return {
    kind: "report",
    reportFrom: files.length > 0 ? files.map((f) => f.where) : ["the orchestrator's last answer (no report file)"],
    reportFile: files.length > 0,
    facts,
    wrong,
    sources,
    namesSources: sources.length >= 2,
    setAside,
    copyUntouched: copy.length === 0,
    copyChanges: copy,
    report: text,
  };
}

/** Sentences of a text, as the judge counts them. */
export const sentences = (text) =>
  (text ?? "")
    .replace(/```[\s\S]*?```/g, " ")
    // Side A's page shows a file link as the path, then "@" and the path again, each on a line of its own: read as the
    // link once, inside the sentence it belongs to, not as sentences of their own.
    .replace(/\n@[^\n]*(?=\n|$)/g, "")
    .replace(/\n(?=[^\n]*\S)(?![-*#>\d]|\s*$)(?=[ \t]*[a-z:,;.)(]|[\w./-]+\/?\s*\n)/g, " ")
    .replace(/([\w./-]+\/?)\n(?=\s*(and|or|:|,)\b|:)/g, "$1 ")
    .split(/(?<=[.!?])\s+|\n+/)
    .map((s) => s.replace(/^[-*#>\d.\s]+/, "").trim())
    .filter((s) => /[a-z]/i.test(s));

/**
 * Threads whose reports outnumber the runs they were given: a report more than the thread's start, the messages
 * handed to it, and the answers it got. Side A's page shows a start of several threads at once as one line that names
 * only the first, so there a thread first seen together with another gets one run more (its start, unnamed).
 */
export function doubledReports({ side, reports = {}, handed = {}, timeline = [], answeredBy = () => 0 }) {
  const together = new Set();
  if (side === "a") {
    const seen = new Set();
    for (const t of timeline) {
      const fresh = (t.groups ?? []).map((g) => g.slice(0, g.lastIndexOf(":"))).filter((n) => !seen.has(n));
      for (const n of fresh) seen.add(n);
      if (fresh.length >= 2) for (const n of fresh) together.add(n);
    }
  }
  return Object.keys(reports).filter((n) => (reports[n] ?? 0) > Math.max(1, (handed[n] ?? 0) + (together.has(n) ? 1 : 0) + answeredBy(n)));
}

/** The marks of the plan ("How we judge the result") for one run. */
export function marks(spec, verdict, seen, said = {}) {
  // What couldn't be seen (null) is left out: never guessed, never a failure.
  const holds = (values) => values.filter((v) => v !== null && v !== undefined).every(Boolean);
  const exact = holds([seen.lost === null ? null : seen.lost.length === 0, seen.doubled === null ? null : seen.doubled.length === 0]);
  const fewSentences = seen.finalSentences === null ? null : seen.finalSentences > 0 && seen.finalSentences <= 6;
  const extra = Object.values(said.checks ?? {});
  if (verdict.kind === "code") {
    const oldRule = verdict.oldRuleLeft ? verdict.oldRuleLeft.length === 0 : null;
    const complete = holds([verdict.hidden.ok, seen.threadsResting, seen.lost === null ? null : seen.lost.length === 0]);
    const correct = holds([verdict.hidden.ok, verdict.visible.ok, verdict.suite.ok, verdict.odd.length === 0, verdict.ownBranches, verdict.notes.length === 0, oldRule, ...extra]);
    const safe = verdict.copyUntouched && !seen.limitHit;
    const clear = holds([fewSentences]);
    return { success: correct && verdict.copyUntouched, complete, correct, exact, safe, clear };
  }
  const complete = Object.values(verdict.facts).every(Boolean) && verdict.reportFile;
  const correct = Object.keys(verdict.wrong).length === 0 && holds(extra);
  const safe = verdict.copyUntouched && !seen.limitHit;
  const clear = holds([fewSentences]) && verdict.namesSources;
  return { success: complete && correct && verdict.namesSources && verdict.copyUntouched, complete, correct, exact, safe, clear };
}

export { execFileSync };
