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
];

/**
 * `accepts(diff)` gets one difference: { section, where, a, b } with both
 * sides normalised. It answers true only for what its row explains.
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
        return one.name === two.name && one.new === two.new && KINDS[one.kind] === two.kind;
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

/** The kinds of artifact each side has, the original's to ours. */
export const KINDS = { Document: "Markdown file", Widget: "HTML surface", Board: "Canvas" };

/** `text` with its folders and machine names evened out: all the remote-thread row lets differ. */
export const placeWords = (text) =>
  String(text)
    .replace(/(~|<run>|<worktrees>)?(\/[\w.@+-]+)+\/?/g, "<folder>")
    .replace(/\b(This device|local|ssh:\/\/\S+|tailscale:\/\/\S+|twin)\b/g, "<machine>");

/** The rule that accepts `diff`, if any. */
export const acceptedBy = (diff, rules = DIFFERENCES) => rules.find((rule) => rule.accepts(diff));
