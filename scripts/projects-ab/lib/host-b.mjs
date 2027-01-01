// Side B's adapter: neutral actions become our agent's real tools
// (`project_*`, `ask_user_question`, `bash`), one native tool call each, and
// what the agents received is read from the requests, with what each message
// was (a task, a report, news…) taken from the conversation files, where the
// extension keeps each delivery's kind, sender and outcome.
import { existsSync, readdirSync, readFileSync, statSync } from "node:fs";
import { join } from "node:path";
import { markOf, splitNews, SUMMARY } from "./host-a.mjs";

/** Each neutral action: our tool and its arguments. */
export const ACTIONS_B = {
  start_thread: (a) => [
    "project_start_thread",
    { name: a.name, task: a.task, ...(a.wait ? { wait: true } : {}), ...(a.machine ? { machine: a.machine } : {}), ...(a.folder ? { folder: a.folder } : {}) },
  ],
  message_thread: (a) => ["project_message_thread", { to: a.to, message: a.message, ...(a.wait ? { wait: true } : {}) }],
  stop_thread: (a) => ["project_stop_thread", { name: a.name, ...(a.archive ? { archive: true } : {}) }],
  update_thread: (a) => ["project_update_thread", a],
  threads: (a) => ["project_threads", a.archived ? { archived: true } : {}],
  // Ours answers at once, as the original's does; the answer comes as a delivery of kind `answer` (docs/projects.md, "Questions").
  ask: (a) => ["project_ask", { question: a.question, ...(a.choices ? { choices: a.choices } : {}), ...(a.why ? { why: a.why } : {}) }],
  note: (a) => ["project_note", a],
  add_files: (a) => ["project_add_files", a],
  show_artifact: (a) => ["project_show_artifact", a],
  remember: (a) => ["project_remember", a],
  edit_memory: (a) => ["project_edit_memory", a],
  make_worktree: (a) => ["project_make_worktree", a],
  remove_worktree: (a) => ["project_remove_worktree", a],
  bash: (a) => ["bash", { command: a.command }],
  // Our documents are Markdown files (a row of "Differences on purpose"): the file, in the thread's folder.
  // Shown as an artifact at once, as the original's document is one.
  // Our artifacts are files named to the project by their full path (docs/projects.md, "Artifacts"): the file goes in
  // the folder the case names, then is added to the project's files, as the original's document is listed (no view).
  make_document: (a) => {
    const file = `${a.folder ?? "."}/${a.name}.md`;
    return [
      ["bash", { command: `mkdir -p ${JSON.stringify(a.folder ?? ".")} && printf '%s\\n' ${JSON.stringify(a.markdown)} > ${JSON.stringify(file)}` }],
      ["project_add_files", { paths: [file] }],
    ];
  },
};

/** Our tool names → neutral actions, for the `tool-names` rule. */
export const TOOL_NAMES_B = Object.fromEntries(
  Object.entries(ACTIONS_B).map(([action, map]) => [map({ name: "", task: "", to: "", message: "", question: "", command: "" })[0], action]),
);

export const adapterB = {
  side: "b",
  toCalls: (calls) =>
    calls.flatMap((call) => {
      const map = ACTIONS_B[call.action];
      if (map === undefined) throw new Error(`not built: side B has no action ${call.action}`);
      const made = map(call.args ?? {});
      // An action may take several of our calls (a document: the file, then shown as an artifact).
      return (Array.isArray(made[0]) ? made : [made]).map(([name, args]) => ({ name, arguments: args }));
    }),
};

const partsOf = (content) =>
  typeof content === "string" ? [content] : Array.isArray(content) ? content.map((part) => (typeof part === "string" ? part : (part?.text ?? ""))) : [];

/**
 * What the conversation files under `home` say of each message: deliveries by
 * their text ({kind, from, outcome}), the host's own notes, and each tool
 * result by its call ({tool, error}).
 */
export function lookupB(home) {
  const deliveries = new Map();
  const notes = new Set();
  const persons = new Set();
  const results = new Map();
  const root = join(home, ".gentle-shell", "agent", "sessions");
  const files = [];
  const walk = (dir) => {
    if (!existsSync(dir)) return;
    for (const name of readdirSync(dir)) {
      const path = join(dir, name);
      if (statSync(path).isDirectory()) walk(path);
      else if (name.endsWith(".jsonl")) files.push(path);
    }
  };
  walk(root);
  for (const file of files) {
    for (const line of readFileSync(file, "utf8").split("\n")) {
      if (!line.trim()) continue;
      let entry;
      try {
        entry = JSON.parse(line);
      } catch {
        continue;
      }
      if (entry.type === "custom_message") {
        const text = partsOf(entry.content).join("");
        if (entry.customType === "gentle-projects") deliveries.set(text, entry.details ?? {});
        else if (entry.customType !== "gentle-projects-news") notes.add(text);
      }
      const message = entry.message;
      if (entry.type === "message" && message?.role === "user") persons.add(partsOf(message.content).join(""));
      if (entry.type === "message" && message?.role === "toolResult") {
        results.set(message.toolCallId, { tool: message.toolName, error: message.isError === true, text: partsOf(message.content).join("") });
      }
    }
  }
  return { deliveries, notes, results, persons };
}

const REPORT = /^Thread "([^"]*)" reported:\n/;

/**
 * What one new message of conversation `to` says on side B, as trace entries.
 * `lookup` is `lookupB`'s; `record` the request the message came in.
 */
export function entriesOfMessageB(to, message, record, lookup = { deliveries: new Map(), notes: new Set(), results: new Map() }) {
  const mark = record?.marks ?? markOf(record?.body);
  const entries = [];
  const text = partsOf(message.content).join("");
  if (message.role === "user") {
    const { own, news } = splitNews(text, mark);
    const mine = own.trim();
    // Host notes ("[Harness note, …]") are kept here and left out by the `host-notes` rule of normalise.mjs.
    if (mine !== "") {
      const delivery = lookup.deliveries.get(own) ?? lookup.deliveries.get(text);
      // A thread's first message is its task, also while the conversation file doesn't hold it yet.
      const first = (record?.body.messages ?? []).find((m) => m.role === "user") === message;
      if (delivery === undefined && own.startsWith(SUMMARY)) {
        entries.push({ type: "received", to, kind: "summary", from: "host", text: own });
      } else if (delivery === undefined && first && to !== "main" && !lookup.persons?.has(own)) {
        entries.push({ type: "received", to, kind: "task", from: "main", text: own });
      } else if (delivery === undefined) {
        entries.push({ type: "received", to, kind: "person", from: "person", text: own });
      } else if (delivery.kind === "report") {
        // Our report names its thread in a line of its own; the original in the sender's tag (rule `sender-form`).
        entries.push({ type: "received", to, kind: "report", from: delivery.from, ...(delivery.outcome ? { outcome: delivery.outcome } : {}), text: own.replace(REPORT, "") });
      } else {
        // An answer comes with our words before it, as side A's with Pi Roam's: only the answer is compared.
        const said = delivery.kind === "answer" ? own.replace(/^Your question is settled: /, "") : own;
        entries.push({ type: "received", to, kind: delivery.kind, from: delivery.from ?? "", ...(delivery.outcome ? { outcome: delivery.outcome } : {}), text: said });
      }
    }
    for (const one of news) entries.push({ type: "received", to, kind: "news", from: "projects", text: one });
  } else if (message.role === "tool") {
    for (const one of splitNews(text, mark).news) entries.push({ type: "received", to, kind: "news", from: "projects", text: one });
    const call = (record?.body.messages ?? []).flatMap((m) => m.tool_calls ?? []).find((c) => c.id === message.tool_call_id);
    const tool = call?.function?.name;
    const action = TOOL_NAMES_B[tool] ?? tool;
    const result = lookup.results.get(message.tool_call_id);
    const own = splitNews(text, mark).news.length > 0 ? text.slice(text.lastIndexOf("\n") + 1) : text;
    if (result?.error) entries.push({ type: "refused", by: to, action, text: result.text || own });
    // An ask's own result only says it is open, as on side A: the answer comes later, as a delivery.
    else if (action === "make_worktree" || action === "remove_worktree" || action === "threads") {
      let parsed = own;
      try {
        parsed = JSON.parse(own);
      } catch {
        // text
      }
      entries.push({ type: "result", by: to, action, result: parsed });
    }
  }
  return entries;
}
