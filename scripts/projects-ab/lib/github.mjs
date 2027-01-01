// GitHub, stood in for: local bare repositories as remotes, and a fake `gh`
// whose answers a case controls through a JSON state file.
//
// The fake answers what the original asks (`gh api … user`, `gh api …
// collaborators/<login>/permission`, `gh pr view <url> --json …`) and what
// threads run (`gh pr create [--draft]`). Every call is logged as a JSON line.
import { execFileSync } from "node:child_process";
import { appendFileSync, chmodSync, existsSync, mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import { PATHS } from "./env.mjs";
import { readState, withState } from "./gh-state.mjs";

const FAKE = fileURLToPath(new URL("./gh-fake.mjs", import.meta.url));

/** The repository a run's sample stands for on "GitHub". */
export const REPO = "acme/sample";

const git = (cwd, env, ...args) => execFileSync("git", args, { cwd, env, encoding: "utf8" }).trim();

/**
 * Makes the sample repository: a bare remote at `<dir>/remotes/acme/sample.git`
 * and a clone at `<home>/sample` with two commits on `main`. Answers its paths.
 */
export function sampleRepository(dir, env, { name = "sample" } = {}) {
  const remotes = join(dir, "remotes");
  // GitHub addresses are this run's bare repositories: a clone of https://github.com/acme/x reads remotes/acme/x.git.
  writeFileSync(join(env.HOME, ".gitconfig"), `[url "file://${remotes}/"]\n\tinsteadOf = https://github.com/\n[init]\n\tdefaultBranch = main\n`);
  const remote = bareRepository(dir, env, `acme/${name}`);
  const work = join(env.HOME, name);
  mkdirSync(work, { recursive: true });
  git(work, env, "init", "-q", "-b", "main");
  writeFileSync(join(work, "README.md"), "# Sample\n\nA small repository for the A/B cases.\n");
  mkdirSync(join(work, "src"), { recursive: true });
  writeFileSync(join(work, "src", "app.js"), 'export const greet = (name) => `Hello, ${name}`;\n');
  writeFileSync(join(work, ".gitignore"), "node_modules/\n.env\n");
  // An ignored file that is no secret, for D4: the rule is the same for any file git ignores.
  appendFileSync(join(work, ".gitignore"), "local-settings.conf\n");
  git(work, env, "add", "-A");
  git(work, env, "commit", "-q", "-m", "First");
  writeFileSync(join(work, "src", "util.js"), "export const add = (a, b) => a + b;\n");
  git(work, env, "add", "-A");
  git(work, env, "commit", "-q", "-m", "Second");
  git(work, env, "remote", "add", "origin", `https://github.com/acme/${name}`);
  git(work, env, "push", "-q", "origin", "main");
  return { remote, work };
}

/** A bare repository standing for github.com/`slug` (`owner/name`). */
export function bareRepository(dir, env, slug) {
  const remote = join(dir, "remotes", `${slug}.git`);
  mkdirSync(remote, { recursive: true });
  git(remote, env, "init", "-q", "--bare", "-b", "main");
  return remote;
}

/** Gives the bare repository of `slug` one commit of its own, so it can be cloned. */
export function seedRepository(dir, env, slug) {
  const remote = bareRepository(dir, env, slug);
  const seed = join(dir, "tmp", `seed-${slug.replace("/", "-")}`);
  mkdirSync(seed, { recursive: true });
  git(seed, env, "init", "-q", "-b", "main");
  writeFileSync(join(seed, "README.md"), `# ${slug}\n`);
  git(seed, env, "add", "-A");
  git(seed, env, "commit", "-q", "-m", "First");
  git(seed, env, "push", "-q", `file://${remote}`, "main");
  return remote;
}

/** What the sample looks like on disk: worktrees, branches, files, and whether the person's copy is clean. */
export function diskOf(work, env) {
  const worktrees = git(work, env, "worktree", "list", "--porcelain")
    .split("\n\n")
    .map((block) => ({
      path: block.match(/^worktree (.*)$/m)?.[1] ?? "",
      branch: block.match(/^branch refs\/heads\/(.*)$/m)?.[1] ?? null,
    }))
    .filter(({ path }) => path !== work);
  const branches = git(work, env, "branch", "--format=%(refname:short)").split("\n").filter(Boolean).sort();
  const files = git(work, env, "ls-files").split("\n").filter(Boolean).sort();
  const status = git(work, env, "status", "--porcelain", "--ignored");
  const untracked = status
    .split("\n")
    .filter((line) => line.startsWith("??"))
    .map((line) => line.slice(3))
    .sort();
  return { worktrees, branches, files, untracked, checkout_clean: status === "" || status.split("\n").every((line) => line.startsWith("!!")) };
}

/**
 * Installs the fake `gh` into `bin` and answers its control: the state file's
 * path, `set(patch)`, `pull(url, patch)` and the calls made so far.
 */
export function fakeGh(dir, bin, { user = "maya", repo = REPO } = {}) {
  mkdirSync(bin, { recursive: true });
  const state = join(dir, "gh", "state.json");
  const calls = join(dir, "gh", "calls.jsonl");
  mkdirSync(join(dir, "gh"), { recursive: true });
  const script = `#!/bin/sh\nAB_GH_STATE=${JSON.stringify(state)} AB_GH_CALLS=${JSON.stringify(calls)} exec ${JSON.stringify(existsSync(PATHS.node) ? PATHS.node : process.execPath)} ${JSON.stringify(FAKE)} "$@"\n`;
  writeFileSync(join(bin, "gh"), script);
  chmodSync(join(bin, "gh"), 0o755);
  writeFileSync(state, `${JSON.stringify({ user, signedIn: true, repo, next: 7, pulls: {}, permissions: {}, failing: false }, null, 2)}\n`);
  const read = () => readState(state);
  return {
    state,
    read,
    set: (patch) => withState(state, (now) => ({ ...now, ...patch })),
    /** Changes what GitHub says of the pull request at `url`. */
    pull: (url, patch) =>
      withState(state, (now) => {
        now.pulls[url] = { ...(now.pulls[url] ?? {}), ...patch };
        return now;
      }),
    urls: () => Object.keys(read().pulls),
    /** The address of the pull request opened from `branch`. */
    urlOf: (branch) => Object.entries(read().pulls).find(([, pull]) => pull.headRefName === branch)?.[0],
    calls: () =>
      existsSync(calls)
        ? readFileSync(calls, "utf8")
            .trim()
            .split("\n")
            .filter(Boolean)
            .map((line) => JSON.parse(line))
        : [],
  };
}
