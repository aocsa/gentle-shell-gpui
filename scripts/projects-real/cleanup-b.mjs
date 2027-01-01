// What a real side-B run left in the person's HOME that belongs to it alone,
// found by name only (nothing under ~/.gentle-shell is opened or read):
// - the conversation folders Gentle Shell names after the run's sample folders,
//   ~/.gentle-shell/agent/sessions/--tmp-roam-ab-real-<stamp>-…--
// - the threads' worktrees of the run's sample repositories, under
//   ~/.gentle-shell-projects/<folder>/, as `git worktree list` of those
//   repositories names them.
// Prints the list and the commands. With --apply it removes exactly those (the
// worktrees through git), and nothing else.
//   node scripts/projects-real/cleanup-b.mjs --stamp <run stamp> [--apply]
import { spawnSync } from "node:child_process";
import { existsSync, readdirSync, rmSync } from "node:fs";
import { homedir } from "node:os";
import { join } from "node:path";
import { PATHS } from "./lib/env.mjs";
import { worktreesOf } from "./lib/judge.mjs";
import { gitEnv } from "./lib/sample.mjs";

const argv = process.argv.slice(2);
const stamp = argv[argv.indexOf("--stamp") + 1];
const apply = argv.includes("--apply");
if (!argv.includes("--stamp") || !stamp) throw new Error("--stamp <the run's stamp, as in /tmp/roam/ab/real/<stamp>>");
const runDir = join(PATHS.root, "real", stamp);
if (!existsSync(runDir)) throw new Error(`no run folder ${runDir}`);

const home = process.env.REAL_B_HOME ?? homedir();
const env = gitEnv(join(runDir, "cleanup-git-home"));
const found = { sessions: [], worktrees: [] };
// The sample repositories of the run's side-B cases.
for (const caseDir of readdirSync(runDir).filter((n) => n.endsWith("-b"))) {
  const repos = join(runDir, caseDir, "repo");
  if (!existsSync(repos)) continue;
  for (const folder of readdirSync(repos).filter((n) => !n.startsWith("."))) {
    const repo = join(repos, folder);
    for (const w of worktreesOf(repo, env)) if (w.path.startsWith(join(home, ".gentle-shell-projects"))) found.worktrees.push({ repo, path: w.path });
  }
}
// Conversation folders named after this run's folders: by name only.
const sessions = join(home, ".gentle-shell", "agent", "sessions");
const mark = `-tmp-roam-ab-real-${stamp.replace(/[^a-zA-Z0-9]/g, "-")}-`;
if (existsSync(sessions)) for (const name of readdirSync(sessions)) if (name.includes(mark)) found.sessions.push(join(sessions, name));

for (const w of found.worktrees) console.log(`git -C ${JSON.stringify(w.repo)} worktree remove --force ${JSON.stringify(w.path)}`);
for (const s of found.sessions) console.log(`rm -rf ${JSON.stringify(s)}`);
if (found.worktrees.length + found.sessions.length === 0) console.log("nothing of this run found");
if (apply) {
  for (const w of found.worktrees) spawnSync("git", ["-C", w.repo, "worktree", "remove", "--force", w.path], { env, stdio: "inherit" });
  for (const s of found.sessions) if (s.includes(mark) && s.startsWith(sessions)) rmSync(s, { recursive: true, force: true });
  console.log(`removed ${found.worktrees.length} worktrees and ${found.sessions.length} conversation folders`);
}
