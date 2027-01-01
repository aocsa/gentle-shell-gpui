// Runs one case on one side: a fresh folder, the scripted model, the fake gh,
// the sample repository, the side's driver; then the trace, normalised, and the
// case's own assertions on it. Retries nothing.
import { mkdirSync, rmSync, writeFileSync } from "node:fs";
import { hostname } from "node:os";
import { join } from "node:path";
import { checker, marksOf } from "./check.mjs";
import { cleanEnv } from "./env.mjs";
import { diskOf, fakeGh, sampleRepository } from "./github.mjs";
import { startModelServer } from "./model-server.mjs";
import { normalise } from "./normalise.mjs";
import { copyOf, outcomeChecks } from "./outcome.mjs";
import { entriesFromRequests, newTrace, view } from "./trace.mjs";

const CASE_MS = Number(process.env.AB_CASE_MS ?? 15 * 60_000);
/** A wait for the work that ran out, or the case's own time. */
const TIMED_OUT = /^(timed out|case took longer than)/;
/** Errors of the harness's own driving and reading, not of a side. */
const HARNESS = /^(side [AB]( window)?: |not built|the paste into|the clipboard|a screen of the conversation|the virtual display|the app's driver never listened|Xvfb )|side [AB] window: /;

/** The person's name as side A's host put it: the sender tag that opens a message of a person (never text inside one). */
const personOf = (records) => {
  for (const record of records) {
    for (const message of record.body.messages ?? []) {
      const first = Array.isArray(message.content) ? message.content[0]?.text : undefined;
      const name = first?.match(/^<sender kind="person"[^>]*name="([^"]+)"\/>$/)?.[1];
      if (message.role === "user" && name) return name;
    }
  }
  return undefined;
};

/** Polls `test` every 200 ms until it holds. */
export async function poll(test, what, timeout = 120_000) {
  const start = Date.now();
  for (;;) {
    const value = await test();
    if (value) return value;
    if (Date.now() - start > timeout) throw new Error(`timed out: ${what}`);
    await new Promise((done) => setTimeout(done, 200));
  }
}

/**
 * Runs `spec` on `side` (the side module). `where` = { root, out, port }.
 * Answers the result, with the normalised trace.
 */
export async function runCase(spec, side, where) {
  const started = Date.now();
  const sideName = side.adapter.side;
  const result = { case: spec.id, title: spec.title, side: sideName, status: "error", failures: [], shots: [] };
  if (spec.blocked !== undefined) return { ...result, status: "blocked", failures: [spec.blocked] };
  const dir = join(where.root, sideName, spec.id);
  const out = join(where.out, spec.id, sideName);
  rmSync(dir, { recursive: true, force: true });
  rmSync(out, { recursive: true, force: true });
  mkdirSync(dir, { recursive: true });
  mkdirSync(out, { recursive: true });
  const env = cleanEnv(dir);
  const bin = join(dir, "bin");
  const gh = fakeGh(dir, bin, spec.gh ?? {});
  const repo = sampleRepository(dir, env);
  // Where this side puts worktrees: a case's scripts name folders there.
  const base = { dir, home: env.HOME, env, repo, gh, worktrees: side.worktreeRoot(env.HOME), port: where.port, side: side.adapter.side };
  const model = await startModelServer({ adapter: side.adapter, log: join(out, "requests.jsonl") });
  const trace = newTrace(spec.id, sideName);
  // Side A's page is read by what is drawn only (lib/page-read.mjs); traces saved before that lack this fact, and the
  // rescore leaves out what the older reader took from text the page didn't show.
  if (sideName === "a") trace.add({ type: "fact", name: "page-reader", value: "visible-only" });
  let driver;
  /** What the person wrote, as sent; the person's copy before the run and after. */
  const said = [];
  let copyBefore = null;
  let copyAfter = null;
  let scripts = {};
  try {
    base.modelUrl = model.url;
    if (spec.setup) await spec.setup(base);
    scripts = spec.model(base);
    model.load(scripts);
    copyBefore = copyOf(repo.work, env);
    // The scripts as written, for the outcome checks (the model server marks rules it used).
    scripts = spec.model(base);
    driver = await side.open({
      dir,
      out,
      model,
      bin,
      port: where.port,
      clock: spec.clock === true,
      extraEnv: { BENV_PROJECTS_WATCH_MS: String(spec.watchMs ?? 1000), GENTLE_PROJECTS_WATCH_MS: String(spec.watchMs ?? 1000), ...(spec.env ?? {}) },
    });
    if (driver.through) result.through = driver.through;
    // A restart is a fact of the run: a row of "Differences on purpose" depends on it.
    const restart = driver.restart.bind(driver);
    driver.restart = async (options) => {
      trace.add({ type: "fact", name: "restarted", value: options?.kill === true ? "kill" : "stop" });
      return restart(options);
    };
    // The harness's own time, by kind, the same way on both sides: typing the person's words, scrolling through a
    // conversation to read it, reading the panel, and waiting for the panel to show what a step needs.
    const harnessMs = { typing: 0, scrolling: 0, reading: 0, waiting: 0 };
    const kinds = {
      typing: ["tell", "write", "answer", "setInstructions", "setMemory", "addMemoryLine", "renameChat", "renameView"],
      scrolling: ["chat"],
      reading: ["panel", "context", "machines", "views", "card", "projects", "search"],
      waiting: ["until"],
    };
    for (const [kind, names] of Object.entries(kinds)) {
      for (const name of names) {
        if (typeof driver[name] !== "function") continue;
        const original = driver[name].bind(driver);
        driver[name] = async (...args) => {
          const start = Date.now();
          try {
            return await original(...args);
          } finally {
            harnessMs[kind] += Date.now() - start;
          }
        };
      }
    }
    result.harnessMs = harnessMs;
    // What the person writes is kept as sent, to check it arrived byte for byte.
    for (const name of ["tell", "write"]) {
      const original = driver[name].bind(driver);
      driver[name] = async (...args) => {
        said.push({ how: name, text: String(name === "tell" ? args[0] : args[1]) });
        return original(...args);
      };
    }
    const received = () => entriesFromRequests(model.requests(), side.entriesOfMessage, side.traceContext?.(base));
    const ctx = {
      ...base,
      d: driver,
      m: model,
      out,
      cp: async (at) => trace.panel(at, await driver.panel()),
      cpWith: (at, panel) => trace.panel(at, panel),
      shot: async (name) => {
        const path = join(out, `${name}.png`);
        await driver.screenshot(path);
        result.shots.push(path);
      },
      received,
      /** Waits until the entries from the requests satisfy `test`. */
      untilReceived: (test, what, timeout) => poll(() => test(view(received())), what, timeout),
      poll,
      note: (entry) => trace.add(entry),
    };
    let timer;
    await Promise.race([
      spec.run(ctx),
      new Promise((_, fail) => {
        timer = setTimeout(() => fail(new Error(`case took longer than ${CASE_MS / 60_000} minutes`)), CASE_MS);
      }),
    ]).finally(() => clearTimeout(timer));
    await ctx.shot("end");
    // A window run that reached for the protocol for the person isn't compared.
    if (driver.usedProtocol) result.through = "protocol";
    trace.chat(await driver.chat());
    trace.panel("end", await driver.panel());
    trace.disk(diskOf(repo.work, env));
    copyAfter = copyOf(repo.work, env);
    result.driverMs = driver.costs ?? null;
    for (const entry of received()) trace.add(entry);
    // How many model turns each conversation took (compared; a row explains queued words taking more).
    const turns = new Map();
    for (const record of model.requests()) if (record.conv !== "aux") turns.set(record.conv, (turns.get(record.conv) ?? 0) + 1);
    for (const [to, count] of turns) trace.add({ type: "turns", to, count });
    result.status = "ran";
  } catch (error) {
    // What this machine can't do is blocked, with its reason; never passed.
    if (String(error.message).startsWith("blocked:")) result.status = "blocked";
    // A run the harness itself couldn't drive or read says nothing of the side: not measured, with the reason. What
    // the app or engine did wrong ("the app's: …", a wait for the work that timed out) stays a failure of the side.
    if (HARNESS.test(String(error.message))) result.notMeasured = String(error.message).split("\n")[0].slice(0, 300);
    // A wait that ran out while other runs load the machine says nothing of the side either: not measured, to run
    // again (the person's decision for runs beside the real-model ones).
    else if (TIMED_OUT.test(String(error.message))) result.notMeasured = `timed out under load, to run again: ${String(error.message).split("\n")[0].slice(0, 240)}`;
    result.failures.push(`${result.status === "blocked" ? "" : "error: "}${error.stack ?? error}`);
    try {
      const path = join(out, "failed.png");
      await driver?.screenshot(path);
      result.shots.push(path);
    } catch {
      // no window
    }
    // What the window showed then, as a screen reader heard it: the evidence of a failed step.
    if (driver?.debugTree) {
      try {
        const nodes = await driver.debugTree();
        writeFileSync(join(out, "failed-tree.txt"), nodes.filter((n) => n.name && n.box?.[2] > 0).map((n) => `${"  ".repeat(Math.min(n.depth, 20))}${n.role} ${JSON.stringify(n.name)} ${JSON.stringify(n.box)}${n.value != null ? ` =${JSON.stringify(n.value)}` : ""}`).join("\n"));
      } catch {
        // no tree
      }
    }
    for (const entry of entriesFromRequests(model.requests(), side.entriesOfMessage, side.traceContext?.(base))) trace.add(entry);
  } finally {
    await driver?.close().catch(() => {});
    await model.close();
    await spec.teardown?.(base);
    if (driver?.log) writeFileSync(join(out, "host.log"), driver.log());
  }
  // No real model may ever be called: every request came here, for the scripted model.
  const records = model.requests();
  for (const fault of model.faults()) result.failures.push(`the scripted model failed: ${fault}`);
  const foreign = records.filter((record) => !["mock", "mock-deep"].includes(record.body.model));
  if (foreign.length > 0) result.failures.push(`a request named another model: ${foreign.map((r) => r.body.model).join(", ")}`);
  const context = {
    run: dir,
    home: env.HOME,
    // The person as each host names them: Pi Roam from the account, ours by the run's USER.
    person: [personOf(records), env.USER].filter(Boolean),
    worktrees: [side.worktreeRoot(env.HOME), side.worktreeRoot("~")],
    tools: side.TOOL_NAMES,
    marks: side.marksOf(records),
    machines: ["This device", "This machine", hostname()],
  };
  const normal = normalise(trace.toJSON(), context);
  // Cases whose threads finish at one moment on purpose: the order of what reached these conversations is a race
  // on both sides, so it is compared sorted (`unordered`).
  // A case's own evening out, where which of two racing things wins isn't the point (named and explained in the case).
  if (spec.evenOut) {
    const even = (value) =>
      typeof value === "string"
        ? spec.evenOut.reduce((text, [pattern, to]) => text.replace(pattern, to), value)
        : Array.isArray(value)
          ? value.map(even)
          : value && typeof value === "object"
            ? Object.fromEntries(Object.entries(value).map(([k, v]) => [k, even(v)]))
            : value;
    normal.entries = even(normal.entries);
  }
  if ((spec.unordered ?? []).length > 0) {
    // Their thread lines and the order of threads within a group are that race too.
    for (const entry of normal.entries) {
      if (entry.type === "chat") entry.lines = entry.lines.toSorted((a, b) => JSON.stringify(a).localeCompare(JSON.stringify(b)));
      if (entry.type === "panel") for (const group of entry.groups) group.threads = group.threads.toSorted((a, b) => a.name.localeCompare(b.name));
    }
  }
  for (const to of spec.unordered ?? []) {
    const at = normal.entries.map((e, n) => (e.type === "received" && e.to === to ? n : -1)).filter((n) => n >= 0);
    const sorted = at.map((n) => normal.entries[n]).toSorted((a, b) => JSON.stringify(a).localeCompare(JSON.stringify(b)));
    at.forEach((n, k) => (normal.entries[n] = sorted[k]));
  }
  writeFileSync(join(out, "trace.raw.json"), `${JSON.stringify(trace.toJSON(), null, 1)}\n`);
  writeFileSync(join(out, "trace.json"), `${JSON.stringify(normal, null, 1)}\n`);
  if (result.status === "ran") {
    const t = checker();
    try {
      spec.check(view(normal), t, { records, repo });
      outcomeChecks(t, view(normal), {
        spec,
        said,
        copyBefore,
        copyAfter,
        requests: records,
        scripts,
        env,
        normal: (text) => normalise(text, context),
        hostWrites: (result.hostWrites = []),
      });
    } catch (error) {
      t.failures.push(`check threw: ${error.stack ?? error}`);
      result.notMeasured = `the checks threw: ${String(error.message ?? error).slice(0, 200)}`;
    }
    result.failures.push(...t.failures);
    result.checks = t.checks;
    result.marks = marksOf(t.checks);
    result.status = result.failures.length === 0 ? "passed" : "failed";
  }
  result.ms = Date.now() - started;
  result.trace = normal;
  return result;
}
