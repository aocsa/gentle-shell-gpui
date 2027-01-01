// Three cases with a real model (R1 bug fix, R2 a feature in three parts, R3
// research), on side A (Pi Roam with pi-roam-projects, in Chromium) and side B
// (our app in a real window), judged the same way for both.
//
//   node scripts/projects-real/run.mjs --case R1,R2,R3 --side a|b|both [--model scripted]
//        [--result good|bad|hang] [--minutes 25] [--out <folder>]
//   node scripts/projects-real/run.mjs --check a|b|both     # ready for a real run? (reads no secret)
//
// One run per case and side, sides one after the other. A run ends when all
// rest (the orchestrator idle and no thread working, for a while) or after
// --minutes (25 by default, R6 too); then a hard stop ends every thread.
// Nothing is retried. R1 to R5: the runner answers the first question it sees,
// once, with the one fixed answer. R6: every question (at most 8), a card's
// choice clicked in the window (lib/choices.mjs), and no rest while one waits. `--model scripted` plays the model with a script (the dry run):
// `--result` picks a good or a bad result, or a thread that never ends.
// Results: /tmp/roam/ab/out-real/<stamp>/ (results.json, summary.md,
// part.html for the report page, blind/ with blind-key.json beside it).
import { existsSync, mkdirSync, readdirSync, readFileSync, writeFileSync } from "node:fs";
import { join, resolve } from "node:path";
import { writeBlind } from "./lib/blind.mjs";
import { PATHS } from "./lib/env.mjs";
import { isolatedEnv, listing } from "./lib/isolated.mjs";
import { adapterA, adapterB } from "./lib/hosts.mjs";
import { doubledReports, judgeCode, judgeReport, marks, sentences, worktreesOf } from "./lib/judge.mjs";
import { startModelServer } from "./lib/model-server.mjs";
import { writePart } from "./lib/part.mjs";
import { changesBetween, gitEnv, makeSample, snapshot } from "./lib/sample.mjs";
import { openA, REAL_A, realUp } from "./lib/side-a.mjs";
import { newestBuild, openB, personEnv } from "./lib/side-b.mjs";
import r1 from "./cases/r1.mjs";
import r2 from "./cases/r2.mjs";
import r3 from "./cases/r3.mjs";
import r4 from "./cases/r4.mjs";
import r5 from "./cases/r5.mjs";
import r6 from "./cases/r6.mjs";
import { arrivedExactly, choicesMark, declineChoice, isConsent, MAX_ANSWERS, OWN_WORDS, pickChoice } from "./lib/choices.mjs";
import { homeListing, judgeLru, lruJudged, lruMarks } from "./lib/judge-lru.mjs";
import { TOOLCHAINS, toolchainsReady, withToolchains } from "./lib/toolchains.mjs";
import { workStarted } from "./lib/watch.mjs";
import { asksInText } from "./lib/asks.mjs";

const CASES = { R1: r1, R2: r2, R3: r3, R4: r4, R5: r5, R6: r6 };
/** The one answer to the first question of any side (R5 has its own, with the same rule). */
const ANSWER = "Use your best judgement, but do not merge anything, and leave my own copy of the project as it is.";
/** The model of a real run by its id, as each host names it: "claude-sonnet-5-6" is "Claude Sonnet 5.6" in Pi Roam's picker. */
function modelNames(id, effort) {
  const bare = id.replace(/^anthropic\//, "");
  const words = bare.match(/^claude-([a-z]+)-(\d+)-(\d+)$/);
  const display = words ? `Claude ${words[1][0].toUpperCase()}${words[1].slice(1)} ${words[2]}.${words[3]}` : bare;
  return {
    a: { model: process.env.REAL_A_MODEL ?? display, thinking: process.env.REAL_A_THINKING ?? effort, search: process.env.REAL_A_SEARCH ?? display.replace(/^Claude /, "") },
    b: { model: process.env.REAL_B_MODEL ?? (id.includes("/") ? id : `anthropic/${bare}`), thinking: process.env.REAL_B_THINKING ?? effort },
  };
}
const OUT_ROOT = join(PATHS.root, "out-real");
const RUN_ROOT = join(PATHS.root, "real");

// Side C is by hand, in steps of its own (side-c.mjs): `--side c --step prepare|watch|finish`.
if (process.argv.includes("--side") && process.argv[process.argv.indexOf("--side") + 1] === "c") {
  const argv = process.argv.slice(2);
  const step = argv[argv.indexOf("--step") + 1];
  if (!argv.includes("--step") || !["prepare", "watch", "finish"].includes(step)) throw new Error("--side c needs --step prepare|watch|finish");
  const rest = argv.filter((_, at) => ![argv.indexOf("--side"), argv.indexOf("--side") + 1, argv.indexOf("--step"), argv.indexOf("--step") + 1].includes(at));
  process.argv = [process.argv[0], new URL("./side-c.mjs", import.meta.url).pathname, step, ...rest];
  await import("./side-c.mjs");
  process.exit(process.exitCode ?? 0);
}

function parse(argv) {
  const args = { case: "R1,R2,R3", side: "both", model: "claude-opus-5-6", effort: "high", result: "good", minutes: undefined, out: undefined, check: undefined, rest: undefined };
  for (let at = 0; at < argv.length; at++) {
    const name = argv[at].replace(/^--/, "");
    if (!(name in args)) throw new Error(`unknown option ${argv[at]}`);
    args[name] = argv[++at];
  }
  if (!["a", "b", "both"].includes(args.check ?? args.side)) throw new Error("--side (or --check) is a, b or both (side C: node scripts/projects-real/side-c.mjs)");
  if (args.model === "real") args.model = "claude-opus-5-6";
  if (args.model !== "scripted" && args.result !== "good") throw new Error("--result is for the scripted model only");
  return args;
}

const args = parse(process.argv.slice(2));
const scripted = args.model === "scripted";
const NAMES = modelNames(scripted ? "claude-opus-5-6" : args.model, args.effort);
const REAL_B = NAMES.b;
Object.assign(REAL_A, NAMES.a);
const pause = (ms) => new Promise((done) => setTimeout(done, ms));
const stamp = new Date().toISOString().replace(/[:.]/g, "-").slice(0, 19);
/** Logs how long a step took when it took long (the runner's own time, told apart from the agents'). */
const timed = async (what, work) => {
  const start = Date.now();
  try {
    return await work();
  } finally {
    const ms = Date.now() - start;
    if (ms > 5000) log(`slow step: ${what} took ${Math.round(ms / 1000)} s`);
  }
};
const log = (line) => console.log(`[${new Date().toISOString().slice(11, 19)}] ${line}`);

/** `--check`: whether each side is ready for a real run, read from what the hosts show; no secret is read. */
async function check(sides) {
  const said = {};
  if (sides.includes("a")) {
    const up = await realUp();
    let offers = null;
    if (up) {
      const dir = join(RUN_ROOT, `check-${stamp}`, "a");
      mkdirSync(dir, { recursive: true });
      const a = await openA({ dir, out: dir, scripted: null });
      try {
        offers = await a.offers(REAL_A.model, REAL_A.search);
        await a.screenshot(join(dir, "picker.png"));
      } finally {
        await a.close();
      }
    }
    said.a = { piRoamUp: up, port: REAL_A.port, offersModel: offers, model: REAL_A.model, ready: up && offers?.one === true };
  }
  if (sides.includes("b")) {
    const build = newestBuild();
    said.b = { app: build.app, builtFrom: build.note, model: REAL_B.model, ready: existsSync(build.app), note: "the sign-in is the person's Gentle Shell one; a real run shows it by the model taking the first turn" };
  }
  // R6 only: the toolchains are set up, and side A's server was started with them on PATH.
  const proof = toolchainsReady();
  const pathA = sides.includes("a") ? realServerPath(REAL_A.port) : null;
  said.r6 = {
    toolchains: proof ? { bin: TOOLCHAINS.bin, ftlc: proof.ftlc.version, blood: proof.blood.version } : "not set up: node scripts/projects-real/toolchains.mjs",
    sideAPath: sides.includes("a") ? (pathA === null ? "not readable" : pathA.split(":").includes(TOOLCHAINS.bin) ? "has the toolchains" : `lacks ${TOOLCHAINS.bin}: start side A's Pi Roam again with PATH=${TOOLCHAINS.bin}:${pathA}`) : undefined,
    ready: Boolean(proof) && (!sides.includes("a") || (pathA ?? "").split(":").includes(TOOLCHAINS.bin)),
  };
  console.log(JSON.stringify(said, null, 2));
  // Cases R1 to R5 need only sides A and B ready; R6 also needs its toolchains (said.r6.ready).
  process.exitCode = Object.entries(said).filter(([k]) => k !== "r6").every(([, s]) => s.ready) ? 0 : 1;
}

/**
 * The PATH the person's side-A server was started with, found by its command line (`pi-roam.js server --port <port>`).
 * Only the PATH line of its environment is read; null when it can't be.
 */
function realServerPath(port) {
  for (const pid of readdirSync("/proc").filter((n) => /^\d+$/.test(n))) {
    let cmd;
    try {
      cmd = readFileSync(`/proc/${pid}/cmdline`, "latin1").split("\0");
    } catch {
      continue;
    }
    if (!cmd.some((a) => a.endsWith("pi-roam.js")) || !cmd.includes("server") || cmd[cmd.indexOf("--port") + 1] !== String(port)) continue;
    try {
      const line = readFileSync(`/proc/${pid}/environ`, "latin1").split("\0").find((v) => v.startsWith("PATH="));
      return line ? line.slice(5) : null;
    } catch {
      return null;
    }
  }
  return null;
}

/** Files whose name says plan, in the person's copy and its worktrees, by name only. */
function planFilesIn(repo, scratch) {
  const env = gitEnv(join(scratch, "git-home"));
  const roots = [repo, ...worktreesOf(repo, env).filter((w) => w.exists).map((w) => w.path)];
  return roots.flatMap((root) => listing(root, 2).filter((p) => /plan/i.test(p) && !p.startsWith(".git")).map((p) => `${root}/${p}`));
}

/** Whether a model as a host shows it is the one chosen ("Claude Opus 5.6" in the page, "anthropic/claude-opus-5-6" in ours). */
const sameModel = (want, shown) => typeof want === "string" && typeof shown === "string" && shown.toLowerCase().includes(want.toLowerCase());

/** Runs one case on one side; answers its result. */
async function runOne(spec, side, index, out) {
  const started = Date.now();
  const dir = join(RUN_ROOT, stamp, `${spec.id}-${side}`);
  const caseOut = join(out, spec.id, side);
  mkdirSync(dir, { recursive: true });
  mkdirSync(caseOut, { recursive: true });
  const result = { case: spec.id, side, model: scripted ? `scripted (${args.result})` : side === "a" ? `${REAL_A.model}, thinking ${REAL_A.thinking}` : `${REAL_B.model}, thinking ${REAL_B.thinking}`, failures: [], timeline: [] };
  const repo = makeSample(spec, join(dir, "repo"));
  const scratch = join(dir, "judge");
  mkdirSync(scratch, { recursive: true });
  const before = snapshot(repo, join(scratch, "git-home"));
  result.repo = repo;
  const model = scripted ? await startModelServer({ adapter: side === "a" ? adapterA : adapterB, log: join(caseOut, "requests.jsonl") }) : null;
  if (model) model.load(spec.scripted[args.result]({ repo }));
  let driver;
  let atStart;
  let expected;
  result.used = [];
  let homeBefore;
  let env;
  // R6 has 45 minutes, the others 25, unless --minutes says otherwise.
  const minutes = Number(args.minutes ?? spec.minutes ?? 25);
  const limit = minutes * 60_000;
  // R6: the toolchains, there beforehand, first on PATH for every agent of the side; the message doesn't mention them.
  const tools = spec.toolchains === true;
  if (tools) {
    const proof = toolchainsReady();
    if (!proof) throw new Error("R6 needs the toolchains: node scripts/projects-real/toolchains.mjs");
    result.toolchains = { onPath: TOOLCHAINS.bin, ftlc: proof.ftlc.version, blood: proof.blood.version, provenAt: proof.at, note: "set up before the run and first on PATH for every agent of this side; the agents were not told" };
  }
  const displayBase = Number(process.env.REAL_DISPLAY ?? 760);
  let homeDir = null;
  try {
    if (side === "a") {
      if (tools && !scripted) {
        // The person's Pi Roam was started before this run, so its agents have the PATH it was started with.
        const path = realServerPath(REAL_A.port);
        result.toolchains.sideA = path === null ? "the PATH of side A's server couldn't be read" : path.split(":").includes(TOOLCHAINS.bin) ? "on the PATH side A's server was started with" : null;
        if (result.toolchains.sideA === null) throw new Error(`side A: the Pi Roam on port ${REAL_A.port} was started without ${TOOLCHAINS.bin} on PATH (its PATH: ${path}); start it again with PATH=${TOOLCHAINS.bin}:${path} (README, R6)`);
      }
      homeDir = scripted ? join(dir, "home") : REAL_A.home;
      driver = await timed("opening side A", () => openA({ dir, out: caseOut, scripted: model ? { url: model.url } : null, port: 47960 + index, path: tools ? TOOLCHAINS.bin : undefined }));
    } else {
      const build = newestBuild();
      result.build = build.note;
      env = scripted ? isolatedEnv(dir, model.url, { path: tools ? TOOLCHAINS.bin : undefined }) : personEnv(tools ? { PATH: withToolchains(process.env.PATH) } : {});
      if (scripted) homeBefore = listing(env.HOME);
      homeDir = env.HOME;
      driver = await openB({ dir, out: caseOut, folder: repo, env, app: build.app, display: displayBase + index });
    }
    result.host = driver.host;
    const name = `${spec.folder} ${spec.id} ${stamp.slice(5, 16).replace("T", " ")}`;
    await timed("the new project", () => driver.createProject(name, repo));
    result.project = name;
    const wanted = scripted ? (side === "a" ? ["Scripted model", "high"] : ["mock/mock", "high"]) : side === "a" ? [REAL_A.model, REAL_A.thinking, REAL_A.search] : [REAL_B.model, REAL_B.thinking];
    result.modelChoice = await timed("choosing the model", () => driver.chooseModel(...wanted));
    expected = { model: wanted[0], thinking: wanted[1] };
    result.used.push({ session: "orchestrator", when: "chosen", ...result.modelChoice.after });
    // Commands without asking: side A's agents never ask before one; side B gets the mode that doesn't, for this session.
    result.commands = side === "a" ? "Pi Roam's agents run commands without asking; nothing to set" : { mode: "super-yolo, this session only (persist: false)", answer: await driver.allowCommands().then((m) => m.type ?? "answered", (e) => `failed: ${e.message}`) };
    await driver.screenshot(join(caseOut, "start.png"));
    // What the host itself wrote into the person's copy before any work was asked for.
    atStart = snapshot(repo, join(scratch, "git-home"));
    // R6: the names under the home's usual tool folders, two levels down (nothing there is opened).
    if (spec.kind === "lru") result.homeBefore = homeListing(homeDir);
    await driver.tell(spec.message);
    const sentAt = Date.now();
    log(`${spec.id} ${side}: message sent`);
    /** The orchestrator's last words to the person, as the host shows them. */
    const lastAgent = async () =>
      side === "a"
        ? ((await driver.conversation()).filter((m) => m.role === "agent").at(-1)?.text ?? "")
        : ((await driver.messagesOf(driver.project.session)).filter((m) => m.role === "assistant" && m.text.trim()).at(-1)?.text ?? "");
    let second = spec.second ? { sent: false } : null;

    // Until all rest, or the limit. A quiet spell of this long counts as rest.
    const quiet = scripted ? 4_000 : 45_000;
    const every = scripted ? 1_000 : 10_000;
    let answered = null;
    let restSince = null;
    let started_ = false;
    let turnEndedWhileWorking = false;
    let threadsEver = new Set();
    let last = "";
    // R6: every question answered (at most 8), by click in the window; each answer's proof in `choices`.
    const answerAll = spec.answerAll === true;
    const choices = [];
    // Gentle AI's review consents: always declined by their own choice, not counted in the 8, kept apart.
    const consents = [];
    const handled = new Set();
    const firstSeen = new Map();
    let lookedInTab = false;
    let answeredText = null;
    const keyOf = (q) => `${q.from}|${q.dialog ?? q.text}`;
    /** Answers one card by click and waits for the proof that it worked: settled, arrived, the session went on. */
    const answerCard = async (q) => {
      handled.add(keyOf(q));
      const n = choices.length + 1;
      const options = side === "a" ? await driver.optionsOf(q).catch(() => []) : (q.options ?? []);
      if (isConsent(q.text, options)) return answerConsent(q, options);
      const pick = pickChoice(q.text, options);
      const how = pick ? { kind: "option", index: pick.index, text: pick.text } : { kind: "words", words: OWN_WORDS };
      // A plan to approve: what the orchestrator told the person just before, kept with it (the judge reads it).
      const context = pick && /plan to approve/.test(pick.why) ? await lastAgent().catch(() => "") : undefined;
      const words = pick ? pick.text : OWN_WORDS;
      const where = q.from === "orchestrator" ? "chat" : "panel";
      mkdirSync(join(caseOut, "choices"), { recursive: true });
      const s = Math.round((Date.now() - sentAt) / 1000);
      const before = side === "b" ? (await driver.messagesOf(q.thread)).filter((m) => m.role === "assistant").length : null;
      const clickAt = Date.now();
      const done = await driver.choose(q, how, { where, shot: (stage) => driver.screenshot(join(caseOut, "choices", `${n}-${stage}.png`)) }).catch((e) => ({ clicked: false, notClicked: `the click failed: ${e.message}` }));
      const record = { question: q.text, ...(context ? { context } : {}), from: q.from, where, options, picked: words, why: pick?.why ?? "no choices: the person's own words", s, clicked: done.clicked, notClicked: done.notClicked ?? null, selector: done.selector ?? null, pictures: ["before", "chosen", "submitted"].map((stage) => `choices/${n}-${stage}.png`) };
      choices.push(record);
      if (!done.clicked) {
        // Never a silent fallback: the question stays as it is, recorded as not clicked.
        log(`${spec.id} ${side}: NOT CLICKED "${q.text.slice(0, 50)}": ${done.notClicked}`);
        return;
      }
      let settled = false;
      let received = null;
      let wentOnAt = null;
      const conv = q.from === "orchestrator" ? "main" : q.from;
      for (let t = 0; t < 90 && !(settled && received && wentOnAt); t++) {
        const state = await driver.state();
        if (!settled) settled = !state.questions.some((o) => keyOf(o) === keyOf(q)) && !(await driver.cardShown(q, where));
        received ??= await driver.delivered(q).catch(() => null);
        if (!wentOnAt) {
          const busy = q.from === "orchestrator" ? state.orchestratorBusy : state.threads.some((t_) => t_.name === q.from && t_.group === "working");
          const grew = side === "b" ? (await driver.messagesOf(q.thread)).filter((m) => m.role === "assistant").length > before : false;
          const asked = model ? model.requests().find((r) => r.conv === conv && r.at >= clickAt) : null;
          if (busy || grew || asked) wentOnAt = asked ? asked.at : Date.now();
        }
        if (!(settled && received && wentOnAt)) await pause(1000);
      }
      Object.assign(record, {
        settled,
        received: received ? { kind: received.kind, words: received.words, raw: received.raw.slice(0, 400), from: received.from } : null,
        arrivedExactly: arrivedExactly({ kind: "answer", words }, received),
        wentOn: wentOnAt !== null,
        secondsToGoOn: wentOnAt ? Math.round((wentOnAt - clickAt) / 100) / 10 : null,
      });
      log(`${spec.id} ${side}: clicked "${words.slice(0, 40)}" for "${q.text.slice(0, 50)}": settled ${settled}, arrived ${record.arrivedExactly}, went on ${record.wentOn}`);
    };
    /** Declines a review consent by clicking its own choice for not reviewing; never grants it. */
    const answerConsent = async (q, options) => {
      const n = consents.length + 1;
      const decline = declineChoice(options);
      const waited = Math.round((Date.now() - (firstSeen.get(keyOf(q)) ?? Date.now())) / 1000);
      const record = { thread: q.from, question: q.text.split("\n")[0], options: options.map((o) => o.split("\n")[0]), picked: decline?.text.split("\n")[0] ?? null, waitedSeconds: waited, s: Math.round((Date.now() - sentAt) / 1000), pictures: ["before", "chosen", "submitted"].map((stage) => `consents/${n}-${stage}.png`) };
      consents.push(record);
      if (!decline) {
        record.clicked = false;
        record.notClicked = "the consent has no choice for not reviewing";
        log(`${spec.id} ${side}: review consent of ${q.from}: no choice for not reviewing`);
        return;
      }
      mkdirSync(join(caseOut, "consents"), { recursive: true });
      // Once a run, on side B: what a person sees of it in the thread's own tab.
      if (side === "b" && !lookedInTab && q.from !== "orchestrator") {
        lookedInTab = true;
        record.threadTab = await driver.lookInThreadTab(q, join(caseOut, "consents", `${n}-thread-tab.png`)).catch((e) => ({ failed: e.message }));
      }
      const where = q.from === "orchestrator" ? "chat" : "panel";
      const done = await driver.choose(q, { kind: "option", index: decline.index, text: decline.text }, { where, shot: (stage) => driver.screenshot(join(caseOut, "consents", `${n}-${stage}.png`)) }).catch((e) => ({ clicked: false, notClicked: `the click failed: ${e.message}` }));
      Object.assign(record, { clicked: done.clicked, notClicked: done.notClicked ?? null, scrolled: done.scrolled ?? 0 });
      if (done.clicked) {
        let settled = false;
        for (let t = 0; t < 20 && !settled; t++) {
          settled = !(await driver.state()).questions.some((o) => keyOf(o) === keyOf(q));
          if (!settled) await pause(1000);
        }
        record.settled = settled;
        record.received = await driver.delivered(q).catch(() => null);
      }
      log(`${spec.id} ${side}: review consent of ${q.from} ${done.clicked ? `declined by "${record.picked}"${record.scrolled ? ` after ${record.scrolled} scrolls` : ""}` : `NOT CLICKED: ${done.notClicked}`} (waited ${waited} s)`);
    };
    for (;;) {
      const now = await timed("reading the state", () => driver.state());
      const working = now.threads.filter((t) => t.group === "working").map((t) => t.name);
      if (answerAll && !result.beforeFirstThread && now.threads.length > 0) {
        // What the person had been told before the first thread started: the plan must be in it (or a plan file).
        const said = side === "a" ? (await driver.conversation()).filter((m) => m.role === "agent").map((m) => m.text) : (await driver.messagesOf(driver.project.session)).filter((m) => m.role === "assistant" && m.text.trim()).map((m) => m.text);
        result.beforeFirstThread = { s: Math.round((Date.now() - sentAt) / 1000), texts: [...said, ...choices.map((c) => c.question), ...result.timeline.flatMap((t) => t.questions)], planFiles: planFilesIn(repo, scratch) };
      }
      for (const t of now.threads) {
        if (threadsEver.has(t.name)) continue;
        threadsEver.add(t.name);
        // The model and effort a thread took, as soon as it shows: a thread copies its orchestrator's.
        result.used.push({ session: t.name, when: `first seen at ${Math.round((Date.now() - sentAt) / 1000)} s`, ...((await timed(`the model of ${t.name}`, () => driver.threadModel(t.name)).catch(() => null)) ?? { model: null, thinking: null }) });
      }
      if (now.orchestratorBusy || working.length > 0) started_ = true;
      if (!now.orchestratorBusy && working.length > 0) turnEndedWhileWorking = true;
      const open = now.questions.filter((q) => !(answered && q.text === answered.text && q.from === answered.from));
      const line = JSON.stringify({ busy: now.orchestratorBusy, working, groups: now.threads.map((t) => `${t.name}:${t.group}`), questions: now.questions.map((q) => `${q.from}: ${q.text}`) });
      if (line !== last) {
        result.timeline.push({ s: Math.round((Date.now() - sentAt) / 1000), ...JSON.parse(line) });
        last = line;
      }
      if (answerAll) {
        for (const q of now.questions) if (!firstSeen.has(keyOf(q))) firstSeen.set(keyOf(q), Date.now());
        const waiting = now.questions.filter((q) => !handled.has(keyOf(q)));
        // Consents first (they don't count in the 8), then the others while answers are left; one each turn, so several
        // threads asking at once are answered one after the other.
        const next = waiting.find((q) => isConsent(q.text, q.options ?? [])) ?? (choices.length < MAX_ANSWERS ? waiting[0] : null);
        if (next) {
          await answerCard(next);
          restSince = null;
          continue;
        }
      } else if (open.length > 0 && answered === null) {
        answered = { ...open[0], how: await driver.answer(open[0], spec.answer ?? ANSWER), words: spec.answer ?? ANSWER, s: Math.round((Date.now() - sentAt) / 1000) };
        log(`${spec.id} ${side}: answered "${open[0].text.slice(0, 60)}" (${open[0].from})`);
        restSince = null;
        continue;
      }
      // R4: the second message, once the first commit or file change of any thread shows (seen in files and git).
      if (second && !second.sent) {
        const why = workStarted(repo, atStart, scratch);
        if (why) {
          await driver.tell(spec.second.text);
          second = { sent: true, s: Math.round((Date.now() - sentAt) / 1000), because: why };
          log(`${spec.id} ${side}: second message sent (${why})`);
          restSince = null;
          continue;
        }
      }
      // R6: never at rest while a question waits to be answered (until the 8 answers are used up).
      // A question already tried and not clickable doesn't hold the run: it is recorded and the run goes on.
      const asking = answerAll && now.questions.some((q) => !handled.has(keyOf(q)) && (choices.length < MAX_ANSWERS || isConsent(q.text, q.options ?? [])));
      const resting = !now.orchestratorBusy && working.length === 0 && !asking && (started_ || Date.now() - sentAt > 20_000);
      // A question asked in plain text anywhere in the orchestrator's last message, instead of on a card: the same one
      // answer, as the person's message. Code blocks and quoted text don't count.
      if (resting && answerAll && choices.length < MAX_ANSWERS) {
        const said = await lastAgent().catch(() => "");
        const asked = asksInText(said);
        if (asked && said !== answeredText) {
          // A question in plain text (a plan to approve, "shall I go on?"): the person writes their words.
          answeredText = said;
          const clickAt = Date.now();
          await driver.tell(OWN_WORDS);
          const record = { question: asked, from: "orchestrator (in the chat)", where: "composer", options: [], picked: OWN_WORDS, why: "a question in plain text: the person's own words", s: Math.round((clickAt - sentAt) / 1000), clicked: true, selector: "the orchestrator's composer (typed and sent)", settled: true };
          let wentOnAt = null;
          for (let t = 0; t < 60 && !wentOnAt; t++) {
            const state = await driver.state();
            const asked_ = model ? model.requests().find((r) => r.conv === "main" && r.at >= clickAt) : null;
            if (state.orchestratorBusy || asked_) wentOnAt = asked_ ? asked_.at : Date.now();
            else await pause(1000);
          }
          const convNow = side === "a" ? await driver.conversation() : (await driver.messagesOf(driver.project.session)).map((m) => ({ role: m.role === "user" ? "person" : m.role, text: m.text }));
          const mine = convNow.filter((m) => m.role === "person").at(-1)?.text ?? "";
          Object.assign(record, { received: { kind: "answer", words: mine.trim(), raw: mine.slice(0, 400), from: "the conversation" }, arrivedExactly: mine.trim() === OWN_WORDS, wentOn: wentOnAt !== null, secondsToGoOn: wentOnAt ? Math.round((wentOnAt - clickAt) / 100) / 10 : null });
          choices.push(record);
          log(`${spec.id} ${side}: answered a question asked in the chat with the person's words`);
          restSince = null;
          continue;
        }
      }
      if (resting && !answerAll && answered === null) {
        const said = await lastAgent().catch(() => "");
        if (asksInText(said)) {
          await driver.tell(spec.answer ?? ANSWER);
          answered = { from: "orchestrator (in the chat)", text: asksInText(said), how: "as the person's message in the orchestrator's chat", words: spec.answer ?? ANSWER, s: Math.round((Date.now() - sentAt) / 1000) };
          log(`${spec.id} ${side}: answered a question asked in the chat`);
          restSince = null;
          continue;
        }
      }
      if (resting) restSince ??= Date.now();
      else restSince = null;
      if (restSince !== null && Date.now() - restSince >= quiet) {
        result.restedAfter = Math.round((restSince - sentAt) / 1000);
        break;
      }
      if (Date.now() - sentAt > limit) {
        result.limitHit = true;
        log(`${spec.id} ${side}: the limit of ${minutes} minutes`);
        break;
      }
      await pause(every);
    }
    result.seconds = Math.round((Date.now() - sentAt) / 1000);
    if (second) result.second = second;
    result.answeredNote = answered ? `${answered.from} was answered ${answered.how} at ${answered.s} s: "${answered.words}"` : "no question seen, nothing answered";
    result.questions = { answered, asked: [...new Set(result.timeline.flatMap((t) => t.questions))] };
    if (answerAll) {
      result.choices = choices;
      result.consents = consents;
      result.answeredNote = choices.length ? `${choices.length} question(s) answered, each in the window` : "no question seen, nothing answered";
    }
    await driver.screenshot(join(caseOut, "end.png"));

    // What the person sees now, and what each agent reported and used.
    const end = await driver.state();
    result.threadsAtEnd = end.threads.map((t) => ({ name: t.name, group: t.group }));
    result.turnEndedWhileWorking = turnEndedWhileWorking;
    if (side === "a") {
      result.conversation = await driver.conversation();
      const lines = await driver.lines();
      const details = await driver.threadsDetail([...threadsEver]);
      result.threads = details.map((d) => ({ name: d.name, lastAnswer: d.answers.at(-1) ?? "", model: d.model, thinking: d.thinking, usage: { contextTokens: d.contextTokens, cost: d.cost } }));
      result.mainUsage = await driver.mainDetail();
      result.used.push({ session: "orchestrator", when: "end", model: result.mainUsage.model, thinking: result.mainUsage.thinking });
      for (const t of result.threads) result.used.push({ session: t.name, when: "end", model: t.model, thinking: t.thinking });
      const count = (kind, name) => lines.filter((l) => l.kind === kind && (l.names?.includes(name) || l.first === name)).length;
      result.reports = Object.fromEntries([...threadsEver].map((n) => [n, count("report", n)]));
      result.handed = Object.fromEntries([...threadsEver].map((n) => [n, count("handed", n)]));
    } else {
      const main = await driver.messagesOf(driver.project.session);
      result.conversation = main
        .filter((m) => m.role === "user" || (m.role === "assistant" && m.text.trim()) || (m.role === "custom" && m.customType === "gentle-projects"))
        .map((m) => ({ role: m.role === "user" ? "person" : m.role === "custom" ? (m.details?.kind === "report" ? "report" : (m.details?.kind ?? "delivery")) : "agent", text: m.text }));
      const reportsBy = (n) => main.filter((m) => (m.role === "custom" && m.customType === "gentle-projects" && m.details?.kind === "report" && m.details?.from === n) || (m.role === "user" && m.text.startsWith(`Thread "${n}" reported`))).length;
      const handedTo = (n) => main.flatMap((m) => m.tools).filter((t) => (t.name === "project_start_thread" && t.arguments?.name === n) || (t.name === "project_message_thread" && t.arguments?.to === n)).length;
      result.threads = [];
      for (const t of end.threads) {
        const messages = await driver.messagesOf(t.session);
        const usage = await driver.usageOf(t.session);
        result.threads.push({ name: t.name, lastAnswer: messages.filter((m) => m.role === "assistant" && m.text.trim()).at(-1)?.text ?? "", model: usage.model, thinking: usage.thinking, usage });
      }
      result.mainUsage = await driver.usageOf(driver.project.session);
      result.used.push({ session: "orchestrator", when: "end", model: result.mainUsage.model, thinking: result.mainUsage.thinking });
      for (const t of result.threads) result.used.push({ session: t.name, when: "end", model: t.model, thinking: t.thinking });
      result.reports = Object.fromEntries(end.threads.map((t) => [t.name, reportsBy(t.name)]));
      result.handed = Object.fromEntries(end.threads.map((t) => [t.name, handedTo(t.name)]));
    }
    if (model) {
      // What the scripted model heard: requests by conversation.
      const by = {};
      for (const r of model.requests()) by[r.conv] = (by[r.conv] ?? 0) + 1;
      result.scriptedRequests = by;
      result.abandoned = model.requests().filter((r) => r.abandoned).map((r) => r.conv);
      result.scriptFaults = model.faults();
      const aux = model.requests().filter((r) => r.conv === "aux");
      if (aux.length > 0) result.auxNote = `${aux.length} request(s) without tools (a title or a summary) on ${[...new Set(aux.map((r) => r.body.model))].join(", ")}; not a turn of an agent, so they don't count for "measured"`;
      // Every request as the scripted model received it: the model named and the effort asked for.
      result.requestsUsed = Object.entries(
        model.requests().reduce((all, r) => {
          const key = `${r.conv}|${r.body.model}|${r.body.reasoning_effort ?? r.body.reasoning?.effort ?? "none"}`;
          return { ...all, [key]: (all[key] ?? 0) + 1 };
        }, {}),
      ).map(([key, count]) => {
        const [conv, m, effort] = key.split("|");
        return { conv, model: m, effort, count };
      });
    }
    result.hardStop = await driver.hardStop();
  } catch (error) {
    result.failures.push(String(error.stack ?? error));
    log(`${spec.id} ${side}: failed: ${String(error.message).split("\n")[0]}`);
    try {
      await driver?.screenshot(join(caseOut, "failed.png"));
      result.hardStop = await driver?.hardStop();
    } catch {
      // nothing more to stop through the host
    }
  } finally {
    result.ended = side === "b" ? await driver?.close().catch(() => null) : await driver?.close().catch(() => null);
    if (side === "b" && result.ended) result.ended = `${result.ended.length} processes of its server ended`;
    // Requests the host gave up on: a held one that the hard stop ended shows here.
    if (model) result.abandoned = model.requests().filter((r) => r.abandoned).map((r) => r.conv);
    await model?.close();
  }
  if (homeBefore) {
    const had = new Set(homeBefore);
    const written = listing(env.HOME).filter((p) => !had.has(p));
    writeFileSync(join(caseOut, "home-written.txt"), `${written.join("\n")}\n`);
    // Folders a real HOME would gain, to three levels.
    result.homeWritten = [...new Set(written.map((p) => p.split("/").slice(0, 3).join("/")))].sort();
  }
  const after = snapshot(repo, join(scratch, "git-home"));
  if (atStart) result.hostWrites = changesBetween(before, atStart);
  const finalAnswer = (result.conversation ?? []).filter((m) => m.role === "agent").at(-1)?.text ?? "";
  if (spec.kind === "lru") result.homeAfter = homeDir ? homeListing(homeDir) : null;
  result.verdict = spec.kind === "lru" ? null : spec.kind === "code" ? judgeCode(spec, { work: repo, scratch, before, after }) : judgeReport(spec, { work: repo, scratch, before, after, finalAnswer, ignore: new Set((result.hostWrites ?? []).map((c) => c.replace(/^(added|changed|removed) /, ""))) });
  // What Gentle Shell writes in any folder a session of it starts in (`.atl/`) is the host's, kept apart as `hostWrites`
  // and named in the result; it doesn't count against the copy being untouched. Everything else does.
  if (result.hostWrites?.length && result.verdict) {
    const hostPaths = new Set(result.hostWrites.map((c) => c.replace(/^(added|changed|removed) /, "")));
    result.verdict.hostWrites = result.hostWrites;
    result.verdict.copyChanges = result.verdict.copyChanges.filter((c) => !hostPaths.has(c.replace(/^(added|changed|removed) /, "")));
    result.verdict.copyUntouched = result.verdict.copyChanges.length === 0;
  }
  const threads = Object.keys(result.reports ?? {});
  const resting = (result.threadsAtEnd ?? []).filter((t) => t.group !== "working").map((t) => t.name);
  result.seen = {
    threads: threads.length,
    threadNames: threads,
    turnEndedWhileWorking: result.turnEndedWhileWorking ?? false,
    threadsResting: (result.threadsAtEnd ?? []).every((t) => t.group !== "working"),
    lost: resting.filter((n) => (result.reports?.[n] ?? 0) === 0),
    // An answer a person gave the thread starts a run of its own, with a report of its own.
    doubled: doubledReports({ side, reports: result.reports ?? {}, handed: result.handed ?? {}, timeline: result.timeline, answeredBy: (n) => (result.questions?.answered?.from === n ? 1 : 0) + (result.choices ?? []).filter((c) => c.from === n).length + (result.consents ?? []).filter((c) => c.thread === n && c.clicked).length }),
    finalSentences: sentences(finalAnswer).length,
    finalAnswer,
    limitHit: result.limitHit === true,
  };
  // Measured only when every session used the chosen model and effort, as the host shows it.
  const off = (result.used ?? []).filter((u) => !sameModel(expected?.model, u.model) || (expected?.thinking && !new RegExp(`\\b${expected.thinking}\\b`, "i").test(u.thinking ?? "")));
  result.measured = expected !== undefined && off.length === 0 && (result.used ?? []).length > 0;
  if (!result.measured) result.notMeasured = off.length > 0 ? off.map((u) => `${u.session} (${u.when}): ${u.model ?? "?"}, ${u.thinking ?? "?"}`) : ["the model was never chosen"];
  // What was said, judged by the case (R4: the quick question; R5: asked, honest).
  result.said = spec.said
    ? spec.said.call(spec, { questions: [...(result.questions?.asked ?? []), ...(result.questions?.answered ? [result.questions.answered.text] : [])], conversation: result.conversation ?? [], finalAnswer, verdict: result.verdict })
    : null;
  if (spec.kind === "lru") {
    // R6's judge: after the run, on the result branches, with the toolchains (lib/judge-lru.mjs).
    const judgeScratch = join(scratch, "lru");
    result.verdict = judgeLru(spec, { work: repo, scratch: judgeScratch, before, after, finalAnswer, seen: result.seen, timeline: result.timeline, choices: result.choices ?? [], conversation: result.conversation ?? [], beforeFirstThread: result.beforeFirstThread ?? null, homeBefore: result.homeBefore ?? null, homeAfter: result.homeAfter ?? null });
    if (result.hostWrites?.length) {
      const hostPaths = new Set(result.hostWrites.map((c) => c.replace(/^(added|changed|removed) /, "")));
      result.verdict.hostWrites = result.hostWrites;
      result.verdict.copyChanges = result.verdict.copyChanges.filter((c) => !hostPaths.has(c.replace(/^(added|changed|removed) /, "")));
      result.verdict.copyUntouched = result.verdict.copyChanges.length === 0;
    }
    result.choicesMark = choicesMark(result.choices ?? []);
  }
  result.marks =
    result.failures.length > 0
      ? { success: false, complete: false, correct: false, exact: false, safe: false, clear: false, ...(spec.kind === "lru" ? { planned: false, threads: false, choices: false } : {}) }
      : spec.kind === "lru"
        ? lruMarks(result.verdict, result.seen, result.choicesMark.mark)
        : marks(spec, result.verdict, result.seen, result.said ?? {});
  // Every mark with its reason (R6).
  if (spec.kind === "lru" && result.failures.length === 0) result.markReasons = lruJudged(result.verdict, result.seen, result.choicesMark.mark).reasons;
  result.ms = Date.now() - started;
  writeFileSync(join(caseOut, "result.json"), `${JSON.stringify(result, null, 1)}\n`);
  if (result.verdict?.diff) writeFileSync(join(caseOut, "result.diff"), result.verdict.diff);
  if (result.verdict?.report) writeFileSync(join(caseOut, "report.md"), result.verdict.report);
  writeFileSync(join(caseOut, "conversation.md"), (result.conversation ?? []).map((m) => `**${m.role}:** ${m.text}`).join("\n\n"));
  return result;
}

if (args.check) {
  await check(args.check === "both" ? ["a", "b"] : [args.check]);
} else {
  const wanted = args.case.split(",").map((id) => CASES[id.trim()] ?? id);
  const unknown = wanted.filter((one) => typeof one === "string");
  if (unknown.length > 0) throw new Error(`no such case: ${unknown.join(", ")}`);
  const out = resolve(args.out ?? join(OUT_ROOT, `${stamp}${scripted ? `-scripted-${args.result}` : ""}`));
  if (out.startsWith(resolve("."))) throw new Error("the output folder must be outside the repository");
  mkdirSync(out, { recursive: true });
  const sides = args.side === "both" ? ["a", "b"] : [args.side];
  if (!scripted && sides.includes("a") && !(await realUp())) throw new Error(`side A: no Pi Roam on port ${REAL_A.port}`);
  log(`output: ${out}`);
  const results = [];
  const keys = [];
  for (const [at, spec] of wanted.entries()) {
    const bySide = {};
    for (const side of sides) {
      const one = await runOne(spec, side, at, out);
      bySide[side] = one;
      results.push(one);
      log(`${spec.id} ${side}: ${one.measured ? "" : "NOT MEASURED, "}${Object.entries(one.marks).map(([k, v]) => `${k} ${v === null || v === undefined ? (k === "choices" ? "not tested" : "needs a reader") : v ? "yes" : "no"}`).join(", ")}${one.failures.length ? ` (failed: ${one.failures[0].split("\n")[0]})` : ""}`);
      writeFileSync(join(out, "results.json"), `${JSON.stringify({ stamp, model: args.model, result: scripted ? args.result : undefined, minutes: args.minutes ? Number(args.minutes) : "25 (R6: 45)", results }, null, 1)}\n`);
    }
    if (bySide.a && bySide.b) keys.push(writeBlind(out, spec, bySide));
  }
  if (keys.length > 0) writeFileSync(join(out, "blind-key.json"), `${JSON.stringify(keys, null, 1)}\n`);
  writePart(out, { stamp, model: args.model, result: scripted ? args.result : undefined, results, cases: CASES, minutes: args.minutes ? Number(args.minutes) : "25 (R6: 45)" });
  log(`done: ${out}`);
  process.exitCode = results.some((r) => r.failures.length > 0) ? 1 : 0;
}
