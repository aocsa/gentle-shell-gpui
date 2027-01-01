// What the runner sees of the work from outside, in files and git only: whether
// any thread has made its first commit or file change. Used to time a second
// message (R4) on every side, side C included.
import { existsSync } from "node:fs";
import { join } from "node:path";
import { branchesOf, worktreesOf } from "./judge.mjs";
import { changesBetween, gitEnv, snapshot } from "./sample.mjs";

/** Gentle Shell's own folder in any session's folder: never work of an agent. */
const HOST = /(^|\/)\.atl\//;

/**
 * Whether work has started in `repo` since `before` (its snapshot before the first message): a commit on any branch,
 * an uncommitted change in any worktree, or a change in the person's copy. Answers a short reason, or null.
 */
export function workStarted(repo, before, scratch) {
  const env = gitEnv(join(scratch, "git-home"));
  const branches = branchesOf(repo, env, before.head, before.branch);
  if (branches.length > 0) return `a commit on ${branches.toSorted((x, y) => x.at - y.at)[0].name}`;
  for (const w of worktreesOf(repo, env)) {
    const changed = w.uncommitted.filter((line) => !HOST.test(line.slice(3)));
    if (w.exists && changed.length > 0) return `a change in the worktree of ${w.branch ?? w.path}`;
  }
  if (!existsSync(repo)) return null;
  const now = snapshot(repo, join(scratch, "git-home"));
  const changes = changesBetween(before, now).filter((c) => !HOST.test(c.replace(/^(added|changed|removed) /, "")));
  return changes.length > 0 ? `a change in the project folder: ${changes[0]}` : null;
}
