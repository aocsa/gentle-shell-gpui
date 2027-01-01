// Side C's threads as Claude Code recorded them on this computer: the JSONL
// transcripts under <cc-home>/.claude/projects, read for this run's folders
// only (the project folder and its worktrees). Nothing else under that home is
// opened: not .credentials.json, not settings, not other projects.
import { existsSync, readdirSync, readFileSync, statSync } from "node:fs";
import { join } from "node:path";

/** Claude Code's folder name for a working folder: every character that isn't a letter or digit becomes "-". */
export const encodeFolder = (path) => path.replace(/[^a-zA-Z0-9]/g, "-");

/** The transcript files of the folders `paths` (and folders below them), under `ccHome`. */
export function transcriptFiles(ccHome, paths) {
  const root = join(ccHome, ".claude", "projects");
  if (!existsSync(root)) return [];
  const prefixes = paths.map(encodeFolder);
  const files = [];
  for (const name of readdirSync(root)) {
    // Only a folder of this run: named exactly after one of its paths, or after a folder inside one.
    if (!prefixes.some((p) => name === p || name.startsWith(`${p}-`))) continue;
    const walk = (dir) => {
      for (const entry of readdirSync(dir)) {
        const path = join(dir, entry);
        const stat = statSync(path);
        if (stat.isDirectory()) walk(path);
        else if (entry.endsWith(".jsonl")) files.push(path);
      }
    };
    walk(join(root, name));
  }
  return files.sort();
}

const textOf = (content) =>
  typeof content === "string" ? content : Array.isArray(content) ? content.filter((p) => p?.type === "text").map((p) => p.text).join("\n") : "";

/** Any value recorded about effort or thinking level in an entry, wherever it sits. */
function effortIn(entry) {
  const found = [];
  const walk = (value, key) => {
    if (value && typeof value === "object") for (const [k, v] of Object.entries(value)) walk(v, k);
    else if (/effort|thinking_?level|reasoning_?effort/i.test(key ?? "") && (typeof value === "string" || typeof value === "number")) found.push(String(value));
  };
  walk(entry);
  return found;
}

/**
 * One session per transcript: its folder, model(s), effort if recorded, times, tool calls, tokens, first task and
 * last answer. What a transcript doesn't hold is null ("not seen").
 */
export function readSession(file) {
  const lines = readFileSync(file, "utf8").split("\n").filter(Boolean);
  const entries = [];
  for (const line of lines) {
    try {
      entries.push(JSON.parse(line));
    } catch {
      // a line cut short: left out
    }
  }
  const stamped = entries.filter((e) => e.timestamp).map((e) => Date.parse(e.timestamp)).filter(Number.isFinite);
  const assistant = entries.filter((e) => e.type === "assistant" && e.message);
  const users = entries.filter((e) => e.type === "user" && e.message && typeof e.message.content === "string" || (e.type === "user" && Array.isArray(e.message?.content) && e.message.content.some((p) => p?.type === "text")));
  const models = {};
  for (const e of assistant) if (e.message.model) models[e.message.model] = (models[e.message.model] ?? 0) + 1;
  const tools = {};
  for (const e of assistant) for (const p of e.message.content ?? []) if (p?.type === "tool_use") tools[p.name] = (tools[p.name] ?? 0) + 1;
  const sum = (key) => assistant.reduce((all, e) => all + (Number(e.message.usage?.[key]) || 0), 0);
  // One model request can be written as several entries (one per content part), all with the same request id.
  const requests = new Set(assistant.map((e) => e.requestId ?? e.message.id ?? e.uuid)).size;
  const efforts = [...new Set(entries.flatMap(effortIn))];
  return {
    file,
    session: entries.find((e) => e.sessionId)?.sessionId ?? null,
    cwd: entries.find((e) => e.cwd)?.cwd ?? null,
    branch: entries.find((e) => e.gitBranch)?.gitBranch ?? null,
    sidechain: entries.some((e) => e.isSidechain === true),
    first: stamped.length ? new Date(Math.min(...stamped)).toISOString() : null,
    last: stamped.length ? new Date(Math.max(...stamped)).toISOString() : null,
    models,
    efforts: efforts.length ? efforts : null,
    requests: assistant.length ? requests : null,
    tools,
    tokens: assistant.some((e) => e.message.usage)
      ? { input: sum("input_tokens"), output: sum("output_tokens"), cacheRead: sum("cache_read_input_tokens"), cacheWrite: sum("cache_creation_input_tokens") }
      : null,
    task: users.length ? textOf(users[0].message.content).slice(0, 2000) : null,
    lastAnswer: assistant.map((e) => textOf(e.message.content)).filter((t) => t.trim()).at(-1) ?? null,
  };
}
