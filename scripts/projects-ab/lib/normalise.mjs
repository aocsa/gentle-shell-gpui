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
    name: "block-prefix",
    reason: "Pi Roam puts \"Tool call blocked: \" before the reason a plugin refused a call with; ours gives the reason alone. The reason is what counts.",
    apply: (text) => text.replace(/^Tool call blocked: /, ""),
  },
  {
    name: "host-sentences",
    reason: "Each host says in its own sentence that a person stopped a thread, or that a thread of that name is open already; we don't copy Pi Roam's own sentences. That it was said is what counts.",
    apply: (text) =>
      text
        .replace(/^(The user stopped this subagent\.|A person stopped this thread\.)$/, "<stopped by the person>")
        .replace(/^subagents: (.+?) exists already: send to it\.?\s*$/, "<an open thread $1 exists>")
        .replace(/^projects: there is an open thread called "(.+?)" already: write to it with (?:project_)?message_thread\.?\s*$/, "<an open thread $1 exists>"),
  },
  {
    name: "own-machine-id",
    reason: "Each host names the project's own machine by an id of its own (Pi Roam a generated one, ours \"local\"); the refusal that tells an agent to name it gives that id. Only there.",
    apply: (text) => text.replace(/(Leave `location` out, or give `machine: \\?")(?:local|<id>|[0-9a-f-]{8,})(\\?"`)/g, "$1<own machine>$2"),
  },
  {
    name: "failed-line",
    reason: "A failed thread's line is in each host's own words (ours \"The model didn't finish its answer\", Pi Roam's \"The model's answer failed\"); we copy none of Pi Roam's sentences. Only this one whole line.",
    apply: (text) => (text === "The model didn't finish its answer" || text === "The model's answer failed" ? "<the model's answer failed>" : text),
  },
  {
    name: "needs-you-badge",
    reason: "The Threads tab's count is in each host's own words (ours \"1 needs you\", Pi Roam's \"1 need you\"). Only these two whole texts.",
    apply: (text) => (text === "1 needs you" || text === "1 need you" ? "<1 needs you>" : text),
  },
  {
    name: "news-tool-result",
    reason: "News that comes with a tool's result is followed, on Pi Roam, by \"That was from Projects. The tool's own result:\" and that result (its code-mode script's output); ours keeps the tool's result apart. Only the news is compared: the tail goes on both sides.",
    apply: (text) => text.replace(/\s*That was from Projects\. The tool's own result:[\s\S]*$/, ""),
  },
  {
    name: "ids",
    reason: "Conversation, person, request and session ids are made by each host as it likes.",
    apply: (text) =>
      text
        .replace(/\b[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}\b/gi, "<id>")
        .replace(/conversation="\d+"/g, 'conversation="<id>"')
        .replace(/"conversation":"[^"]*"/g, '"conversation":"<id>"')
        .replace(/"request":"[^"<]+"/g, '"request":"<id>"')
        .replace(/\\"request\\":\\"[^"\\<]+\\"/g, '\\"request\\":\\"<id>\\"'),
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
    apply: (text, { person }) =>
      [person]
        .flat()
        .filter(Boolean)
        .reduce((out, one) => out.replace(new RegExp(`(?<=")${escape(one)}(?=")|\\b${escape(one)}\\b`, "g"), "<person>"), text),
  },
  {
    name: "machine-names",
    reason: "Each host names the machine it runs on its own way: Pi Roam says \"This device\", ours the computer's name.",
    apply: (text, { machines = [] }) =>
      machines.filter(Boolean).reduce((out, name) => out.replace(new RegExp(`(?<![\\w-])${escape(name)}(?![\\w-])`, "g"), "<this machine>"), text),
  },
  {
    name: "tool-names",
    reason: "Each host names its tools its own way (Pi Roam's code-mode namespaces, ours `project_*`); the neutral action is what counts.",
    apply: (text, { tools = {} }) =>
      Object.entries(tools).reduce((out, [name, action]) => out.replace(new RegExp(`\\b${escape(name)}\\b`, "g"), action), text),
  },
];

/** Entries left out of a trace, each by a named rule. */
export const DROPS = [
  {
    name: "host-notes",
    reason: "Gentle Shell adds notes of its own to a conversation (\"[Harness note, not written by the human] …\", such as the reply language); they are no part of Projects, and Pi Roam has none.",
    drops: (entry) => entry?.type === "received" && typeof entry.text === "string" && entry.text.startsWith("[Harness note, not written by the human]"),
  },
];

/** `value` with every string evened out by the rules, and entries the drop rules name left out. */
export function normalise(value, context, rules = RULES) {
  if (Array.isArray(value)) return value.filter((one) => !DROPS.some((rule) => rule.drops(one))).map((one) => normalise(one, context, rules));
  if (typeof value === "string") return rules.reduce((text, rule) => rule.apply(text, context), value);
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
