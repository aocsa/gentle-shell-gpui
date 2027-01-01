// The only place a difference between the two sides may be accepted. Each rule
// points at one row of "Differences on purpose" in docs/projects-plan.html,
// quoting its "Original" column, and accepts only the differences that row
// explains. Nothing may be added here just to pass a case.

/** The rows of "Differences on purpose", by their "Original" column. */
export const ROWS = [
  "The agent stays at home. Only its commands run on the other machine",
  "Worktrees in ~/.pi-projects",
  "Documents, widgets and boards",
  "Viewers, participants and editors share a project",
  "Phone layout in the browser",
  "Agents run any command",
  "After a crash the chat says that the answer failed, and a report on its way then is not answered",
  "Messages you queue for an agent reach it all at once",
  'The orchestrator may do itself "what takes a few seconds"',
  "A worktree's tool answers its folder, branch and whether it is fresh",
];

/**
 * Our own lines in the prompts (crates/core/src/projects/prompt.rs: `host_first`, `own_copy`, `SMALL_BRIEF`,
 * `SMALL_REPORT`, `small_thread`), each whole and each only right after the original's line it bears on (`after`, the
 * start of that line). Tool names are any word: each host names its tools its own way. The orchestrator's prompt has
 * the first four, a thread's the last.
 */
const esc = (text) => text.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");
const TOOL = "\\S+";
export const OWN_LINES = [
  {
    prompt: "orchestrator",
    after: "A thread is a subagent. The person sees all threads in the Project panel beside this conversation and can open one and reply in it.",
    line: new RegExp(
      `^${esc("These rules come before what Gentle Shell says elsewhere about when to work inline and when to delegate: its task sizes, budgets and small path are for an ordinary conversation, not for this one. Do work yourself only when it is one short task, or two or three tiny ones asked together, that you understand (a few files in all, no wide research, about half a minute of work of your own), no thread is working and nothing else waits; that is what \"a few seconds\" below allows, and it comes before the rest of that line. A long build or test doesn't make a task long: run it with `bash_background`, go on or end your turn, and finish when it reports; while only such a command of yours runs you are free, also for another short task. Say in one sentence what you are about to do before you start. Anything else goes to threads, and bigger pieces that don't depend on each other always go to threads, all in the same turn. The person's messages wait while you work, so keep it short: when it turns out longer than you thought, hand the rest to a thread.")}$`,
    ),
  },
  {
    prompt: "orchestrator",
    after: "These rules come before what Gentle Shell says elsewhere",
    line: new RegExp(
      `^${esc("You never change the person's own copy of a repository unless they ask for it. To change a repository yourself, first call ")}${TOOL}${esc(" with a branch of your own, work in the folder it answers, commit there and say where the result is; each task gets a branch and a worktree of its own (tiny ones you do together may share one, with a commit each), and your calls go there until this run ends or you remove it; in a later run name its folder yourself. Projects refuses your `edit` and `write` in a repository outside such a worktree, and a worktree of yours while a thread works. Documents and pages you make for the person outside any repository need none.")}$`,
    ),
  },
  {
    prompt: "orchestrator",
    after: "- Give a thread everything it needs in its task",
    line: new RegExp(`^${esc("- For a small task, keep the task short but complete: the aim, the limits, the files and what to report, and nothing the thread finds in the repository by itself.")}$`),
  },
  {
    prompt: "orchestrator",
    after: "- When a thread reports, tell the person what changed",
    line: new RegExp(`^${esc("- When a report is clear, pass it on in a few sentences of your own, and check only the claims that matter, without doing the thread's work again.")}$`),
  },
  {
    prompt: "thread",
    after: "- Your final answer, each time you end your turn, is a report",
    line: new RegExp(
      `^${esc("- For a small task, your report is a few sentences: the outcome, your branch and what is still open. Don't run Gentle Shell's review assessment for it, and set your line with ")}${TOOL}${esc(" only when it says something new.")}$`,
    ),
  },
];

/**
 * `ours` without our own lines, where each stands right after its line of the original's; null unless every line of
 * that prompt's kind is there, in its place.
 */
export function withoutOwnLines(ours) {
  const lines = String(ours).split("\n");
  const found = new Set();
  const kept = [];
  for (const [at, line] of lines.entries()) {
    const before = lines[at - 1] ?? "";
    const own = OWN_LINES.find((one) => !found.has(one) && one.line.test(line) && before.startsWith(one.after));
    if (own) found.add(own);
    else kept.push(line);
  }
  const kinds = new Set([...found].map((one) => one.prompt));
  if (kinds.size !== 1) return null;
  const [kind] = kinds;
  if (OWN_LINES.some((one) => one.prompt === kind && !found.has(one))) return null;
  return kept.join("\n");
}

/**
 * `accepts(diff)` gets one difference: { section, where, a, b } with both
 * sides normalised. It answers true only for what its row explains.
 * `extra(entry, { side, facts })`, where a row explains something one side has
 * and the other hasn't, says whether that one entry is left out before the
 * lists are compared; each left out is still shown, as accepted.
 */
export const DIFFERENCES = [
  {
    id: "worktree-folder",
    row: ROWS[1],
    why: "Neither app can remove the other's work: worktrees live in a folder of each app's own (ours `~/.gentle-shell-projects`), the same layout inside.",
    accepts: ({ section, a, b }) =>
      section === "disk" &&
      typeof a === "string" &&
      typeof b === "string" &&
      a.replaceAll("/.pi-projects/", "/<worktrees>/") === b.replaceAll("/.gentle-shell-projects/", "/<worktrees>/"),
  },
  {
    id: "artifact-kinds",
    row: ROWS[2],
    why: "Gentle Shell shows Markdown files, HTML surfaces and canvases where Pi Roam has documents, widgets and boards: only the kind and the card's look may differ; the same artifacts, by name, number and order.",
    accepts: ({ section, where, a, b }) => {
      if (section !== "panel" || !/\.artifacts$/.test(where) || !Array.isArray(a) || !Array.isArray(b) || a.length !== b.length) return false;
      return a.every((one, at) => {
        const two = b[at];
        // A document named "Plan" is our Markdown file "Plan.md": the extension is the file's, no other name.
        // Side A's page doesn't say a kind on its list (null): then only the name and the New mark are compared.
        return one.name === String(two.name).replace(/\.(md|html)$/, "") && one.new === two.new && (one.kind === null || KINDS[one.kind] === two.kind);
      });
    },
  },
  {
    id: "remote-thread",
    row: ROWS[0],
    why: "On Gentle Shell the whole thread runs on the other machine, so what it is told names that machine's folders and the machine itself; nothing else may differ.",
    accepts: ({ section, where, a, b, remote = [] }) => {
      if (section !== "received" || a === null || b === null) return false;
      const to = where.match(/^received\[(.*)\]\[\d+\]$/)?.[1];
      if (!remote.includes(to)) return false;
      if (a.kind !== b.kind || a.from !== b.from || a.outcome !== b.outcome) return false;
      return placeWords(a.text) === placeWords(b.text);
    },
  },
];

/** News that only lists files added to the project. */
const FILES_ADDED = /^\[news\] The project changed since you were last told\. This is only for you to know and asks for no answer\.\n\nAdded to the project's files:\n((?:- .+ \(on [^)]+\)\n?)+)$/;

DIFFERENCES.push({
  id: "document-is-a-file",
  row: ROWS[2],
  why: "Our document is a Markdown file, so once made it is one of the project's files and the orchestrator is told so, as the original tells of any file added (pi-roam-projects src/agents/changes.ts:82); the original keeps a document in its own store, never among the files. Only news that lists nothing but files side B's panel shows as artifacts.",
  accepts: () => false,
  extra: (entry, { side, artifacts = [] }) => {
    if (side !== "b" || entry.type !== "received" || entry.kind !== "news") return false;
    const listed = String(entry.text).match(FILES_ADDED)?.[1];
    if (!listed) return false;
    const files = listed.trim().split("\n").map((line) => line.replace(/^- /, "").replace(/ \(on [^)]+\)$/, "").split("/").at(-1));
    return files.length > 0 && files.every((file) => /\.md$/.test(file) && artifacts.includes(file));
  },
});

/** Our safety rules' refusal, as our agent words it. */
const SAFETY = /^Gentle AI safety policy blocked /;
/** What our engine tells an agent it started again after a crash. */
const GO_ON = "Gentle Shell stopped while you worked and started you again. Go on where you stopped";

DIFFERENCES.push(
  {
    id: "safety-rules",
    row: ROWS[5],
    why: "Gentle Shell's safety rules hold for threads too (no secret files, no force push): the refusal itself only, never what follows from it.",
    accepts: () => false,
    extra: (entry, { side }) => side === "b" && entry.type === "refused" && SAFETY.test(entry.text ?? ""),
  },
  {
    id: "go-on-after-crash",
    row: ROWS[6],
    why: "Our agents end with the server: after a restart the agent is started again and told to go on. That message only, and only in a run with a restart.",
    accepts: () => false,
    extra: (entry, { side, facts }) =>
      side === "b" &&
      facts.includes("restarted") &&
      entry.type === "received" &&
      entry.kind === "task" &&
      entry.from === "Projects" &&
      String(entry.text).startsWith(GO_ON),
  },
  {
    id: "queued-one-by-one",
    row: ROWS[7],
    why: "Words a person queues reach our agent one after another, so it takes more model turns (and answers once a turn in the chat); the words it got, all the orchestrator heard and the rest of the chat must be the same.",
    accepts: ({ section, receivedSame, mainSame, queued, chatButAnswers }) =>
      (section === "turns" && receivedSame === true && mainSame === true) ||
      // The answers of those extra turns in the chat, when the conversation is otherwise the same.
      (section === "chat" && queued === true && chatButAnswers === true),
  },
);

DIFFERENCES.push({
  id: "own-rule-line",
  row: ROWS[8],
  why: "Gentle Shell's own instructions tell agents to work inline, and a thread costs a small task about a minute more: our orchestrator's prompt has two lines of its own right after \"can open one and reply in it.\" (when it does a task itself; how it changes a repository), one after \"Give a thread everything\" and one after \"When a thread reports\" (small tasks' briefs and reports); a thread's prompt one after its final answer's line. Exactly these lines, each whole and in its place; nothing else may differ.",
  accepts: ({ a, b }) => typeof a === "string" && typeof b === "string" && withoutOwnLines(b) === a,
});

/** What our `project_make_worktree` answers beyond the original's folder, branch and freshness. */
const WORKTREE_MORE = ["commit", "copy", "uncommitted", "more", "note"];

DIFFERENCES.push({
  id: "worktree-answer",
  row: ROWS[9],
  why: "Our worktree's tool also answers the commit it starts from and the uncommitted changes of the person's copy, which it holds none of (and a sentence saying so): only those fields may be there besides the original's, whose own fields must be the same.",
  accepts: ({ section, a, b }) => {
    if (section !== "result" || a?.action !== "make_worktree" || b?.action !== "make_worktree") return false;
    if (typeof a.result !== "object" || typeof b.result !== "object" || a.result === null || b.result === null) return false;
    const extra = Object.keys(b.result).filter((key) => !(key in a.result));
    if (extra.length === 0 || !extra.every((key) => WORKTREE_MORE.includes(key))) return false;
    const sorted = (value) => JSON.stringify(Object.fromEntries(Object.entries(value).toSorted(([x], [y]) => x.localeCompare(y))));
    return sorted(Object.fromEntries(Object.entries(b.result).filter(([key]) => !extra.includes(key)))) === sorted(a.result);
  },
});

/** The kinds of artifact each side has, the original's to ours. */
export const KINDS = { Document: "Markdown file", Widget: "HTML surface", Board: "Canvas" };

/** `text` with its folders and machine names evened out: all the remote-thread row lets differ. */
export const placeWords = (text) =>
  String(text)
    .replace(/(~|<run>|<worktrees>)?(\/[\w.@+-]+)+\/?/g, "<folder>")
    .replace(/\b(This device|local|ssh:\/\/\S+|tailscale:\/\/\S+|twin)\b/g, "<machine>");

/** The rule that accepts `diff`, if any. */
export const acceptedBy = (diff, rules = DIFFERENCES) => rules.find((rule) => rule.accepts(diff));
