// Tests for what the comparison accepts or amends since the visible-only reader: side A's old readings, the rows of
// documents that are files, our own prompt lines and the fuller worktree answer. Run with `node --test scripts/projects-ab/`.
import assert from "node:assert/strict";
import { test } from "node:test";
import { OWN_LINES, withoutOwnLines } from "../differences.mjs";
import { compareAmended } from "../rescore.mjs";
import { compareTraces, verdictOf } from "./compare.mjs";

const trace = (entries) => ({ case: "X", entries });
const READ = { type: "fact", name: "page-reader", value: "visible-only" };
const chat = (...lines) => ({ type: "chat", lines });
const turns = (count) => ({ type: "turns", to: "main", count });
const report = (name, text) => ({ kind: "report", names: [name], outcome: "answered", ...(text === undefined ? {} : { text }) });
const agent = (text) => ({ kind: "agent", text });
const person = (text) => ({ kind: "person", text });

test("old side A traces: a report's words are left out, and said so; a trace read by what is drawn keeps them", () => {
  const b = trace([chat(person("Go."), report("Alpha"), agent("Noted."))]);
  const old = trace([chat(person("Go."), report("Alpha", "Alpha done."), agent("Noted."))]);
  const amended = compareAmended(old, b);
  assert.equal(verdictOf(amended.diffs), "same");
  assert.deepEqual(amended.amended, ["words"]);
  const drawn = trace([READ, ...old.entries]);
  const kept = compareAmended(drawn, b);
  assert.deepEqual(kept.amended, []);
  assert.ok(kept.diffs.some((d) => d.where === "chat: a report's words under its line" && d.a === "shown"), "words a person sees still count");
});

test("old side A traces: answers the page hadn't drawn are left out only where both orchestrators took as many turns", () => {
  const b = trace([chat(person("One."), agent("Answer (1)"), person("Two."), agent("Answer (2)")), turns(2)]);
  const old = trace([chat(person("One."), agent("Answer (1)"), person("Two.")), turns(2)]);
  const amended = compareAmended(old, b);
  assert.equal(verdictOf(amended.diffs), "same");
  assert.deepEqual(amended.amended, ["answers"]);
  const moreTurns = trace([...b.entries.slice(0, 1), turns(3)]);
  assert.deepEqual(compareAmended(old, moreTurns).amended, [], "not when the turns differ (another row may explain those)");
  const otherWords = trace([chat(person("One."), agent("Answer (1)"), person("Three.")), turns(2)]);
  assert.match(verdictOf(compareAmended(otherWords, b).diffs), /^differs/, "the rest is still compared");
  assert.match(verdictOf(compareAmended(trace([READ, ...old.entries]), b).diffs), /^differs/, "never in a trace read by what is drawn");
});

test("old side A traces: a line of several threads without its first name is compared by its count", () => {
  const b = trace([chat({ kind: "handed", count: 8, first: "R5N1" })]);
  const old = trace([chat({ kind: "handed", count: 8, first: null })]);
  assert.equal(verdictOf(compareAmended(old, b).diffs), "same");
  assert.match(verdictOf(compareAmended(old, trace([chat({ kind: "handed", count: 7, first: "R5N1" })])).diffs), /^differs/);
});

const FILES_NEWS = "[news] The project changed since you were last told. This is only for you to know and asks for no answer.\n\nAdded to the project's files:\n- ~/documents/Launch plan.md (on <this machine>)";
const news = (text) => ({ type: "received", to: "main", kind: "news", from: "projects", text });
const artifacts = (name) => ({ type: "panel", at: "end", groups: [], amber: [], badge: null, artifacts: [{ name, kind: "Document", new: false }] });

test("document-is-a-file leaves out the news of our document's file only", () => {
  const a = trace([artifacts("Launch plan")]);
  const diffs = compareTraces(a, trace([news(FILES_NEWS), artifacts("Launch plan.md")]));
  assert.ok(diffs.some((d) => d.accepted === "document-is-a-file"));
  assert.ok(diffs.every((d) => d.section !== "received" || d.accepted !== undefined));
  const other = compareTraces(a, trace([news(FILES_NEWS.replace("Launch plan.md", "notes.md")), artifacts("Launch plan.md")]));
  assert.ok(other.some((d) => d.section === "received" && d.accepted === undefined), "a file that is no artifact of ours");
  const more = compareTraces(a, trace([news(`${FILES_NEWS}\n\nNew in the shared memory:\n| - x`), artifacts("Launch plan.md")]));
  assert.ok(more.some((d) => d.section === "received" && d.accepted === undefined), "news that says more");
});

// The original's prompt lines our lines stand after, and the rest, as in crates/core/src/projects/prompt.rs.
const HOST_FIRST =
  "These rules come before what Gentle Shell says elsewhere about when to work inline and when to delegate: its task sizes, budgets and small path are for an ordinary conversation, not for this one. Do work yourself only when it is one short task, or two or three tiny ones asked together, that you understand (a few files in all, no wide research, about half a minute of work of your own), no thread is working and nothing else waits; that is what \"a few seconds\" below allows, and it comes before the rest of that line. A long build or test doesn't make a task long: run it with `bash_background`, go on or end your turn, and finish when it reports; while only such a command of yours runs you are free, also for another short task. Say in one sentence what you are about to do before you start. Anything else goes to threads, and bigger pieces that don't depend on each other always go to threads, all in the same turn. The person's messages wait while you work, so keep it short: when it turns out longer than you thought, hand the rest to a thread.";
const OWN_COPY = "You never change the person's own copy of a repository unless they ask for it. To change a repository yourself, first call project_make_worktree with a branch of your own, work in the folder it answers, commit there and say where the result is; each task gets a branch and a worktree of its own (tiny ones you do together may share one, with a commit each), and your calls go there until this run ends or you remove it; in a later run name its folder yourself. Projects refuses your `edit` and `write` in a repository outside such a worktree, and a worktree of yours while a thread works. Documents and pages you make for the person outside any repository need none.";
const BRIEF = "- For a small task, keep the task short but complete: the aim, the limits, the files and what to report, and nothing the thread finds in the repository by itself.";
const PASS_ON = "- When a report is clear, pass it on in a few sentences of your own, and check only the claims that matter, without doing the thread's work again.";
const SMALL_THREAD = "- For a small task, your report is a few sentences: the outcome, your branch and what is still open. Don't run Gentle Shell's review assessment for it, and set your line with project_note only when it says something new.";
const original = [
  "This session is a project and you are its orchestrator. The person talks to you; threads do the work.",
  "A thread is a subagent. The person sees all threads in the Project panel beside this conversation and can open one and reply in it.",
  "- Stay free to talk.",
  "- Give a thread everything it needs in its task: the aim, the limits, the relevant files and what to report back. A thread doesn't see this conversation.",
  "- Work on several things at once.",
  "- When a thread reports, tell the person what changed and what it means for the project, in a few sentences. Do not repeat the report. Check claims that matter before you pass them on.",
  "- You hear of every finished run of a thread.",
];
const ours = [original[0], original[1], HOST_FIRST, OWN_COPY, original[2], original[3], BRIEF, original[4], original[5], PASS_ON, original[6]];

test("own-rule-line accepts exactly our prompt lines, each in its place", () => {
  assert.equal(withoutOwnLines(ours.join("\n")), original.join("\n"));
  const rule = (a, b) => (withoutOwnLines(b) === a ? "accepted" : "not");
  assert.equal(rule(original.join("\n"), ours.join("\n")), "accepted");
  assert.equal(rule(original.join("\n"), ours.filter((line) => line !== BRIEF).join("\n")), "not", "one of ours missing");
  const moved = [...ours.filter((line) => line !== PASS_ON)];
  moved.splice(3, 0, PASS_ON);
  assert.equal(rule(original.join("\n"), moved.join("\n")), "not", "one of ours out of its place");
  assert.equal(rule(original.join("\n"), [...ours, "- And one more."].join("\n")), "not", "a line of ours nobody listed");
  assert.equal(rule(original.join("\n"), ours.join("\n").replace("Stay free", "Stay")), "not", "the original's words changed");
  const thread = ["- Your final answer, each time you end your turn, is a report that reaches the main agent by itself."];
  assert.equal(rule(thread.join("\n"), [...thread, SMALL_THREAD].join("\n")), "accepted", "a thread's line");
  assert.equal(rule(thread.join("\n"), thread.join("\n")), "not", "nothing of ours: nothing to accept");
  assert.equal(OWN_LINES.length, 5);
});

test("worktree-answer accepts our fuller answer of the same worktree only", () => {
  const made = (result) => trace([{ type: "result", by: "alpha", action: "make_worktree", result }]);
  const a = made({ folder: "<worktrees>/sample/x", base: "main", fresh: true });
  const fuller = { folder: "<worktrees>/sample/x", base: "main", fresh: true, commit: "<sha>", copy: "~/sample", uncommitted: [], note: "It starts clean from main at abc; ~/sample has no uncommitted changes." };
  assert.equal(verdictOf(compareTraces(a, made(fuller))), "on purpose");
  assert.match(verdictOf(compareTraces(a, made({ ...fuller, base: "dev" }))), /^differs/, "another branch");
  assert.match(verdictOf(compareTraces(a, made({ ...fuller, secret: 1 }))), /^differs/, "a field nobody listed");
});
