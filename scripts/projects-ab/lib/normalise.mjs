// Evens out what may differ between two runs without meaning anything: each
// rule is named and says why. Rules run on every string of a trace, in order.
//
// `context` = { run, home, person, worktrees: [roots], tools: { hostName: action } }.

const escape = (text) => text.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");

export const RULES = [
  {
    name: "temp-paths",
    reason: "Each run lives in a temp folder of its own; only the path below it means something.",
    apply: (text, { home, run }) => {
      let out = text;
      if (home) out = out.replace(new RegExp(escape(home), "g"), "~");
      if (run) out = out.replace(new RegExp(escape(run), "g"), "<run>");
      return out;
    },
  },
  {
    name: "worktree-root",
    reason: "Differences on purpose: \"Worktrees in ~/.pi-projects\" — each app has a folder of its own, same layout inside.",
    apply: (text, { worktrees = [] }) =>
      worktrees.reduce((out, root) => out.replace(new RegExp(`${escape(root)}(?=/|\\b)`, "g"), "<worktrees>"), text),
  },
  {
    name: "news-mark",
    reason: "News carries a secret mark made anew for each prompt; only that it is there counts. Only the marks the hosts really gave are evened out: a look-alike in a file stays as it is.",
    apply: (text, { marks = [] }) => marks.reduce((out, mark) => out.split(mark).join("[news]"), text),
  },
  {
    name: "ids",
    reason: "Conversation, person, request and session ids are made by each host as it likes.",
    apply: (text) =>
      text
        .replace(/\b[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}\b/gi, "<id>")
        .replace(/conversation="\d+"/g, 'conversation="<id>"')
        .replace(/"conversation":"[^"]*"/g, '"conversation":"<id>"'),
  },
  {
    name: "commits",
    reason: "Commit hashes depend on the time a commit was made.",
    apply: (text) => text.replace(/\b[0-9a-f]{40}\b/g, "<sha>").replace(/\bcommit [0-9a-f]{7}\b/g, "commit <sha>"),
  },
  {
    name: "times",
    reason: "Clock times and durations differ from run to run.",
    apply: (text) =>
      text
        .replace(/\b\d{4}-\d{2}-\d{2}T\d{2}:\d{2}:\d{2}(\.\d+)?Z?\b/g, "<time>")
        .replace(/Wall time [\d.]+ seconds/g, "Wall time <t> seconds")
        .replace(/\b\d+ (seconds?|secs?|s) ago\b|\bjust now\b/gi, "<ago>"),
  },
  {
    name: "host-names",
    reason: "The person's name and the machine's come from the OS account each host runs as.",
    apply: (text, { person }) => (person ? text.replace(new RegExp(`\\b${escape(person)}\\b`, "g"), "<person>") : text),
  },
  {
    name: "tool-names",
    reason: "Each host names its tools its own way (Pi Roam's code-mode namespaces, ours `project_*`); the neutral action is what counts.",
    apply: (text, { tools = {} }) =>
      Object.entries(tools).reduce((out, [name, action]) => out.replace(new RegExp(`\\b${escape(name)}\\b`, "g"), action), text),
  },
];

/** `value` with every string evened out by the rules. */
export function normalise(value, context, rules = RULES) {
  if (typeof value === "string") return rules.reduce((text, rule) => rule.apply(text, context), value);
  if (Array.isArray(value)) return value.map((one) => normalise(one, context, rules));
  if (value !== null && typeof value === "object") {
    const out = {};
    for (const [key, one] of Object.entries(value)) {
      // Where an entry came from in the request log is not compared.
      if (key === "n") continue;
      out[key] = normalise(one, context, rules);
    }
    return out;
  }
  return value;
}
