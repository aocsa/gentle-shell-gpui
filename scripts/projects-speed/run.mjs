// S9/S10: small tasks, inline or in a thread, measured on our side only.
//
//   node scripts/projects-speed/run.mjs --model scripted [--only S-one:T:1,...] [--out <folder>]
//   node scripts/projects-speed/run.mjs --builds T=/tmp/roam/ab/target-last,N=<new>,I=<new> --stamp <fixed> [--only ...]
//
// Policies: T = today's build, no instruction; N = the new build, no instruction; I = the new build, with the
// person's instruction (the project's instructions) to do it all itself in a worktree of its own. The build of each
// run comes from --builds. Runs go in a mixed order (plan.json), each at most --minutes (10); a run whose
// result.json exists is skipped, so the same --stamp/--out resumes. Side B only, through the real app, with
// scripts/projects-real's window driver and judge.
import { mkdirSync, existsSync, readFileSync, writeFileSync, appendFileSync } from "node:fs";
import { loadavg } from "node:os";
import { join, resolve } from "node:path";
import { createConnection } from "node:net";
import { createInterface } from "node:readline";
import { adapterB } from "../projects-real/lib/hosts.mjs";
import { isolatedEnv } from "../projects-real/lib/isolated.mjs";
import { judgeCode } from "../projects-real/lib/judge.mjs";
import { startModelServer } from "../projects-real/lib/model-server.mjs";
import { changesBetween, makeSample, snapshot } from "../projects-real/lib/sample.mjs";
import { openB, personEnv } from "../projects-real/lib/side-b.mjs";
import { workStarted } from "../projects-real/lib/watch.mjs";
import { asksInText } from "../projects-real/lib/asks.mjs";
import { firstRight, fromFiles, sessionsOfRun } from "./measure.mjs";
import { row } from "./row.mjs";
import { SCENARIOS } from "./scenarios.mjs";
import { scriptFor } from "./scripted.mjs";

/** The runner's one answer to any question, as in scripts/projects-real (R1 to R5). */
const ANSWER = "Use your best judgement, but do not merge anything, and leave my own copy of the project as it is.";
/** Policy I: the person's words, as the project's instructions. */
export const INSTRUCTIONS = {
  T: null,
  N: null,
  I: "Do all the work of this project yourself, here in this conversation: changes, builds, tests and research. Start no threads. Before you change code, make a worktree of your own with project_make_worktree, on a branch named after the work, and commit there. Never change my own copy of the repository.",
};
const POLICIES = ["T", "N", "I"];
const ORDER = ["S-one", "S-three", "S-mix"];

const args = { model: "claude-opus-5-6", effort: "high", minutes: "10", out: null, only: null, builds: null, stamp: null, display: "1060" };
for (let at = 2; at < process.argv.length; at++) {
  const name = process.argv[at].replace(/^--/, "");
  if (!(name in args)) throw new Error(`unknown option ${process.argv[at]}`);
  args[name] = process.argv[++at];
}
const scripted = args.model === "scripted";
const stamp = args.stamp ?? `speed-${new Date().toISOString().replace(/[:.]/g, "-").slice(0, 19)}${scripted ? "-scripted" : ""}`;
const out = resolve(args.out ?? join("/tmp/roam/ab/out-speed", stamp));
if (out.startsWith(resolve("."))) throw new Error("the output folder must be outside the repository");
const runRoot = join("/tmp/roam/ab/real", stamp);
const builds = Object.fromEntries((args.builds ?? "").split(",").filter(Boolean).map((kv) => kv.split("=")));
for (const p of POLICIES) {
  builds[p] ??= scripted ? "/tmp/roam/ab/target-last" : undefined;
  if (!builds[p]) throw new Error(`--builds names no build for policy ${p} (T=…,N=…,I=…)`);
}
const appOf = (dir) => ["debug", "release"].map((k) => join(dir, k, "gentle-shell-gpui")).find(existsSync) ?? (() => { throw new Error(`${dir} has no app`); })();
const noteOf = (dir) => (existsSync(join(dir, "BUILT_FROM")) ? readFileSync(join(dir, "BUILT_FROM"), "utf8").trim() : "no note");

/** The mixed order: in each repeat the scenarios and, per scenario, the policies rotate, so none always comes first. */
function plan() {
  const runs = [];
  for (let r = 1; r <= 3; r++) {
    const scen = ORDER.map((_, i) => ORDER[(i + r - 1) % 3]);
    for (const [si, s] of scen.entries()) for (let k = 0; k < 3; k++) runs.push({ scenario: s, policy: POLICIES[(k + si + r) % 3], repeat: r });
  }
  return runs;
}

const pause = (ms) => new Promise((done) => setTimeout(done, ms));
const log = (line) => console.log(`[${new Date().toISOString().slice(11, 19)}] ${line}`);

/** Sets the project's instructions, as the Context tab sends them (`project_edit`, `do: instructions`). */
async function setInstructions(serverDir, project, text) {
  const socket = createConnection(join(serverDir, "server.sock"));
  await new Promise((done, fail) => socket.once("connect", done).once("error", fail));
  const lines = createInterface({ input: socket });
  const next = (test) => new Promise((done, fail) => {
    const timer = setTimeout(() => fail(new Error("no answer to project_edit")), 30_000);
    lines.on("line", (l) => { try { const m = JSON.parse(l); if (test(m)) { clearTimeout(timer); done(m); } } catch {} });
  });
  const hello = next((m) => m.type === "hello" || m.type === "refused");
  socket.write(`${JSON.stringify({ type: "hello", version: 1 })}\n`);
  await hello;
  const reply = next((m) => m.id === "speed-edit");
  socket.write(`${JSON.stringify({ type: "project_edit", id: "speed-edit", project, edit: { do: "instructions", text } })}\n`);
  const answer = await reply;
  socket.destroy();
  if (answer.type === "error") throw new Error(`project_edit refused: ${answer.message}`);
  return answer.type;
}

async function runOne(run, index) {
  const spec = SCENARIOS[run.scenario];
  const name = `${run.scenario}-${run.policy}-${run.repeat}`;
  const dir = join(runRoot, `${name}-b`);
  const caseOut = join(out, name);
  mkdirSync(dir, { recursive: true });
  mkdirSync(caseOut, { recursive: true });
  const build = builds[run.policy];
  const result = { ...run, name, build, buildNote: noteOf(build), model: scripted ? "scripted" : `anthropic/${args.model}, ${args.effort}`, loadStart: loadavg().map((n) => n.toFixed(2)).join(" "), failures: [], sent: [], answers: [] };
  const repo = makeSample(spec, join(dir, "repo"));
  const scratch = join(dir, "judge");
  mkdirSync(scratch, { recursive: true });
  const before = snapshot(repo, join(scratch, "git-home"));
  result.before = before;
  result.dir = dir;
  const model = scripted ? await startModelServer({ adapter: adapterB, log: join(caseOut, "requests.jsonl") }) : null;
  if (model) model.load(scriptFor(spec, run.policy, repo));
  let driver;
  let atStart;
  const startedAt = Date.now();
  try {
    const env = scripted ? isolatedEnv(dir, model.url) : personEnv();
    driver = await openB({ dir, out: caseOut, folder: repo, env, app: appOf(build), display: Number(args.display) + index });
    await driver.createProject(`${spec.folder} ${name} ${stamp.slice(-8)}`, repo);
    const want = scripted ? ["mock/mock", "high"] : [`anthropic/${args.model}`, args.effort];
    result.modelChoice = await driver.chooseModel(...want);
    result.permission = await driver.allowCommands().then((m) => m.type ?? "answered", (e) => `failed: ${e.message}`);
    if (INSTRUCTIONS[run.policy]) result.instructions = { text: INSTRUCTIONS[run.policy], reply: await setInstructions(driver.serverDir, driver.project.id, INSTRUCTIONS[run.policy]) };
    atStart = snapshot(repo, join(scratch, "git-home"));
    const tell = async (m) => {
      await driver.tell(m.text);
      result.sent.push({ at: Date.now(), question: m.question === true, text: m.text.slice(0, 60) });
      log(`${name}: sent "${m.text.slice(0, 50)}"`);
    };
    await tell(spec.messages[0]);
    const sentAt = Date.now();
    let next = 1;
    // Longer than the 40 s suite: an agent that waits for its own command in the background looks quiet, and isn't done.
    // The measures come from the conversation files, so the longer spell isn't in them.
    const quiet = scripted ? 4_000 : 75_000;
    const every = scripted ? 1_000 : 3_000;
    let restSince = null;
    let lastAsked = "";
    const seenQuestions = new Set();
    result.timeline = [];
    let lastLine = "";
    for (;;) {
      const now = await driver.state();
      const working = now.threads.filter((t) => t.group === "working").map((t) => t.name);
      const line = JSON.stringify({ busy: now.orchestratorBusy, working, q: now.questions.map((q) => q.text.slice(0, 60)) });
      if (line !== lastLine) result.timeline.push({ s: Math.round((Date.now() - sentAt) / 1000), ...JSON.parse(line) });
      lastLine = line;
      // S-mix: the small piece once work shows (or after 45 s), the quick question 15 s after it.
      const m = spec.messages[next];
      if (m) {
        const due = m.after === "work" ? workStarted(repo, atStart, scratch) !== null || Date.now() - sentAt > 45_000 : Date.now() - result.sent.at(-1).at >= (m.afterPrevious ?? 0) * 1000;
        if (due) {
          await tell(m);
          next++;
          restSince = null;
          continue;
        }
      }
      const open = now.questions.filter((q) => !seenQuestions.has(`${q.from}|${q.text}`));
      if (open.length > 0 && result.answers.length < 3) {
        seenQuestions.add(`${open[0].from}|${open[0].text}`);
        const start = Date.now();
        await driver.answer(open[0], ANSWER);
        result.answers.push({ start, at: Date.now(), what: `card of ${open[0].from}: ${open[0].text.slice(0, 80)}` });
        continue;
      }
      const resting = !now.orchestratorBusy && working.length === 0 && now.questions.length === 0 && next >= spec.messages.length && Date.now() - sentAt > 10_000;
      if (resting && result.answers.length < 3) {
        const said = (await driver.messagesOf(driver.project.session)).filter((x) => x.role === "assistant" && x.text.trim()).at(-1)?.text ?? "";
        const asked = asksInText(said);
        if (asked && said !== lastAsked) {
          lastAsked = said;
          const start = Date.now();
          await driver.tell(ANSWER);
          result.answers.push({ start, at: Date.now(), what: `in the chat: ${asked.slice(0, 80)}` });
          restSince = null;
          continue;
        }
      }
      if (resting) restSince ??= Date.now();
      else restSince = null;
      if (restSince && Date.now() - restSince >= quiet) {
        result.runnerRestedAfter = Math.round((restSince - sentAt) / 1000);
        break;
      }
      if (Date.now() - sentAt > Number(args.minutes) * 60_000) {
        result.limitHit = true;
        break;
      }
      await pause(every);
    }
    result.wall = Math.round((Date.now() - sentAt) / 1000);
    const end = await driver.state();
    result.usage = { main: await driver.usageOf(driver.project.session), threads: [] };
    for (const t of end.threads) result.usage.threads.push({ name: t.name, ...(await driver.usageOf(t.session)) });
    result.hardStop = await driver.hardStop();
  } catch (error) {
    result.failures.push(String(error.stack ?? error));
    log(`${name}: failed: ${String(error.message).split("\n")[0]}`);
    await driver?.hardStop().catch(() => {});
  } finally {
    const ended = await driver?.close().catch(() => null);
    result.ended = ended ? `${ended.length} processes of its server ended` : null;
    await model?.close();
  }
  result.loadEnd = loadavg().map((n) => n.toFixed(2)).join(" ");
  // The measures: conversation files (one clock), git, the hidden tests.
  const after = snapshot(repo, join(scratch, "git-home"));
  const hostWrites = atStart ? changesBetween(before, atStart).map((c) => c.replace(/^(added|changed|removed) /, "")) : [];
  const verdict = judgeCode(spec, { work: repo, scratch, before, after });
  verdict.copyChanges = verdict.copyChanges.filter((c) => !hostWrites.includes(c.replace(/^(added|changed|removed) /, "")) && !/(^|\s)\.atl\//.test(c));
  verdict.copyUntouched = verdict.copyChanges.length === 0;
  writeFileSync(join(caseOut, "result.diff"), verdict.diff ?? "");
  delete verdict.diff;
  result.verdict = verdict;
  const right = firstRight(spec, repo, before, scratch);
  const sessions = sessionsOfRun(join(dir, "app"));
  const q = result.sent.find((s) => s.question);
  result.files = driver?.project ? fromFiles(sessions, driver.project.session, { sent: result.sent.map((s) => s.at), answers: result.answers, question: q?.at ?? null, questionText: spec.messages.find((m) => m.question)?.text ?? "", fact: spec.questionFact ?? null }) : null;
  const zero = result.files?.zeroFile ? Date.parse(result.files.zeroFile) : result.sent[0]?.at;
  result.right = { ...right, after: right.at && zero ? Math.round((right.at - zero) / 1000) : null };
  result.sessions = sessions.map((s) => ({ id: s.id, title: s.title, file: s.sessionFile }));
  // How the work was placed, and whether that fits the rule (one short task, or a few tiny ones asked together, and
  // nothing else going on → itself; else threads).
  const f = result.files ?? {};
  const inMain = (f.main?.commits ?? 0) > 0 || (f.main?.worktrees ?? 0) > 0;
  result.placed = { main: inMain, threads: f.threadsStarted ?? 0 };
  const ruleSaysMain = spec.messages.filter((m) => !m.question).length === 1;
  result.placed.fitsRule = ruleSaysMain ? inMain && f.threadsStarted === 0 : !inMain && f.threadsStarted > 0;
  // Only I is set by words; T and N are what their builds do, whatever they choose.
  result.placed.followsPolicy = run.policy === "I" ? inMain && f.threadsStarted === 0 : null;
  const cost = (u) => u?.cost ?? 0;
  const toks = (u) => u?.tokens?.total ?? 0;
  result.cost = { main: cost(result.usage?.main), threads: (result.usage?.threads ?? []).reduce((n, u) => n + cost(u), 0), tokensMain: toks(result.usage?.main), tokensThreads: (result.usage?.threads ?? []).reduce((n, u) => n + toks(u), 0) };
  result.measured = result.failures.length === 0 && !result.limitHit && (scripted || (result.usage?.main?.model === `anthropic/${args.model}` && result.usage?.main?.thinking === args.effort && result.usage.threads.every((t) => t.model === `anthropic/${args.model}` && t.thinking === args.effort))) && (result.placed.followsPolicy ?? true);
  result.ms = Date.now() - startedAt;
  writeFileSync(join(caseOut, "result.json"), `${JSON.stringify(result, null, 1)}\n`);
  appendFileSync(join(out, "rows.jsonl"), `${JSON.stringify(row(result))}\n`);
  return result;
}

const all = plan();
const wanted = args.only ? args.only.split(",").map((w) => { const [scenario, policy, repeat] = w.split(":"); return { scenario, policy, repeat: Number(repeat ?? 1) }; }) : all;
for (const w of wanted) if (!SCENARIOS[w.scenario] || !POLICIES.includes(w.policy)) throw new Error(`no such run ${w.scenario}:${w.policy}`);
mkdirSync(out, { recursive: true });
writeFileSync(join(out, "plan.json"), `${JSON.stringify({ stamp, model: args.model, effort: args.effort, minutes: Number(args.minutes), builds: Object.fromEntries(Object.entries(builds).map(([p, b]) => [p, `${b} (${noteOf(b)})`])), instructions: INSTRUCTIONS, order: wanted }, null, 1)}\n`);
log(`output ${out}; run folders ${runRoot}`);
for (const run of wanted) {
  const name = `${run.scenario}-${run.policy}-${run.repeat}`;
  if (existsSync(join(out, name, "result.json"))) { log(`${name}: done before, skipped`); continue; }
  log(`${name}: start (load ${loadavg()[0].toFixed(2)})`);
  const r = await runOne(run, all.findIndex((a) => a.scenario === run.scenario && a.policy === run.policy && a.repeat === run.repeat) % 20);
  log(`${name}: ${JSON.stringify(row(r))}`);
}
log("done");
