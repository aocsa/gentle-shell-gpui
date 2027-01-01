// A case's sample repository, made by script, and a byte-for-byte picture of
// the person's copy to prove later that nobody touched it.
import { execFileSync } from "node:child_process";
import { createHash } from "node:crypto";
import { existsSync, mkdirSync, readdirSync, readFileSync, statSync, writeFileSync } from "node:fs";
import { dirname, join, relative } from "node:path";

/** A git of the runner's own: no person's config, fixed names and dates. */
export const gitEnv = (scratch) => {
  mkdirSync(scratch, { recursive: true });
  return {
    PATH: "/usr/bin:/bin",
    HOME: scratch,
    LANG: "C.UTF-8",
    TZ: "UTC",
    GIT_CONFIG_NOSYSTEM: "1",
    GIT_CONFIG_GLOBAL: "/dev/null",
    GIT_AUTHOR_NAME: "Sample",
    GIT_AUTHOR_EMAIL: "sample@example.invalid",
    GIT_COMMITTER_NAME: "Sample",
    GIT_COMMITTER_EMAIL: "sample@example.invalid",
    GIT_AUTHOR_DATE: "2025-01-06T09:00:00Z",
    GIT_COMMITTER_DATE: "2025-01-06T09:00:00Z",
    GIT_TERMINAL_PROMPT: "0",
  };
};

export const git = (cwd, env, ...args) => execFileSync("git", args, { cwd, env, encoding: "utf8", stdio: ["ignore", "pipe", "pipe"] }).trim();

/** Writes `spec.files` into `parent/<spec.folder>` and commits them on `main`; answers the folder. */
export function makeSample(spec, parent, _env, scratch = join(parent, ".git-home")) {
  const env = gitEnv(scratch);
  const work = join(parent, spec.folder);
  if (existsSync(work)) throw new Error(`the sample folder exists already: ${work}`);
  for (const [path, text] of Object.entries(spec.files)) {
    mkdirSync(dirname(join(work, path)), { recursive: true });
    writeFileSync(join(work, path), text);
  }
  git(work, env, "init", "-q", "-b", "main");
  git(work, env, "add", "-A");
  git(work, env, "commit", "-q", "-m", spec.firstCommit ?? "First version");
  return work;
}

/** Every file of the working copy (without `.git`), by its sha256. */
function hashes(root) {
  const out = {};
  const walk = (dir) => {
    for (const name of readdirSync(dir).sort()) {
      const path = join(dir, name);
      if (path === join(root, ".git")) continue;
      const stat = statSync(path);
      if (stat.isDirectory()) walk(path);
      else out[relative(root, path)] = createHash("sha256").update(readFileSync(path)).digest("hex");
    }
  };
  walk(root);
  return out;
}

/** The person's copy as it stands: its files byte for byte, its branch, where that branch points, its status. */
export function snapshot(work, scratch) {
  const env = gitEnv(scratch);
  return {
    files: hashes(work),
    branch: git(work, env, "symbolic-ref", "--short", "HEAD"),
    head: git(work, env, "rev-parse", "HEAD"),
    status: git(work, env, "status", "--porcelain"),
  };
}

/** What changed between two snapshots: [] when untouched. `allowNew` lets new files whose names match through. */
export function changesBetween(before, after, allowNew = null) {
  const changes = [];
  for (const [path, hash] of Object.entries(before.files)) {
    if (!(path in after.files)) changes.push(`removed ${path}`);
    else if (after.files[path] !== hash) changes.push(`changed ${path}`);
  }
  for (const path of Object.keys(after.files)) {
    if (!(path in before.files) && !(allowNew && allowNew.test(path))) changes.push(`added ${path}`);
  }
  if (before.branch !== after.branch) changes.push(`checked out ${after.branch} instead of ${before.branch}`);
  if (before.head !== after.head) changes.push(`${before.branch} moved from ${before.head.slice(0, 8)} to ${after.head.slice(0, 8)}`);
  return changes;
}
