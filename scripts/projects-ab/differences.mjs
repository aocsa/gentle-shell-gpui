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
    why: "Neither app can remove the other's work: worktrees live in a folder of each app's own, the same layout inside.",
    accepts: ({ section, a, b }) =>
      section === "disk" &&
      typeof a === "string" &&
      typeof b === "string" &&
      a.replace(/\/\.pi-projects\//, "/<worktrees>/") === b.replace(/\/\.gentle-projects\//, "/<worktrees>/"),
  },
  {
    id: "artifact-kinds",
    row: ROWS[2],
    why: "Gentle Shell shows Markdown files, HTML surfaces and canvases where Pi Roam has documents, widgets and boards.",
    accepts: ({ section, where }) => section === "panel" && /\.artifacts\b/.test(where),
  },
  {
    id: "remote-thread",
    row: ROWS[0],
    why: "On Gentle Shell the whole thread runs on the other machine, so what its folder looks like there may differ.",
    accepts: ({ section, where }) => section === "received" && /\[remote\]/.test(where),
  },
];

/** The rule that accepts `diff`, if any. */
export const acceptedBy = (diff, rules = DIFFERENCES) => rules.find((rule) => rule.accepts(diff));
