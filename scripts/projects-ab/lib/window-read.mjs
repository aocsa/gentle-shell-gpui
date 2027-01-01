// Side B's window read as a screen reader reads it: the app's accessibility
// tree over AT-SPI (lib/atspi-tree.py), turned into what side A's page gives
// (lib/page-read.mjs). Pure: the nodes come in, the reading goes out. The
// words it looks for are the app's English catalog's (crates/core/locales/en.json).

/** A node list with children, from atspi-tree.py's lines. */
export function treeOf(lines) {
  const nodes = lines.filter((n) => n && n.ix !== undefined);
  const byIx = new Map(nodes.map((node) => [node.ix, node]));
  for (const node of nodes) node.children = [];
  for (const node of nodes) byIx.get(node.parent)?.children.push(node);
  return nodes;
}

/** Every descendant of `node`, depth first. */
export function below(node) {
  const out = [];
  const walk = (one) => {
    for (const child of one.children ?? []) {
      out.push(child);
      walk(child);
    }
  };
  walk(node);
  return out;
}

const shown = (node) => node.box && node.box[2] > 0 && node.box[3] > 0;

/** The Project panel: the landmark "Project". */
export const panelNode = (nodes) => nodes.find((n) => n.role === "landmark" && n.name === "Project");

const GROUPS = {
  "Waiting on you": "needs",
  "Ready for review": "ready",
  "On hold": "waiting",
  Failed: "failed",
  Working: "working",
  Idle: "idle",
  Resolved: "resolved",
};
const GROUP_HEADING = new RegExp(`^(${Object.keys(GROUPS).join("|")}) · (\\d+)$`);
const STANDS = ["Waiting on you", "Ready for review", "On hold", "Failed", "Finished", "Resolved", "Working", "No news since it started", "Just started"];
const PULL = /^Pull request #?(\w+), (open|draft|merged|closed|status unknown)$/;
const CHECKS = /^checks (running|passed|failed)$/;
const TIME = /^(just now|now|\d+ ?(s|sec|secs|m|min|mins|h|hr|d|day|days)( ago)?|yesterday)$/;

/**
 * A thread row's label ("name, state[, quiet for …], line, n of m done,
 * machine, Offline: why, Pull request #n, state…, New activity, time") read
 * back, given the thread's name (from its Open button) and known machine names.
 */
export function parseRow(label, name, machines = []) {
  let rest = label.startsWith(`${name}, `) ? label.slice(name.length + 2) : label;
  const stand = STANDS.find((one) => rest === one || rest.startsWith(`${one}, `)) ?? null;
  if (stand) rest = rest.slice(stand.length).replace(/^, /, "");
  let quiet = null;
  const quietMatch = rest.match(/^quiet for ([^,]+)(, |$)/);
  if (quietMatch) {
    quiet = `${stand}, quiet for ${quietMatch[1]}`;
    rest = rest.slice(quietMatch[0].length);
  }
  if (stand === "No news since it started") quiet = stand;
  const parts = rest === "" ? [] : rest.split(", ");
  const out = { stand, quiet, line: "", steps: null, machine: null, offline: null, pulls: [], unread: false, time: null };
  // From the end: the time, the dot, the pull requests, offline.
  if (parts.length && TIME.test(parts.at(-1))) out.time = parts.pop();
  if (parts.at(-1) === "New activity") {
    out.unread = true;
    parts.pop();
  }
  const kept = [];
  for (let at = 0; at < parts.length; at++) {
    // "Pull request 7, open[, checks passed]": the state is a part of its own.
    if (/^Pull request #?\w+$/.test(parts[at]) && /^(open|draft|merged|closed|status unknown)$/.test(parts[at + 1] ?? "")) {
      parts.splice(at, 2, `${parts[at]}, ${parts[at + 1]}`);
    }
    const pull = parts[at].match(PULL);
    if (pull) {
      const checks = parts[at + 1]?.match(CHECKS);
      out.pulls.push({ state: pull[2] === "status unknown" ? "unknown" : pull[2], label: `Pull request ${pull[1]}, ${pull[2]}${checks ? `, ${parts[at + 1]}` : ""}` });
      if (checks) at += 1;
      continue;
    }
    if (parts[at].startsWith("Offline: ")) {
      out.offline = parts[at].slice("Offline: ".length);
      continue;
    }
    const steps = parts[at].match(/^(\d+) of (\d+) done$/);
    if (steps) {
      out.steps = { done: Number(steps[1]), of: Number(steps[2]) };
      continue;
    }
    if (machines.includes(parts[at])) {
      out.machine = parts[at];
      continue;
    }
    kept.push(parts[at]);
  }
  out.line = kept.join(", ");
  return out;
}

/** The question panels of a row: each with its words, choices and buttons. */
export function questionsOf(row) {
  return below(row)
    .filter((n) => n.role === "panel" && below(n).some((c) => c.role === "push button" && c.name === "Submit"))
    .map((panel) => ({ panel, text: panel.name, choices: below(panel).filter((c) => c.role === "radio button").map((c) => c.name) }));
}

/** The Threads tab as the person sees it, in side A's shape. */
export function readPanelB(nodes, { machines = [] } = {}) {
  const panel = panelNode(nodes);
  if (panel === undefined) return null;
  const inside = below(panel);
  const groups = [];
  for (const section of inside.filter((n) => n.role === "panel" && GROUP_HEADING.test(n.name))) {
    const [, word] = section.name.match(GROUP_HEADING);
    const rows = below(section).filter((n) => n.role === "list item");
    groups.push({
      group: GROUPS[word],
      expanded: rows.length > 0 || Number(section.name.match(GROUP_HEADING)[2]) === 0,
      threads: rows.map((row) => {
        const open = below(row).find((c) => c.role === "push button" && c.name.startsWith("Open thread "));
        const name = open ? open.name.slice("Open thread ".length) : row.name.split(", ")[0];
        const parsed = parseRow(row.name, name, machines);
        const asks = questionsOf(row);
        const more = below(row).find((c) => c.role === "push button" && /^Show (1|\d+) more questions?$/.test(c.name));
        return {
          name,
          line: asks.length > 0 ? "" : parsed.line,
          steps: parsed.steps,
          question: asks[0]?.text ?? null,
          questions: asks.length,
          more_questions: more?.name ?? null,
          unread: parsed.unread || below(row).some((c) => c.role === "image" && c.name === "New activity"),
          pulls: parsed.pulls,
          machine: parsed.machine,
          quiet: parsed.quiet,
          stop: below(row).some((c) => c.role === "push button" && /^Stop/.test(c.name)),
          offline: parsed.offline,
        };
      }),
    });
  }
  const tab = inside.find((n) => n.role === "page tab" && n.name.startsWith("Threads"));
  const badge = tab && tab.name.includes(", ") ? tab.name.split(", ").slice(1).join(", ") : null;
  return {
    groups,
    badge,
    amber: readSidebar(nodes).map(({ project, needs }) => ({ project, needs })),
    // The Artifacts list: "Open <name>, <kind>[, Not found][, New][, <when>]" (projects.open_file and its parts).
    artifacts: inside
      // The kind as the app words it (Document, Markdown file, HTML surface, Canvas…): any word there.
      .map((n) => n.role === "push button" && n.name.match(/^Open (.+?), ([A-Z][\w ]*?)((?:, [^,]+)*)$/))
      .filter(Boolean)
      .map(([, name, kind, rest]) => ({ name, kind, new: /, New(,|$)/.test(rest) })),
    empty: inside.some((n) => /^No threads yet/.test(n.name)),
  };
}

/** The Projects section of the sidebar: each project's row, top first. */
export function readSidebar(nodes) {
  const top = nodes.find((n) => n.role === "push button" && n.name === "New project" && shown(n));
  if (top === undefined) return [];
  const end = nodes.find((n) => n.role === "push button" && n.name === "New workspace" && shown(n) && n.box[1] > top.box[1]);
  return nodes
    .filter((n) => n.role === "push button" && shown(n) && n.box[1] > top.box[1] && (end === undefined || n.box[1] < end.box[1]))
    // The sidebar's own rows: as wide as it, left of New project's + .
    .filter((n) => n.box[2] > 150 && n.box[0] < top.box[0])
    .toSorted((a, b) => a.box[1] - b.box[1])
    .map((n) => ({ project: n.name.replace(/ · Needs you$/, ""), needs: n.name.endsWith(" · Needs you"), node: n }));
}

/** The thread lines of the orchestrator's conversation (left of the panel), in side A's shape. */
export function readChatB(nodes) {
  const panel = panelNode(nodes);
  const left = (n) => !panel || n.box[0] < panel.box[0];
  return nodes
    .filter((n) => n.role === "push button" && left(n) && shown(n))
    .toSorted((a, b) => a.box[1] - b.box[1])
    .flatMap((n) => {
      let m = n.name.match(/^Sent to a thread: (.+)\. Open it$/);
      if (m) return [{ kind: "handed", names: [m[1]] }];
      m = n.name.match(/^Sent to (\d+) threads: (.+)\. Show them$/);
      if (m) return [{ kind: "handed", count: Number(m[1]), first: m[2].split(", ")[0] }];
      m = n.name.match(/^From a thread: (.+?)( · (failed|stopped))?\. Open it$/);
      if (m) return [{ kind: "report", names: [m[1]], outcome: m[3] ?? "answered" }];
      return [];
    });
}

/** The Context tab: instructions, memory and files. */
export function readContextB(nodes) {
  const panel = panelNode(nodes);
  const inside = panel ? below(panel) : [];
  const field = (title) => {
    const box = inside.find((n) => n.role === "panel" && n.name.startsWith(`${title}, `));
    return box ? (below(box).find((c) => c.role === "entry")?.value ?? "") : null;
  };
  // Each file is a list item: "name, kind, time[, Pinned]".
  const items = inside.filter((n) => n.role === "list item" && !n.name.startsWith("Open thread"));
  const itemName = (n) => n.name.split(", ")[0];
  const pinned = items.filter((n) => n.name.endsWith(", Pinned")).map((n) => ({ kind: "file", name: itemName(n) }));
  const files = items.filter((n) => !n.name.endsWith(", Pinned")).map((n) => ({ kind: "file", name: itemName(n) }));
  return { instructions: field("Instructions"), memory: field("Memory"), pinned, files };
}

/** The Machines tab: each machine, ticked, and whether its tick can change. */
export function readMachinesB(nodes) {
  const panel = panelNode(nodes);
  const inside = panel ? below(panel) : [];
  return inside
    .filter((n) => n.role === "panel" && below(n).some((c) => c.role === "check box"))
    .map((box) => {
      const tick = below(box).find((c) => c.role === "check box");
      return {
        name: tick.name,
        ticked: tick.states?.checked === true,
        // The last tick is locked as on side A: the app says so under it ("Threads need at least one machine") and a
        // press does nothing; a disabled tick is locked too.
        locked: tick.states?.sensitive === false || (tick.states?.checked === true && box.name.includes("Threads need at least one machine")),
        note: box.name.includes("Threads need at least one machine") ? "Threads need at least one machine" : null,
      };
    })
    .filter((m) => m.name !== "Run builds and tests in Boxery VMs");
}
