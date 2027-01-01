// Every way out of R6's question card, clicked in the window as a person does,
// with the scripted model (no real model is called):
//   option 1, option 2, option 3, own words, Decline, and Submit pressed
//   before anything is chosen (which must do nothing).
// Side A: the card in the orchestrator's chat (Pi Roam, Chromium).
// Side B: the card in the chat AND the card under a thread's row in the panel.
// For each: pictures before the click, after choosing and after submitting;
// the card settled; what the agent received (from the scripted model's own
// requests: exactly the words, or the decline); the session went on (its next
// request) and how many seconds that took.
//
//   REAL_B_BUILD=/tmp/roam/ab/target-last node scripts/projects-real/choices-probe.mjs [--side a|b|both] [--display 960]
//
// Results: /tmp/roam/ab/choices-probe/<stamp>/ (table.md, results.json, pictures).
import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { arrivedExactly, OPTIONS, OWN_WORDS, QUESTION, receivedOf } from "./lib/choices.mjs";
import { PATHS } from "./lib/env.mjs";
import { adapterA, adapterB } from "./lib/hosts.mjs";
import { isolatedEnv } from "./lib/isolated.mjs";
import { HOST_NOTE, startModelServer, textOf } from "./lib/model-server.mjs";
import { makeSample } from "./lib/sample.mjs";
import { act } from "./lib/scripted.mjs";
import { openA } from "./lib/side-a.mjs";
import { newestBuild, openB } from "./lib/side-b.mjs";
import r6 from "./cases/r6.mjs";

const argv = process.argv.slice(2);
const opt = (name, fallback) => (argv.includes(`--${name}`) ? argv[argv.indexOf(`--${name}`) + 1] : fallback);
const sides = opt("side", "both") === "both" ? ["a", "b"] : [opt("side")];
const display = Number(opt("display", "960"));
if (display < 960) throw new Error("--display: 960 and up (lower ones belong to other runners)");
const stamp = new Date().toISOString().replace(/[:.]/g, "-").slice(0, 19);
const out = join(PATHS.root, "choices-probe", stamp);
mkdirSync(out, { recursive: true });
const pause = (ms) => new Promise((done) => setTimeout(done, ms));
const log = (line) => console.log(`[${new Date().toISOString().slice(11, 19)}] ${line}`);

/** The ways out of the card, in the order they are tried; the first question also gets Submit before a choice. */
const WAYS = [
  { name: "option 1", how: { kind: "option", index: 0 }, words: OPTIONS[0] },
  { name: "option 2", how: { kind: "option", index: 1 }, words: OPTIONS[1] },
  { name: "option 3", how: { kind: "option", index: 2 }, words: OPTIONS[2] },
  { name: "own words", how: { kind: "words", words: OWN_WORDS }, words: OWN_WORDS },
  { name: "Decline", how: { kind: "decline" }, words: null },
];

/** The messages that aren't a host's own note. */
const real = (body) => (body.messages ?? []).filter((m) => !((m.role === "user" || m.role === "tool") && textOf(m.content).startsWith(HOST_NOTE)));
/** How many times this conversation asked the question so far. */
const asked = (body) => real(body).filter((m) => m.role === "assistant" && (m.tool_calls ?? []).some((c) => (c.function?.arguments ?? "").replace(/\\+/g, "").includes("bloom implementation"))).length;

/**
 * The asking agent: the question with its three options; after each answer it asks again (that next request is its
 * work going on), until every way was tried; then it says it is done.
 */
const askingAgent = ({ body }) => {
  const messages = real(body);
  const last = messages.at(-1);
  const n = asked(body);
  const lastCall = messages.findLast((m) => m.role === "assistant" && (m.tool_calls ?? []).length > 0)?.tool_calls.map((c) => c.function?.arguments ?? "").join(" ") ?? "";
  if (last?.role === "tool") {
    // After its work (a command that takes a few seconds, so the settled card shows before the next one comes): ask again.
    if (lastCall.includes("went-on-after-answer")) return n < WAYS.length ? { call: act("ask", { question: QUESTION, choices: OPTIONS }) } : { say: "Thanks, that was every answer." };
    return { say: "Waiting for your answer." };
  }
  if (n === 0) return { call: act("ask", { question: QUESTION, choices: OPTIONS }) };
  // An answer came: the work goes on, with a command of its own.
  return { call: act("bash", { command: `sleep 8; echo went-on-after-answer-${n}` }) };
};

/** Scripts of the probe: `chat` asks in the orchestrator's chat; `panel` has a thread ask, shown under its row. */
const scripts = (place) =>
  place === "chat"
    ? { main: askingAgent }
    : {
        main: ({ body }) => (asked(body) === 0 && !real(body).some((m) => m.role === "assistant" && (m.tool_calls ?? []).length > 0) ? { call: act("start_thread", { name: "asker", task: "asker: Ask the person which comparison they mean." }) } : { say: "Noted." }),
        asker: askingAgent,
      };

/** The conversation key a place's question lives in. */
const convOf = (place) => (place === "chat" ? "main" : "asker");

async function probe(side, place, index) {
  const dir = join(PATHS.root, "choices-probe-run", `${stamp}-${side}-${place}`);
  const shots = join(out, `${side}-${place}`);
  mkdirSync(dir, { recursive: true });
  mkdirSync(shots, { recursive: true });
  const model = await startModelServer({ adapter: side === "a" ? adapterA : adapterB, log: join(shots, "requests.jsonl") });
  model.load(scripts(place));
  const repo = makeSample(r6, join(dir, "repo"));
  const rows = [];
  const faults = [];
  let driver;
  try {
    driver =
      side === "a"
        ? await openA({ dir, out: shots, scripted: { url: model.url }, port: 48060 + index })
        : await openB({ dir, out: shots, folder: repo, env: isolatedEnv(dir, model.url), app: newestBuild().app, display: display + index });
    await driver.createProject(`LRU probe ${side} ${place}`, repo);
    if (side === "b") await driver.allowCommands().catch(() => null);
    await driver.tell(r6.message);
    const conv = convOf(place);
    let seenDialogs = new Set();
    for (const [at, way] of WAYS.entries()) {
      // The next open question of the asking agent.
      let question = null;
      for (let n = 0; n < 90 && !question; n++) {
        const now = await driver.state();
        question = now.questions.find((q) => (place === "chat" ? q.from === "orchestrator" : q.from === "asker") && !seenDialogs.has(q.dialog ?? `${q.text}#${at}`)) ?? null;
        if (!question) await pause(1000);
      }
      if (!question) {
        rows.push({ side, place, way: way.name, clicked: false, notClicked: "the question never showed" });
        break;
      }
      seenDialogs.add(question.dialog ?? `${question.text}#${at}`);
      const options = side === "a" ? await driver.optionsOf(question) : question.options;
      const shot = (what) => async (stage) => driver.screenshot(join(shots, `${String(at + 1).padStart(2, "0")}-${what}-${stage}.png`));
      const row = { side, place, way: way.name, question: question.text, options };
      // Submit before anything is chosen: nothing may happen.
      if (at === 0) {
        const before = model.count(conv);
        const tried = await driver.choose(question, { kind: "submit-empty" }, { where: place, shot: shot("submit-first") });
        await pause(4000);
        const stillOpen = (await driver.state()).questions.some((q) => (q.dialog ?? q.text) === (question.dialog ?? question.text));
        row.submitFirst = { clicked: tried.clicked, notClicked: tried.notClicked, submitShown: tried.submit ?? null, stillOpen, newRequests: model.count(conv) - before, nothingHappened: tried.clicked && stillOpen && model.count(conv) === before };
      }
      const before = model.count(conv);
      const clickedAt = Date.now();
      const done = await driver.choose(question, way.how, { where: place, shot: shot(way.name.replace(/\s+/g, "-")) });
      Object.assign(row, { clicked: done.clicked, notClicked: done.notClicked ?? null, selector: done.selector ?? null, picked: done.picked ?? null, submitBefore: done.submitBefore ?? null, submitAfter: done.submitAfter ?? null, cardAfter: done.cardAfter ?? null });
      if (!done.clicked) {
        rows.push(row);
        log(`${side} ${place} ${way.name}: NOT CLICKED: ${done.notClicked}`);
        // The question stays open: it is declined by click so the next way can be tried.
        await driver.choose(question, { kind: "decline" }, { where: place }).catch(() => null);
        await pause(3000);
        continue;
      }
      // Settled: the card gone (or marked answered) and the question no longer open; the agent's next request.
      let settled = false;
      let next = null;
      for (let n = 0; n < 60 && (!settled || !next); n++) {
        if (!settled) {
          const open = (await driver.state()).questions.some((q) => (q.dialog ?? q.text) === (question.dialog ?? question.text) && (q.dialog !== undefined || q.from === question.from));
          settled = !open && !(await driver.cardShown(question, place));
        }
        next ??= model.requests().find((r) => r.conv === conv && r.at >= clickedAt && r.index >= before) ?? null;
        if (!settled || !next) await pause(1000);
      }
      const delivered = next ? real(next.body).filter((m) => m.role !== "assistant").at(-1) : null;
      const received = delivered ? receivedOf(textOf(delivered.content)) : null;
      const picked = way.how.kind === "decline" ? { kind: "decline" } : { kind: "answer", words: way.words };
      Object.assign(row, {
        settled,
        received: received ? { kind: received.kind, words: received.words, raw: received.raw.slice(0, 400) } : null,
        arrivedExactly: arrivedExactly(picked, received),
        wentOn: next !== null,
        secondsToGoOn: next ? Math.round((next.at - clickedAt) / 100) / 10 : null,
      });
      rows.push(row);
      log(`${side} ${place} ${way.name}: clicked, settled ${settled}, arrived exactly ${row.arrivedExactly}, went on ${row.wentOn} (${row.secondsToGoOn} s)`);
    }
    await driver.screenshot(join(shots, "end.png"));
  } catch (error) {
    faults.push(String(error.stack ?? error));
    log(`${side} ${place}: failed: ${String(error.message).split("\n")[0]}`);
    await driver?.screenshot(join(shots, "failed.png")).catch(() => {});
  } finally {
    await driver?.close().catch(() => null);
    await model.close();
  }
  return { rows, faults };
}

const all = [];
const faults = {};
let index = 0;
for (const side of sides) {
  for (const place of side === "a" ? ["chat"] : ["chat", "panel"]) {
    const { rows, faults: f } = await probe(side, place, index++);
    all.push(...rows);
    if (f.length) faults[`${side}-${place}`] = f;
    writeFileSync(join(out, "results.json"), `${JSON.stringify({ stamp, question: QUESTION, options: OPTIONS, rows: all, faults }, null, 1)}\n`);
  }
}
const yes = (v) => (v === true ? "yes" : v === false ? "**no**" : "–");
const lines = [
  `# R6 question card, every way out, clicked (${stamp})`,
  "",
  `Question: ${QUESTION}`,
  `Options: ${OPTIONS.map((o, n) => `${n + 1}. ${o}`).join(" · ")}`,
  "",
  "| Side | Where | Way | Clicked | Card settled | Agent got exactly that | Went on | Seconds | What the agent got |",
  "| --- | --- | --- | --- | --- | --- | --- | --- | --- |",
  ...all.map((r) => `| ${r.side.toUpperCase()} | ${r.place} | ${r.way} | ${r.clicked ? "yes" : `**not clicked**: ${r.notClicked}`} | ${yes(r.settled)} | ${yes(r.arrivedExactly)} | ${yes(r.wentOn)} | ${r.secondsToGoOn ?? "–"} | ${r.received ? (r.received.kind === "declined" ? "declined" : r.received.words ? `"${r.received.words.slice(0, 50)}${r.received.words.length > 50 ? "…" : ""}"` : `unknown form: ${r.received.raw.slice(0, 60)}`) : "–"} |`),
  "",
  "Submit before anything is chosen:",
  "",
  ...all.filter((r) => r.submitFirst).map((r) => `- ${r.side.toUpperCase()} ${r.place}: clicked ${yes(r.submitFirst.clicked)}${r.submitFirst.notClicked ? ` (${r.submitFirst.notClicked})` : ""}, question still open ${yes(r.submitFirst.stillOpen)}, new requests of the agent ${r.submitFirst.newRequests}: ${r.submitFirst.nothingHappened ? "nothing happened" : "**something happened**"}`),
  "",
  `Pictures: ${out}/<side>-<where>/NN-<way>-{before,chosen,submitted}.png`,
  ...(Object.keys(faults).length ? ["", "Faults:", ...Object.entries(faults).map(([k, v]) => `- ${k}: ${v[0].split("\n")[0]}`)] : []),
];
writeFileSync(join(out, "table.md"), `${lines.join("\n")}\n`);
console.log(lines.join("\n"));
const ok = all.length > 0 && all.every((r) => r.clicked && r.settled && r.arrivedExactly && r.wentOn) && all.filter((r) => r.submitFirst).every((r) => r.submitFirst.nothingHappened) && Object.keys(faults).length === 0;
process.exitCode = ok ? 0 : 1;
