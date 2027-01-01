// Part 1 of S9: where the seconds of a side-B run go, read from the run's own
// conversation files (the engine's sessions.json names them; nothing else under
// ~/.gentle-shell is opened).
//
//   node scripts/projects-speed/explain.mjs <out>/<case>/b [...]      # prints a timeline and the parts
//   node scripts/projects-speed/explain.mjs --json <out>/<case>/b      # the same as JSON
//
// Every step is measured from the person's message in the orchestrator's file:
// "model" = a request to the model (from the entry before to the answer), "tool" =
// a tool's own run, "start" = a thread's process from its start_thread call to its
// first request, "relay" = a report from the thread's last words to the
// orchestrator's file.
import { existsSync, readFileSync } from "node:fs";
import { dirname, join } from "node:path";

const at = (s) => Date.parse(s);
const round = (ms) => Math.round(ms / 100) / 10;

/** The conversation files of one side-B run: its server's sessions.json, found from result.json's repo. */
export function sessionsOf(caseOut) {
  const result = JSON.parse(readFileSync(join(caseOut, "result.json"), "utf8"));
  // repo = <run>/<case>-b/repo/<folder>; the app's data folder is <run>/<case>-b/app.
  const runDir = dirname(dirname(result.repo));
  const list = JSON.parse(readFileSync(join(runDir, "app", "server", "sessions.json"), "utf8"));
  return { result, sessions: list.filter((s) => existsSync(s.sessionFile)) };
}

/** The entries of one conversation file that carry time. */
function entries(file) {
  return readFileSync(file, "utf8")
    .trim()
    .split("\n")
    .map((line) => JSON.parse(line));
}

const partsOf = (m) => (Array.isArray(m?.content) ? m.content : []);

/** The steps of one session: model requests, tool runs, each with its start, length and what it was. */
export function stepsOf(file) {
  const list = entries(file);
  const steps = [];
  let prev = null;
  for (const e of list) {
    const t = at(e.timestamp);
    const m = e.message;
    if (e.type === "message" && m.role === "assistant") {
      const calls = partsOf(m).filter((p) => p.type === "toolCall").map((p) => p.name);
      const text = partsOf(m).filter((p) => p.type === "text").map((p) => p.text).join(" ");
      const args = partsOf(m).filter((p) => p.type === "toolCall").map((p) => `${p.name} ${JSON.stringify(p.arguments ?? {})}`);
      steps.push({ kind: "model", from: prev, to: t, out: m.usage?.output ?? 0, cacheWrite: m.usage?.cacheWrite ?? 0, cacheRead: m.usage?.cacheRead ?? 0, calls, args, fullText: text, text: text.slice(0, 80) });
    } else if (e.type === "message" && m.role === "toolResult") {
      const last = steps.findLast((s) => s.kind === "model");
      steps.push({ kind: "tool", from: last?.to ?? prev, to: t, name: m.toolName ?? "?", text: partsOf(m).map((p) => p.text ?? "").join(" ").slice(0, 60) });
    } else if (e.type === "message" && m.role === "user") {
      const said = partsOf(m).map((p) => p.text ?? "").join(" ") || String(m.content ?? "");
      steps.push({ kind: "person", from: t, to: t, fullText: said, text: said.slice(0, 60) });
    } else if (e.type === "custom_message") {
      steps.push({ kind: "news", from: t, to: t, text: JSON.stringify(e.content ?? e.details ?? "").slice(0, 60) });
    }
    if (e.type === "message" || e.type === "custom_message") prev = t;
    else prev ??= t;
  }
  return { first: at(list[0].timestamp), steps };
}

/** One run: the orchestrator and every thread on one clock, zero at the person's first message. */
export function explain(caseOut) {
  const { result, sessions } = sessionsOf(caseOut);
  const all = sessions.map((s) => ({ ...s, ...stepsOf(s.sessionFile) }));
  const main = all.find((s) => s.title !== undefined && !result.threadsAtEnd?.some((t) => t.name === s.title)) ?? all[0];
  const zero = main.steps.find((s) => s.kind === "person").from;
  const rel = (t) => round(t - zero);
  const out = { case: caseOut, runner: { restedAfter: result.restedAfter, answered: result.answeredNote }, sessions: [] };
  for (const s of all) {
    const isMain = s === main;
    const steps = s.steps.map((x) => ({ ...x, start: rel(x.from ?? s.first), end: rel(x.to), seconds: round(x.to - (x.from ?? s.first)) }));
    const sum = (kind) => round(s.steps.filter((x) => x.kind === kind).reduce((a, x) => a + (x.to - (x.from ?? s.first)), 0));
    out.sessions.push({
      name: isMain ? "orchestrator" : s.title,
      fileCreated: rel(s.first),
      firstRequest: rel(s.steps.find((x) => x.kind === "model")?.from ?? s.first),
      end: rel(s.steps.at(-1)?.to ?? s.first),
      modelSeconds: sum("model"),
      toolSeconds: sum("tool"),
      outTokens: s.steps.filter((x) => x.kind === "model").reduce((a, x) => a + x.out, 0),
      steps,
    });
  }
  return out;
}

const print = (e) => {
  console.log(`\n## ${e.case}\nrunner: rested after ${e.runner.restedAfter} s; ${e.runner.answered}`);
  for (const s of e.sessions) {
    console.log(`\n### ${s.name}: file at ${s.fileCreated} s, first request at ${s.firstRequest} s, last entry at ${s.end} s; model ${s.modelSeconds} s, tools ${s.toolSeconds} s, ${s.outTokens} tokens out`);
    for (const x of s.steps) {
      const what = x.kind === "model" ? `${x.out} out, ${x.cacheWrite} cache written${x.calls.length ? `, calls ${x.calls.join(", ")}` : ""}${x.text ? `: ${x.text}` : ""}` : `${x.name ?? ""} ${x.text ?? ""}`;
      console.log(`${String(x.start).padStart(6)} → ${String(x.end).padStart(6)}  ${x.kind.padEnd(6)} ${String(x.seconds).padStart(5)} s  ${what.replace(/\n/g, " ")}`);
    }
  }
};

if (import.meta.url === `file://${process.argv[1]}`) {
  const json = process.argv.includes("--json");
  const runs = process.argv.slice(2).filter((a) => a !== "--json").map(explain);
  if (json) console.log(JSON.stringify(runs, null, 1));
  else runs.forEach(print);
}
