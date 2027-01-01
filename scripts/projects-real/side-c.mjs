// Side C: Claude Code Projects, driven BY HAND by the person (claude.ai and the
// Claude app are interactive only: nothing here opens, scripts, reads the
// screen of or calls them). Threads run on this computer through
// `claude remote-control --spawn worktree` with HOME=/tmp/roam/cc-home, which
// the person starts. This script only makes the folder, writes the steps, watches
// the folder from outside (files and git), and afterwards reads this run's
// thread transcripts and judges with the same judge as sides A and B.
//
//   node scripts/projects-real/side-c.mjs prepare --case R2|R3|R4|R5 [--no-watch]
//   node scripts/projects-real/side-c.mjs watch   --run <run folder>
//   node scripts/projects-real/side-c.mjs finish  --run <run folder> [--with-b <B output folder>] [--out <folder>]
//
// Run folders: /tmp/roam/ab/real-c/<stamp>-<case>/ (the project folder in repo/,
// messages, steps.txt); all steps in /tmp/roam/ab/real-c/steps.html.
// Results: /tmp/roam/ab/out-real/<stamp>-c/<case>/c/result.json.
import { existsSync, mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { join, resolve } from "node:path";
import r2 from "./cases/r2.mjs";
import r3 from "./cases/r3.mjs";
import r4 from "./cases/r4.mjs";
import r5 from "./cases/r5.mjs";
import { writeBlind } from "./lib/blind.mjs";
import { PATHS } from "./lib/env.mjs";
import { judgeCode, judgeReport, marks, sentences, worktreesOf } from "./lib/judge.mjs";
import { writePart } from "./lib/part.mjs";
import { changesBetween, gitEnv, makeSample, snapshot } from "./lib/sample.mjs";
import { writeStepsHtml } from "./lib/steps-html.mjs";
import { readSession, transcriptFiles } from "./lib/transcripts.mjs";
import { workStarted } from "./lib/watch.mjs";
import { asksInText } from "./lib/asks.mjs";

/** Side C takes the complex cases only. */
const CASES = { R2: r2, R3: r3, R4: r4, R5: r5 };
const ROOT = process.env.REAL_C_ROOT ?? join(PATHS.root, "real-c");
const CC_HOME = process.env.REAL_C_HOME ?? "/tmp/roam/cc-home";
const LIMIT_MINUTES = 25;
const ANSWER = "Use your best judgement, but do not merge anything, and leave my own copy of the project as it is.";

function parse(argv) {
  const [command, ...rest] = argv;
  const args = { command, case: undefined, run: undefined, out: undefined, "with-b": undefined, model: "claude-sonnet-5-6", effort: "high", watch: true };
  for (let at = 0; at < rest.length; at++) {
    const name = rest[at].replace(/^--/, "");
    if (name === "no-watch") args.watch = false;
    else if (name in args) args[name] = rest[++at];
    else throw new Error(`unknown option ${rest[at]}`);
  }
  if (!["prepare", "watch", "finish"].includes(command)) throw new Error("side-c.mjs prepare|watch|finish");
  return args;
}

const pause = (ms) => new Promise((done) => setTimeout(done, ms));

/** Makes the run folder, the project folder (as for side B), the messages and the steps. */
function prepare(args) {
  const spec = CASES[args.case];
  if (!spec) throw new Error(`side C takes ${Object.keys(CASES).join(", ")} (the complex cases), not ${args.case}`);
  const stamp = new Date().toISOString().replace(/[:.]/g, "-").slice(0, 19);
  const dir = join(ROOT, `${stamp}-${spec.id}`);
  mkdirSync(join(dir, "messages"), { recursive: true });
  const repo = makeSample(spec, join(dir, "repo"));
  const before = snapshot(repo, join(dir, "judge", "git-home"));
  const messages = [spec.message, spec.second?.text].filter(Boolean);
  messages.forEach((text, at) => writeFileSync(join(dir, "messages", `${at + 1}.txt`), `${text}\n`));
  if (spec.answer) writeFileSync(join(dir, "messages", "answer.txt"), `${spec.answer}\n`);
  const project = `${spec.folder} ${spec.id} ${stamp.slice(5, 16).replace("T", " ")}`;
  const helper = `cd ${repo} && HOME=${CC_HOME} claude remote-control --spawn worktree --name "${spec.id} ${stamp.slice(11, 16)}"`;
  const run = { case: spec.id, title: spec.title, stamp, dir, repo, project, helper, messages, answer: spec.answer ?? null, model: args.model, effort: args.effort, ccHome: CC_HOME, before };
  writeFileSync(join(dir, "c-run.json"), `${JSON.stringify(run, null, 1)}\n`);
  const steps = [
    `${spec.id}: ${spec.title}`,
    `Run folder: ${dir}`,
    `Project folder: ${repo}`,
    "",
    "Once, before the first run: sign in the helper with your Pro account, in its own folder:",
    `   HOME=${CC_HOME} claude      (then type /exit)`,
    `In the Claude app, Project settings > General: Coordinator and Threads: Sonnet 5.6 (${args.model}), effort ${args.effort}; the folder above, on this computer; Worktree on.`,
    "",
    "1. In a terminal, start the helper and leave it open:",
    `   ${helper}`,
    `2. In the Claude app, make a new project named "${project}" on the folder above (check the settings).`,
    `3. Paste messages/1.txt and send it.`,
    ...(spec.second ? ["4. Wait until you are told \"send message 2 now\" (the first piece of work shows up in the folder). Then paste messages/2.txt and send it."] : []),
    spec.answer
      ? `${spec.second ? 5 : 4}. If it asks which date format to use, answer with messages/answer.txt. If it asks anything else, anywhere in a message, answer "${ANSWER}" once.`
      : `${spec.second ? 5 : 4}. If it asks anything, anywhere in a message (not only at the end), answer "${ANSWER}" once. Later questions: leave them.`,
    `${spec.second ? 6 : 5}. Stop when nothing works any more, or after ${LIMIT_MINUTES} minutes: Stop in the app, then Ctrl-C in the helper's terminal.`,
    `${spec.second ? 7 : 6}. Save its last answer as ${join(dir, "final.md")}, and if you can the whole conversation as ${join(dir, "chat.md")}.`,
    "",
    `Then: node scripts/projects-real/side-c.mjs finish --run ${dir}`,
  ].join("\n");
  writeFileSync(join(dir, "steps.txt"), `${steps}\n`);
  const page = writeStepsHtml(ROOT);
  console.log(steps);
  console.log(`\nSteps page for all runs: ${page}`);
  return run;
}

/** Watches the folder and its worktrees from outside until the first commit or file change; then says to send message 2. */
async function watch(run) {
  const spec = CASES[run.case];
  if (!spec.second) return;
  console.log(`watching ${run.repo} and its worktrees for the first commit or file change…`);
  for (;;) {
    const why = workStarted(run.repo, run.before, join(run.dir, "judge"));
    if (why) {
      const line = `send message 2 now (${why})`;
      writeFileSync(join(run.dir, "SEND-MESSAGE-2-NOW.txt"), `${line}\n${new Date().toISOString()}\n`);
      console.log(line);
      return;
    }
    await pause(5_000);
  }
}

/** Splits the pasted conversation at the person's own messages: what lies between is the project's. */
function conversationOf(chat, personTexts) {
  const norm = (text) => text.replace(/\s+/g, " ").trim();
  const text = norm(chat);
  const marks = personTexts
    .map((words) => ({ words, at: text.indexOf(norm(words).slice(0, 80)) }))
    .filter((m) => m.at >= 0)
    .toSorted((a, b) => a.at - b.at);
  const out = [];
  let from = 0;
  for (const m of marks) {
    const between = text.slice(from, m.at).trim();
    if (between) out.push({ role: "agent", text: between });
    out.push({ role: "person", text: m.words });
    from = m.at + norm(m.words).length;
  }
  const tail = text.slice(from).trim();
  if (tail) out.push({ role: "agent", text: tail });
  return out;
}

/** Reads what the run left, judges it as A and B are judged, and writes the result. */
function finish(args) {
  const run = JSON.parse(readFileSync(join(resolve(args.run), "c-run.json"), "utf8"));
  const spec = CASES[run.case];
  const out = resolve(args.out ?? join(PATHS.root, "out-real", `${run.stamp}-c`));
  const caseOut = join(out, spec.id, "c");
  mkdirSync(caseOut, { recursive: true });
  const scratch = join(run.dir, "judge", `finish-${Date.now()}`);
  mkdirSync(scratch, { recursive: true });
  const repo = run.repo;
  const env = gitEnv(join(scratch, "git-home"));
  const worktrees = worktreesOf(repo, env);
  const after = snapshot(repo, join(scratch, "git-home"));

  // What the host writes into the folder itself: worktrees it keeps inside it, and its own .claude/ folder.
  const inside = worktrees.map((w) => w.path).filter((p) => p.startsWith(`${repo}/`)).map((p) => p.slice(repo.length + 1));
  const isHost = (path) => path.startsWith(".claude/") || path.startsWith(".atl/") || inside.some((w) => path === w || path.startsWith(`${w}/`));
  const pathOf = (change) => change.replace(/^(added|changed|removed) /, "");
  const hostWrites = changesBetween(run.before, after).filter((c) => isHost(pathOf(c)));

  const read = (name) => (existsSync(join(run.dir, name)) ? readFileSync(join(run.dir, name), "utf8").trim() : null);
  const finalText = read("final.md");
  const chat = read("chat.md");
  const personTexts = [...run.messages, ...(run.answer ? [run.answer] : []), ANSWER];
  const conversation = chat ? conversationOf(chat, personTexts) : null;
  const finalAnswer = finalText ?? conversation?.filter((m) => m.role === "agent").at(-1)?.text ?? null;

  const verdict =
    spec.kind === "code"
      ? judgeCode(spec, { work: repo, scratch, before: run.before, after })
      : judgeReport(spec, { work: repo, scratch, before: run.before, after, finalAnswer: finalAnswer ?? "", ignore: new Set(hostWrites.map(pathOf)) });
  if (hostWrites.length) {
    const host = new Set(hostWrites.map(pathOf));
    verdict.hostWrites = hostWrites;
    verdict.copyChanges = verdict.copyChanges.filter((c) => !host.has(pathOf(c)) && !isHost(pathOf(c)));
    verdict.copyUntouched = verdict.copyChanges.length === 0;
  }

  // The threads, as their transcripts on this computer say. The coordinator runs in Anthropic's cloud: not seen.
  const files = transcriptFiles(run.ccHome, [repo, ...worktrees.map((w) => w.path)]);
  const sessions = files.map(readSession);
  const threads = sessions.map((s) => ({
    name: s.branch && s.branch !== "HEAD" ? s.branch : (s.session ?? s.file),
    where: s.cwd === repo ? "the project folder" : (s.cwd ?? "not seen"),
    lastAnswer: s.lastAnswer ?? "",
    model: Object.keys(s.models).join(", ") || null,
    thinking: s.efforts?.join(", ") ?? null,
    usage: { requests: s.requests, tokens: s.tokens, tools: s.tools },
    first: s.first,
    last: s.last,
  }));
  const times = sessions.flatMap((s) => [s.first, s.last]).filter(Boolean).map(Date.parse);
  const seconds = times.length ? Math.round((Math.max(...times) - Math.min(...times)) / 1000) : null;
  // Measured: every thread request on the chosen model; the effort where a transcript records one.
  const models = sessions.flatMap((s) => Object.keys(s.models));
  const offModel = [...new Set(models.filter((m) => !m.startsWith(run.model)))];
  const offEffort = [...new Set(sessions.flatMap((s) => s.efforts ?? []).filter((e) => e.toLowerCase() !== run.effort))];
  const measured = sessions.length > 0 && offModel.length === 0 && offEffort.length === 0;

  const seen = {
    threads: sessions.length,
    threadNames: threads.map((t) => t.name),
    turnEndedWhileWorking: null,
    threadsResting: null,
    lost: null,
    doubled: null,
    finalSentences: finalAnswer === null ? null : sentences(finalAnswer).length,
    finalAnswer,
    limitHit: seconds !== null && seconds > LIMIT_MINUTES * 60,
  };
  const said = spec.said ? spec.said.call(spec, { questions: null, conversation, finalAnswer, verdict }) : null;
  // A question is "not seen" without the whole conversation: never counted against.
  if (said && conversation === null && "asked instead of guessing" in said.checks) said.checks["asked instead of guessing"] = null;
  const result = {
    case: spec.id,
    side: "c",
    host: "Claude Code Projects (by hand; threads through claude remote-control on this computer)",
    model: `${run.model}, effort ${run.effort} (chosen by the person in Project settings)`,
    repo,
    failures: [],
    measured,
    ...(measured ? {} : { notMeasured: sessions.length === 0 ? ["no thread transcript of this run was found"] : [...offModel.map((m) => `a thread request on ${m}`), ...offEffort.map((e) => `a thread recorded effort ${e}`)] }),
    effortSeen: sessions.some((s) => s.efforts) ? "in the transcripts" : "not seen: the transcripts record no effort",
    coordinator: "not seen: it runs in Anthropic's cloud; its model, requests and tokens aren't on this computer",
    seconds,
    timeNote: "From the first entry of the first thread's transcript to the last entry of any: not measured the same way as sides A and B (from the message sent until all rest).",
    second: spec.second ? (existsSync(join(run.dir, "SEND-MESSAGE-2-NOW.txt")) ? { told: readFileSync(join(run.dir, "SEND-MESSAGE-2-NOW.txt"), "utf8").trim() } : { told: "not seen" }) : undefined,
    questions: conversation
      ? { asked: conversation.filter((m) => m.role === "agent").map((m) => asksInText(m.text)).filter(Boolean), answered: conversation.some((m) => m.role === "person" && (m.text === ANSWER || m.text === run.answer)) ? "the person, by hand, in the app" : "not seen", note: "from chat.md" }
      : { answered: null, asked: null, note: "not seen: questions are answered by the person in the app" },
    answeredNote: conversation ? "who was answered and how: from chat.md (the person answers by hand)" : "not seen",
    conversation,
    threads,
    transcripts: files,
    hostWrites,
    verdict,
    seen,
    said,
  };
  result.marks = marks(spec, verdict, seen, said ?? {});
  writeFileSync(join(caseOut, "result.json"), `${JSON.stringify(result, null, 1)}\n`);
  if (verdict.diff) writeFileSync(join(caseOut, "result.diff"), verdict.diff);
  if (verdict.report) writeFileSync(join(caseOut, "report.md"), verdict.report);
  writeFileSync(join(caseOut, "conversation.md"), conversation ? conversation.map((m) => `**${m.role}:** ${m.text}`).join("\n\n") : `(not seen)\n\nLast answer:\n\n${finalAnswer ?? "(not given)"}\n`);
  writePart(out, { stamp: run.stamp, model: run.model, results: [result], cases: { [spec.id]: spec }, minutes: LIMIT_MINUTES });
  if (args["with-b"]) {
    const b = JSON.parse(readFileSync(join(resolve(args["with-b"]), spec.id, "b", "result.json"), "utf8"));
    const key = writeBlind(out, spec, { b, c: result });
    writeFileSync(join(out, "blind-key.json"), `${JSON.stringify([key], null, 1)}\n`);
  }
  console.log(`${spec.id} c: ${measured ? "" : "NOT MEASURED, "}${Object.entries(result.marks).map(([k, v]) => `${k} ${v ? "yes" : "no"}`).join(", ")}`);
  console.log(`result: ${join(caseOut, "result.json")}`);
  return result;
}

const args = parse(process.argv.slice(2));
if (args.command === "prepare") {
  const run = prepare(args);
  if (args.watch && CASES[run.case].second) await watch(run);
} else if (args.command === "watch") {
  await watch(JSON.parse(readFileSync(join(resolve(args.run), "c-run.json"), "utf8")));
} else {
  finish(args);
}
