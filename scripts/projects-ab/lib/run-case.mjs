// Runs one case on one side: a fresh folder, the scripted model, the fake gh,
// the sample repository, the side's driver; then the trace, normalised, and the
// case's own assertions on it. Retries nothing.
import { mkdirSync, rmSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { checker } from "./check.mjs";
import { cleanEnv } from "./env.mjs";
import { diskOf, fakeGh, sampleRepository } from "./github.mjs";
import { startModelServer } from "./model-server.mjs";
import { normalise } from "./normalise.mjs";
import { entriesFromRequests, newTrace, view } from "./trace.mjs";

const CASE_MS = Number(process.env.AB_CASE_MS ?? 15 * 60_000);

/** The person's name as the host put it in the first message of a person. */
const personOf = (records) => {
  for (const record of records) {
    for (const message of record.body.messages ?? []) {
      const text = JSON.stringify(message.content ?? "");
      const name = text.match(/kind=\\"person\\"[^>]*name=\\"([^"\\]+)\\"/)?.[1];
      if (name) return name;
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
  const base = { dir, home: env.HOME, env, repo, gh };
  if (spec.setup) await spec.setup(base);
  const model = await startModelServer({ adapter: side.adapter, log: join(out, "requests.jsonl") });
  const trace = newTrace(spec.id, sideName);
  let driver;
  try {
    model.load(spec.model(base));
    driver = await side.open({
      dir,
      out,
      model,
      bin,
      port: where.port,
      clock: spec.clock === true,
      extraEnv: { BENV_PROJECTS_WATCH_MS: String(spec.watchMs ?? 1000), GENTLE_PROJECTS_WATCH_MS: String(spec.watchMs ?? 1000), ...(spec.env ?? {}) },
    });
    const received = () => entriesFromRequests(model.requests(), side.entriesOfMessage);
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
    trace.chat(await driver.chat());
    trace.panel("end", await driver.panel());
    trace.disk(diskOf(repo.work, env));
    for (const entry of received()) trace.add(entry);
    result.status = "ran";
  } catch (error) {
    result.failures.push(`error: ${error.stack ?? error}`);
    try {
      const path = join(out, "failed.png");
      await driver?.screenshot(path);
      result.shots.push(path);
    } catch {
      // no window
    }
    for (const entry of entriesFromRequests(model.requests(), side.entriesOfMessage)) trace.add(entry);
  } finally {
    await driver?.close().catch(() => {});
    await model.close();
    if (driver?.log) writeFileSync(join(out, "host.log"), driver.log());
  }
  // No real model may ever be called: every request came here, for the scripted model.
  const records = model.requests();
  for (const fault of model.faults()) result.failures.push(`the scripted model failed: ${fault}`);
  const foreign = records.filter((record) => record.body.model !== "mock");
  if (foreign.length > 0) result.failures.push(`a request named another model: ${foreign.map((r) => r.body.model).join(", ")}`);
  const context = {
    run: dir,
    home: env.HOME,
    person: personOf(records),
    worktrees: [side.worktreeRoot(env.HOME), side.worktreeRoot("~")],
    tools: side.TOOL_NAMES,
    marks: side.marksOf(records),
  };
  const normal = normalise(trace.toJSON(), context);
  writeFileSync(join(out, "trace.raw.json"), `${JSON.stringify(trace.toJSON(), null, 1)}\n`);
  writeFileSync(join(out, "trace.json"), `${JSON.stringify(normal, null, 1)}\n`);
  if (result.status === "ran") {
    const t = checker();
    try {
      spec.check(view(normal), t, { records, repo });
    } catch (error) {
      t.failures.push(`check threw: ${error.stack ?? error}`);
    }
    result.failures.push(...t.failures);
    result.status = result.failures.length === 0 ? "passed" : "failed";
  }
  result.ms = Date.now() - started;
  result.trace = normal;
  return result;
}
