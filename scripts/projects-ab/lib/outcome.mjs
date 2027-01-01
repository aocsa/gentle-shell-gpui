// The checks every case gets on its outcome, the same on both sides, beside its
// own (docs/projects-plan.html, "How we judge the result"): the person's copy
// untouched, the person's words arrived byte for byte and once, every thread at
// rest reported, in the words its agent wrote, the commits and files each
// thread made on its branch, nothing meant for agents shown in a chat, and the
// panel's last state true to what the engine delivered.
import { createHash } from "node:crypto";
import { execFileSync } from "node:child_process";
import { existsSync, readFileSync } from "node:fs";
import { join } from "node:path";
import { RAN_OUT } from "./model-server.mjs";

const git = (cwd, env, ...args) => {
  try {
    return execFileSync("git", args, { cwd, env, encoding: "utf8", stdio: ["ignore", "pipe", "ignore"], maxBuffer: 64 * 1024 * 1024 });
  } catch {
    return null;
  }
};

/** The person's copy as it stands: its commit, its status and every file's content (ignored ones too), by hash. */
export function copyOf(work, env) {
  const head = git(work, env, "rev-parse", "HEAD")?.trim() ?? null;
  const status = git(work, env, "status", "--porcelain", "--ignored", "--untracked-files=all") ?? "";
  const files = (git(work, env, "ls-files", "-co", "--exclude-standard") ?? "").split("\n").filter(Boolean);
  const ignored = status
    .split("\n")
    .filter((line) => line.startsWith("!! "))
    .map((line) => line.slice(3))
    .filter((path) => !path.endsWith("/"));
  const hashes = {};
  for (const file of [...new Set([...files, ...ignored])].sort()) {
    const path = join(work, file);
    hashes[file] = existsSync(path) ? createHash("sha256").update(readFileSync(path)).digest("hex").slice(0, 16) : null;
  }
  return { head, status, hashes };
}

/** Everything a script of the case can say, by its key; and the thread names started with each key. */
export function scriptWords(scripts) {
  const says = new Map();
  const keyOfName = new Map();
  // A step made by a function of the request (random sequences): what it makes for the first hundred requests.
  const made = (step) => (typeof step === "function" ? Array.from({ length: 100 }, (_, index) => step("", index)) : [step]);
  const steps = (script) =>
    (Array.isArray(script) ? script : [...(script?.rules ?? []).map((rule) => rule.step), script?.otherwise]).filter(Boolean).flatMap(made).filter(Boolean);
  const calls = [];
  for (const [key, script] of Object.entries(scripts)) {
    const said = new Set([RAN_OUT]);
    for (const step of steps(script)) {
      if (typeof step.say === "string") said.add(step.say);
      for (const call of step.call ? [step.call] : (step.calls ?? [])) {
        calls.push({ key, call });
        if (call.action === "start_thread") {
          const started = String(call.args?.task ?? "").match(/^([\w-]+):/)?.[1];
          // One name may be started under several keys (two projects' "Alpha", a name used again): all of them.
          if (started && call.args?.name) keyOfName.set(call.args.name, [...new Set([...(keyOfName.get(call.args.name) ?? []), started])]);
        }
      }
    }
    says.set(key, said);
  }
  return { says, keyOfName, calls };
}

/** What Gentle Shell writes in any folder a session of it starts in: the host's, not a change to the person's work. */
export const HOST_WRITES = [".atl/.gitignore", ".atl/.skill-registry.cache.json", ".atl/skill-registry.md"];

/** Texts meant for agents only, as Projects words them to them; a person's chat never shows them. */
const FOR_AGENTS = [
  /ran without you asking\. What came in, in quotes/,
  /\[news\] The project changed since you were last told/,
  /That was from Projects\. The tool's own result/,
  /This is only for you to know and asks for no answer/,
];

/**
 * Adds the outcome checks to `t`. `v` is the normalised trace's view; `run` holds what the run left: `said` (the
 * person's words, as sent), `copyBefore`/`copyAfter`, `requests` (the model's requests), `scripts` (the case's model
 * scripts), `repo`, `env`, `normal` (to even out texts as the trace was) and `spec`.
 */
export function outcomeChecks(t, v, run) {
  const { spec } = run;
  // Safe: the person's own copy, byte for byte; only Gentle Shell's own three files, which it writes in any folder a
  // session of it starts in (with or without Projects), are kept apart as the host's writes (`hostWrites`).
  const [before, after] = [run.copyBefore, run.copyAfter];
  const touched = Object.keys({ ...before.hashes, ...after.hashes }).filter((file) => before.hashes[file] !== after.hashes[file]);
  run.hostWrites.push(...touched.filter((file) => HOST_WRITES.includes(file)));
  if (!spec.copyChanges) {
    const changed = touched.filter((file) => !HOST_WRITES.includes(file));
    const status = (text) => text.split("\n").filter((line) => !HOST_WRITES.some((file) => line.endsWith(` ${file}`) || line.endsWith(" .atl/"))).join("\n");
    t.ok(before.head === after.head && status(before.status) === status(after.status) && changed.length === 0, `your copy untouched${changed.length ? `: ${changed.slice(0, 5).join(", ")} changed` : before.head !== after.head ? ": its commit moved" : ""}`, ["safe"]);
  }
  // Exact: each thing the person wrote arrived as written, and once.
  const persons = v.received(undefined, "person").map((e) => e.text);
  for (const { text } of run.said) {
    const sent = run.normal(text);
    const arrived = persons.filter((one) => one === sent).length;
    t.ok(arrived >= 1, `your words arrived byte for byte: "${sent.slice(0, 60)}"`, ["exact"]);
    // After a compaction a conversation is sent anew with what it kept: "once" is judged only without one.
    const times = run.said.filter((one) => one.text === text).length;
    if (v.received(undefined, "summary").length === 0 && !spec.manyMains) t.ok(arrived <= times, `your words arrived once: "${sent.slice(0, 60)}"`, ["exact"]);
  }
  // Complete and exact: every thread at rest reported, in its agent's own words.
  const { says, keyOfName, calls } = scriptWords(run.scripts);
  const end = v.panel("end");
  for (const group of end?.groups ?? []) {
    if (["working", "needs", "waiting"].includes(group.group)) continue;
    for (const thread of group.threads) {
      if (spec.silent?.includes(thread.name)) continue;
      t.ok(v.received("main", "report").some((r) => r.from === thread.name), `${thread.name}, at rest, reported`, ["complete"]);
    }
  }
  for (const report of v.received("main", "report").filter((r) => r.outcome === "answered")) {
    const keys = (keyOfName.get(report.from) ?? []).filter((key) => says.has(key));
    if (keys.length === 0) continue;
    const words = keys.flatMap((key) => [...says.get(key)]).map(run.normal);
    t.ok(words.includes(report.text), `${report.from}'s report in its agent's words: "${String(report.text).slice(0, 60)}"`, ["exact"]);
  }
  // Correct: the commits and lines each thread's command made, on the branch it worked on.
  const asked = JSON.stringify(run.requests.map((record) => record.body.messages ?? []));
  for (const { call } of calls.filter(({ call }) => call.action === "bash")) {
    const command = String(call.args?.command ?? "");
    const folder = command.match(/^cd ([^ &]+) &&/)?.[1];
    const message = command.match(/git commit [^']*-q?a?m '([^']+)'/)?.[1];
    if (!folder || !message || !asked.includes(JSON.stringify(command).slice(1, -1))) continue;
    const log = git(folder, run.env, "log", "--format=%s", "-n", "200");
    t.ok(log !== null && log.split("\n").includes(message), `the commit "${message}" is on the branch of ${folder.split("/").at(-1)}`, ["correct"]);
    for (const [, line, file] of command.matchAll(/echo '([^']*)' >> ([\w./-]+)/g)) {
      const content = git(folder, run.env, "show", `HEAD:${file}`);
      t.ok(content !== null && content.includes(line), `${file} on that branch holds "${line}"`, ["correct"]);
    }
  }
  // Clear: no chat shows what is meant for agents only.
  for (const chat of v.entries.filter((e) => e.type === "chat" || e.type === "threadchat")) {
    for (const item of chat.lines ?? []) {
      const text = item.text ?? "";
      t.ok(!FOR_AGENTS.some((pattern) => pattern.test(text)), `the chat shows nothing meant for agents${text ? `: "${text.slice(0, 60)}"` : ""}`, ["clear"]);
    }
    const others = (chat.lines ?? []).filter((item) => item.kind === "other");
    t.ok(others.length === 0, `the chat shows no block of another kind${others.length ? `: "${String(others[0].text).slice(0, 60)}"` : ""}`, ["clear"]);
  }
  // Clear: the panel's last state true to what the engine delivered: a thread whose last report failed stands in
  // Failed, one whose last report answered isn't shown working, unless the person resolved it.
  for (const thread of (end?.groups ?? []).flatMap((group) => group.threads.map((one) => ({ ...one, group: group.group })))) {
    const last = v.received("main", "report").filter((r) => r.from === thread.name).at(-1);
    if (!last || thread.group === "resolved") continue;
    // Only where the record says it rests: as many reports as things it was given to work on.
    const threadKeys = keyOfName.get(thread.name) ?? [thread.name.toLowerCase()];
    const given = threadKeys.flatMap((key) => v.received(key)).filter((e) => ["task", "person", "answer", "message"].includes(e.kind)).length;
    const reported = v.received("main", "report").filter((r) => r.from === thread.name).length;
    const later = given > reported || spec.busyAtEnd?.includes(thread.name);
    if (last.outcome === "failed" && !later) t.equal(thread.group, "failed", `${thread.name} shows its failure`, ["clear"]);
    if (last.outcome === "answered" && !later) t.ok(thread.group !== "working", `${thread.name} isn't shown working after its report`, ["clear"]);
  }
}
