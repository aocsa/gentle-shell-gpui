// The fake `gh` itself: answers from the state file the case controls.
// Not a module to import; `github.mjs` installs a shell stub that runs it.
import { execFileSync } from "node:child_process";
import { appendFileSync } from "node:fs";
import { readState, withState } from "./gh-state.mjs";

const statePath = process.env.AB_GH_STATE;
const args = process.argv.slice(2);
appendFileSync(process.env.AB_GH_CALLS, `${JSON.stringify({ args, cwd: process.cwd() })}\n`);
const state = readState(statePath);
const out = (text) => process.stdout.write(`${text}\n`);
const fail = (text, code = 1) => {
  process.stderr.write(`${text}\n`);
  process.exit(code);
};

if (state.failing) fail("error connecting to api.github.com");
if (args[0] === "api") {
  const path = args.find((arg, at) => at > 0 && !arg.startsWith("-") && args[at - 1] !== "--hostname" && args[at - 1] !== "--jq");
  if (!state.signedIn) fail("You are not logged into any GitHub hosts. To log in, run: gh auth login", 4);
  if (path === "user") out(state.user);
  else {
    const login = path?.match(/collaborators\/([^/]+)\/permission$/)?.[1];
    const may = login === undefined ? undefined : state.permissions[decodeURIComponent(login)];
    if (may === undefined) fail("HTTP 403: Must have push access to view collaborator permission.");
    out(may);
  }
} else if (args[0] === "pr" && args[1] === "create") {
  if (!state.signedIn) fail("You are not logged into any GitHub hosts.", 4);
  let head = "";
  try {
    head = execFileSync("git", ["rev-parse", "HEAD"], { encoding: "utf8" }).trim();
  } catch {
    head = "0000000000000000000000000000000000000000";
  }
  let branch = "";
  try {
    branch = execFileSync("git", ["rev-parse", "--abbrev-ref", "HEAD"], { encoding: "utf8" }).trim();
  } catch {
    branch = "";
  }
  const title = args.includes("--title") ? args[args.indexOf("--title") + 1] : "A change";
  // Three threads may open pull requests at once: the number is taken under the lock.
  let url;
  withState(statePath, (now) => {
    url = `https://github.com/${now.repo}/pull/${now.next}`;
    now.next += 1;
    now.pulls[url] = {
      state: "OPEN",
      isDraft: args.includes("--draft"),
      title,
      author: { login: now.user },
      headRefOid: head,
      // The branch it was opened from: cases tie a pull request to its thread by it, never by its number.
      headRefName: branch,
      statusCheckRollup: [],
      mergeable: "MERGEABLE",
      comments: [],
      reviews: [],
    };
    return now;
  });
  out(url);
} else if (args[0] === "pr" && args[1] === "view") {
  if (!state.signedIn) fail("You are not logged into any GitHub hosts.", 4);
  const url = args[2];
  const pull = state.pulls[url];
  if (pull === undefined) fail(`GraphQL: Could not resolve to a PullRequest (${url})`);
  out(JSON.stringify({ url: pull.url ?? url, ...pull }));
} else if (args[0] === "auth" && args[1] === "status") {
  if (!state.signedIn) fail("You are not logged into any GitHub hosts.", 1);
  out(`Logged in to github.com account ${state.user}`);
} else {
  fail(`fake gh: not handled: ${args.join(" ")}`);
}
