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
  "A run goes on silently after a crash",
  "Messages you queue for an agent reach it all at once",
  'The orchestrator may do itself "what takes a few seconds"',
];

/** Our one line in the orchestrator's prompt, right after "can open one and reply in it.": its own line, whole. */
const OWN_RULE_LINE = /\n?These rules come before what Gentle Shell says elsewhere about when to work inline[^\n]*/;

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
  why: "Gentle Shell's own instructions tell agents to work inline; our orchestrator's prompt says once that Projects' rules come first. That line only, right after \"can open one and reply in it.\"; nothing else may differ.",
  accepts: ({ a, b }) =>
    typeof a === "string" &&
    typeof b === "string" &&
    OWN_RULE_LINE.test(b) &&
    /can open one and reply in it\.\s*\n?These rules come before/.test(b) &&
    b.replace(OWN_RULE_LINE, "") === a,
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
