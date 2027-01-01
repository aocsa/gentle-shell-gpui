// Side A's adapter: neutral actions become Pi Roam's real tools, reached
// through code mode, and the answers come back in a form the trace can read.
//
// One model turn with calls is one `codemode` call whose script runs each
// action in order and returns `{"ab":[{action, ok, error?, result?}]}`. An
// action that throws is a refusal; its words are the host's own.

/** Each neutral action: the code-mode tool it is, and how its arguments map. */
export const ACTIONS_A = {
  start_thread: (a) => [
    "pi__subagents__tools__spawn",
    {
      name: a.name,
      task: a.task,
      ...(a.wait ? { wait: true } : {}),
      ...(a.once ? { once: true } : {}),
      ...(a.machine || a.folder ? { location: { ...(a.machine ? { machine: a.machine } : {}), folder: a.folder } } : {}),
    },
  ],
  message_thread: (a) => ["pi__subagents__tools__send", { to: a.to, message: a.message, ...(a.wait ? { wait: true } : {}) }],
  stop_thread: (a) => ["pi__subagents__tools__stop", { name: a.name, ...(a.archive ? { archive: true } : {}) }],
  update_thread: (a) => [
    "pi__subagents__tools__update",
    { name: a.name, ...(a.machine || a.folder ? { location: { ...(a.machine ? { machine: a.machine } : {}), folder: a.folder } } : {}) },
  ],
  threads: (a) => ["pi__subagents__tools__list", a.archived ? { archived: true } : {}],
  ask: (a) => ["pi__things__workspace__ask", { question: a.question, ...(a.choices ? { choices: a.choices } : {}) }],
  note: (a) => ["benv__projects__project__note", a],
  add_files: (a) => ["benv__projects__project__add_files", a],
  show_artifact: (a) => ["benv__projects__project__show_artifact", a],
  remember: (a) => ["benv__projects__project__remember", a],
  edit_memory: (a) => ["benv__projects__project__edit_memory", a],
  make_worktree: (a) => ["benv__projects__project__make_worktree", a],
  remove_worktree: (a) => ["benv__projects__project__remove_worktree", a],
  make_document: (a) => ["pi__markdown_documents__document__make", { name: a.name, markdown: a.markdown }],
  bash: (a) => ["bash", { command: a.command }],
};

/** The host's own name of each tool, evened out in traces (rule `tool-names`). */
export const TOOL_NAMES_A = Object.fromEntries(
  Object.entries(ACTIONS_A).map(([action, map]) => [map({ name: "", task: "", to: "", message: "", question: "", command: "" })[0], action]),
);

/** The code-mode script for one turn's calls; `parallel` runs them at once, the results still in order. */
export function scriptA(calls, { parallel = false } = {}) {
  const runs = calls.map((call) => {
    const map = ACTIONS_A[call.action];
    if (map === undefined) throw new Error(`side A has no action ${call.action}`);
    const [tool, args] = map(call.args ?? {});
    return `run(${JSON.stringify(call.action)}, () => tools[${JSON.stringify(tool)}](${JSON.stringify(args)}))`;
  });
  return [
    "const run = async (action, go) => { try { const result = await go(); return { action, ok: true, result }; } catch (error) { return { action, ok: false, error: String(error?.message ?? error) }; } };",
    parallel ? `const ab = await Promise.all([${runs.join(", ")}]);` : ["const ab = [];", ...runs.map((one) => `ab.push(await ${one});`)].join("\n"),
    "return JSON.stringify({ ab });",
  ].join("\n");
}

export const adapterA = {
  side: "a",
  toCalls: (calls, _key, _index, step = {}) => [{ name: "codemode", arguments: { code: scriptA(calls, step) } }],
};

/** The `{ab:[…]}` results a tool message carries, parsed; none when it isn't ours. */
export function resultsOf(text) {
  let at = text.indexOf('{"ab":');
  let source = text;
  if (at === -1) {
    // Returned as a JSON string inside JSON: unescape once.
    at = text.indexOf('{\\"ab\\":');
    if (at === -1) return [];
    const end = text.lastIndexOf("]}");
    try {
      source = JSON.parse(`"${text.slice(at, end + 2)}"`);
      at = 0;
    } catch {
      return [];
    }
  }
  const end = source.lastIndexOf("]}");
  try {
    return JSON.parse(source.slice(at, end + 2)).ab ?? [];
  } catch {
    return [];
  }
}

/** How a compaction's summary begins in the conversation (both hosts use Pi's words). */
export const SUMMARY = "The conversation history before this point was compacted";

/** Actions whose answers the trace keeps: what they made is compared. */
export const KEPT = new Set(["make_worktree", "remove_worktree", "threads"]);

/** The mark news of the project begins with on side A: `[Projects <secret>]`. */
export const NEWS_A = /\[Projects [^\]\s]+\]/;

const SENDER = /^<sender kind="([^"]+)"([^>]*)\/>$/;
const attr = (attrs, name) => attrs.match(new RegExp(`${name}="([^"]*)"`))?.[1];

/** A message's parts as texts. */
const partsOf = (content) =>
  typeof content === "string"
    ? [content]
    : Array.isArray(content)
      ? content.map((part) => (typeof part === "string" ? part : (part?.text ?? "")))
      : [];

/** The mark this request's news begins with, as its system prompt names it; none outside a project. */
export function markOf(body) {
  const system = (body?.messages ?? []).filter((m) => m.role === "system").map((m) => partsOf(m.content).join("")).join("\n");
  return system.match(/News always begins with (\[Projects [^\]\s]+\])/)?.[1];
}

/** Splits `text` at each real news mark: what is its own, and each piece of news. Text with another mark is no news. */
export function splitNews(text, marks) {
  // Any mark this conversation was really given: news from before a compaction carries the old one.
  const mark = [marks].flat().filter(Boolean).find((one) => text.includes(one));
  if (mark === undefined) return { own: text, news: [] };
  const at = text.indexOf(mark);
  if (at === -1) return { own: text, news: [] };
  const news = [];
  let rest = text.slice(at);
  for (;;) {
    const next = rest.indexOf(mark, 1);
    if (next === -1) {
      news.push(rest.trim());
      break;
    }
    news.push(rest.slice(0, next).trim());
    rest = rest.slice(next);
  }
  return { own: text.slice(0, at), news };
}

const SENDERS = {
  person: () => "person",
  conversation: (name) => (name === "main" ? "task" : "report"),
  subagent: () => "report",
  plugin: () => "pull",
};

/**
 * What one new message of conversation `to` says on side A, as trace entries:
 * what it received (of which kind, from whom) and what was refused to it.
 */
export function entriesOfMessageA(to, message, record) {
  const mark = record?.marks ?? markOf(record?.body);
  const entries = [];
  const parts = partsOf(message.content);
  if (message.role === "user") {
    const tag = parts[0]?.match(SENDER);
    const { own, news } = splitNews((tag ? parts.slice(1) : parts).join(""), mark);
    // News goes ahead of the message it came with, as the agent reads it.
    for (const one of news) entries.push({ type: "received", to, kind: "news", from: "projects", text: one });
    if (tag && own.trim() === "" && news.length > 0) {
      // A message of the plugin's that only carries news.
    } else if (tag) {
      const [, kind, attrs] = tag;
      const name = attr(attrs, "name") ?? "";
      const outcome = attr(attrs, "outcome");
      // The plugin speaks for itself twice: what came into a thread unasked (heard), and pull request news.
      const as = kind === "plugin" && /ran without you asking|while it worked on what you gave it/.test(own) ? "heard" : (SENDERS[kind]?.(name) ?? kind);
      const from = as === "person" ? "person" : name;
      entries.push({ type: "received", to, kind: as, from, ...(outcome ? { outcome } : {}), text: own });
    } else if (own.startsWith(SUMMARY)) {
      entries.push({ type: "received", to, kind: "summary", from: "host", text: own });
    } else if (own.startsWith("Question status update (JSON): ")) {
      // A question's answer reaches the thread later, as a message of its own: ask doesn't wait.
      entries.push({ type: "received", to, kind: "answer", from: "person", text: own.slice("Question status update (JSON): ".length) });
    } else if (own.trim() !== "") {
      const heard = /ran without you asking/.test(own);
      entries.push({ type: "received", to, kind: heard ? "heard" : "other", from: heard ? "projects" : "", text: own });
    }
  } else if (message.role === "tool") {
    const text = parts.join("");
    for (const one of splitNews(text, mark).news) entries.push({ type: "received", to, kind: "news", from: "projects", text: one });
    for (const result of resultsOf(text)) {
      if (!result.ok) entries.push({ type: "refused", by: to, action: result.action, text: result.error });
      else if (KEPT.has(result.action)) entries.push({ type: "result", by: to, action: result.action, result: result.result });
    }
  }
  return entries;
}
