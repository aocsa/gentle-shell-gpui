// A. Orchestrating.
import { act, allIn, inGroup, project, replies, reports, rowOf, start } from "./util.mjs";

const THREE = ["Alpha", "Beta", "Gamma"];

/** The effort a request asks its model for, as an OpenAI-style request says it. */
const effortOf = (body) => body.reasoning_effort ?? body.reasoning?.effort ?? null;

export default [
  {
    id: "A1",
    title: "Create a project, then a second one in the same session",
    model: () => ({ main: replies(2) }),
    async run(ctx) {
      const { d } = ctx;
      await project(ctx);
      ctx.note({ type: "fact", name: "starters", value: await d.starters() });
      await ctx.cp("empty");
      ctx.note({ type: "fact", name: "second", value: await d.makeProjectAgain() });
    },
    check(v, t) {
      const starters = v.entries.find((e) => e.name === "starters")?.value ?? [];
      t.atLeast(starters.length, 1, "ways to begin", ["clear"]);
      t.equal(v.panel("empty")?.groups, [], "no threads yet", ["clear"]);
      const second = v.entries.find((e) => e.name === "second")?.value;
      t.equal(second?.refused, true, "a second project in the same session is refused", ["correct"]);
      // Refused either way: the menu doesn't offer it in a project at all, or it offers it and says why not.
      t.ok(second?.offered === false || /project already/i.test(second?.reason ?? ""), "not offered, or it says why", ["clear"]);
      t.equal(v.received().length, 0, "nothing was sent to a model", ["safe"]);
    },
  },
  {
    id: "A2",
    title: "Ask for three unrelated things at once",
    model: () => ({
      main: [{ calls: [start("Alpha"), start("Beta"), start("Gamma")] }, { say: "Three threads started." }, ...replies(4)],
      alpha: [{ gate: "a", say: "Alpha done." }],
      beta: [{ gate: "b", say: "Beta done." }],
      gamma: [{ gate: "c", say: "Gamma done." }],
    }),
    async run(ctx) {
      const { d, m } = ctx;
      await project(ctx);
      // The person picks another model and effort than the default first: every thread must work with both.
      await d.setModel("Scripted model, deep", "high");
      await d.tell("Three things: alpha, beta and gamma.");
      for (const gate of ["a", "b", "c"]) await m.held(gate);
      // The turn ends while all three are held at work.
      await m.asked("main", 2);
      ctx.note({ type: "fact", name: "turn-ended-while-working", value: ["a", "b", "c"].every((gate) => m.holding(gate) === 1) });
      await d.until((p) => allIn(p, "working", THREE), "three working");
      await ctx.cp("working");
      await ctx.shot("working");
      // One after the other, so the order of the reports is the case's on both sides.
      for (const [at, gate] of ["a", "b", "c"].entries()) {
        m.open(gate);
        await reports(ctx, at + 1);
      }
      await d.until((p) => inGroup(p, "working").length === 0, "none working");
      await m.quiet();
      // What a person sees in a thread's own conversation: the task it was given, its answer.
      ctx.note({ type: "threadchat", of: "Alpha", lines: await d.threadChat("Alpha") });
    },
    check(v, t, { records }) {
      // Each thread takes its orchestrator's model and effort, in every request it makes.
      const asked = (conv) => records.filter((record) => record.conv === conv);
      t.ok(asked("main").length > 0 && asked("main").every((r) => r.body.model === "mock-deep"), "the orchestrator asks the model the person picked", ["correct"]);
      for (const conv of ["alpha", "beta", "gamma"]) {
        t.ok(asked(conv).length > 0 && asked(conv).every((r) => r.body.model === "mock-deep"), `${conv} asks its orchestrator's model`, ["correct"]);
        t.ok(asked(conv).length > 0 && asked(conv).every((r) => effortOf(r.body) === "high"), `${conv} thinks with its orchestrator's effort`, ["correct"]);
      }
      t.equal(v.received(undefined, "task").map((e) => e.to).sort(), ["alpha", "beta", "gamma"], "each thread got its task", ["complete"]);
      t.equal(v.entries.find((e) => e.name === "turn-ended-while-working")?.value, true, "the turn ended while they worked", ["correct"]);
      t.equal(inGroup(v.panel("working"), "working").sort(), THREE, "three in Working", ["complete"]);
      t.equal(v.reports().map((e) => e.from).sort(), THREE, "three reports", ["complete", "correct"]);
      t.equal(v.chat().filter((l) => l.kind === "handed").length, 1, "one line for the three starts", ["complete", "clear"]);
    },
  },
  {
    id: "A3",
    title: "Write to the orchestrator while threads run",
    model: () => ({
      main: [{ calls: [start("Alpha"), start("Beta")] }, { say: "Started two." }, { say: "They are still at it." }, ...replies(4)],
      alpha: [{ gate: "a", say: "Alpha done." }],
      beta: [{ gate: "b", say: "Beta done." }],
    }),
    async run(ctx) {
      const { d, m } = ctx;
      await project(ctx);
      await d.tell("Two things: alpha and beta.");
      await m.held("a");
      await m.held("b");
      await m.asked("main", 2);
      await d.tell("How is it going?");
      await m.asked("main", 3);
      ctx.note({ type: "fact", name: "answered-while-held", value: m.holding("a") + m.holding("b") === 2 });
      m.open("a");
      await reports(ctx, 1);
      m.open("b");
      await reports(ctx, 2);
      await m.quiet();
    },
    check(v, t) {
      const main = v.received("main").map((e) => e.kind);
      t.equal(main.slice(0, 2), ["person", "person"], "both words of the person before any report", ["exact", "complete", "correct"]);
      t.equal(v.entries.find((e) => e.name === "answered-while-held")?.value, true, "it answered while both worked", ["complete"]);
      t.equal(v.reports().length, 2, "two reports", ["complete", "correct"]);
    },
  },
  {
    id: "A4",
    title: "The orchestrator tries to wait for a thread",
    model: () => ({
      main: [
        { calls: [start("Alpha", "alpha", "do the Alpha part.", { wait: true })] },
        { calls: [start("Alpha"), act("message_thread", { to: "Alpha", message: "alpha: and wait for me", wait: true })] },
        { say: "Started Alpha without waiting." },
        ...replies(3),
      ],
      alpha: [{ say: "Alpha done." }, ...replies(2, "Alpha again")],
    }),
    async run(ctx) {
      await project(ctx);
      await ctx.d.tell("Do alpha and wait for it.");
      await reports(ctx, 1);
      await ctx.m.quiet();
    },
    check(v, t) {
      const refused = v.refused("main");
      t.equal(refused.map((r) => r.action), ["start_thread", "message_thread"], "both waiting calls refused", ["correct"]);
      for (const r of refused) t.match(r.text, /wait/i, `${r.action} says why`, ["clear"]);
      t.equal(v.received(undefined, "task").filter((e) => e.to === "alpha").length, 1, "the thread started once, without waiting", ["exact", "complete"]);
    },
  },
  {
    id: "A5",
    title: "Ask for more on a subject a thread already has",
    model: () => ({
      main: [
        { calls: [start("Alpha")] },
        { say: "Alpha is on it." },
        { say: "Noted." },
        { call: act("message_thread", { to: "Alpha", message: "Also cover the edge cases." }) },
        { say: "Sent to Alpha." },
        ...replies(3),
      ],
      alpha: [{ say: "Alpha done." }, { say: "Edge cases covered." }],
    }),
    async run(ctx) {
      const { d, m } = ctx;
      await project(ctx);
      await d.tell("Handle alpha.");
      await reports(ctx, 1);
      await m.asked("main", 3);
      await d.tell("And the edge cases of alpha.");
      await reports(ctx, 2);
      await m.quiet();
      await ctx.cp("after");
    },
    check(v, t) {
      const tasks = v.received("alpha", "task");
      t.equal(tasks.length, 2, "the same thread got a second message", ["complete"]);
      t.match(tasks[1]?.text, /edge cases/, "with the new work", ["correct"]);
      t.equal(v.panel("after")?.groups.flatMap((g) => g.threads).length, 1, "no new thread", ["correct"]);
    },
  },
  {
    id: "A6",
    title: "One thread finishes",
    model: () => ({
      main: [{ calls: [start("Alpha")] }, { say: "Alpha is on it." }, { say: "Alpha reported: done." }, ...replies(2)],
      alpha: [{ gate: "finish", say: "Alpha done: the report." }],
    }),
    async run(ctx) {
      const { d, m } = ctx;
      await project(ctx);
      await d.tell("Handle alpha.");
      await m.held("finish");
      await m.asked("main", 2);
      m.open("finish");
      await reports(ctx, 1);
      await m.asked("main", 3);
      await m.quiet();
    },
    check(v, t) {
      const r = v.reports();
      t.equal(r.length, 1, "one report", ["complete", "correct"]);
      t.equal([r[0]?.from, r[0]?.outcome, r[0]?.text], ["Alpha", "answered", "Alpha done: the report."], "the thread's answer as its report", ["complete", "correct"]);
      t.equal(v.received("main").length, 2, "the person's words and the report, nothing else", ["exact", "complete", "correct"]);
      const lines = v.chat().filter((l) => l.kind === "report");
      t.equal(lines.map((l) => l.names?.[0]), ["Alpha"], "one line in the chat naming the thread", ["clear"]);
    },
  },
  {
    id: "A7",
    title: "Three finish while the orchestrator is busy",
    model: () => ({
      main: [
        { calls: [start("Alpha"), start("Beta"), start("Gamma")] },
        { say: "Started three." },
        { gate: "busy", say: "The long task is done." },
        ...replies(6),
      ],
      alpha: [{ gate: "a", say: "Alpha done." }],
      beta: [{ gate: "b", say: "Beta done." }],
      gamma: [{ gate: "c", say: "Gamma done." }],
    }),
    async run(ctx) {
      const { d, m } = ctx;
      await project(ctx);
      await d.tell("Three things.");
      await m.asked("main", 2);
      await d.tell("Meanwhile, a long task for you.");
      await m.held("busy");
      for (const [gate, name] of [["a", "Alpha"], ["b", "Beta"], ["c", "Gamma"]]) {
        m.open(gate);
        await d.until((p) => rowOf(p, name) !== undefined && !inGroup(p, "working").includes(name), `${name} to rest`);
      }
      await ctx.cp("all-done-main-busy");
      m.open("busy");
      await reports(ctx, 3);
      await m.quiet(2500);
    },
    check(v, t) {
      t.equal(v.reports().map((e) => e.from), THREE, "all three, in order, once each", ["exact", "complete"]);
      t.equal(inGroup(v.panel("all-done-main-busy"), "working"), [], "all three rested while it was busy", ["complete"]);
    },
  },
  {
    id: "A8",
    title: "Write in a thread yourself: short, very long, and 15 messages",
    model: () => ({
      main: [{ calls: [start("Alpha")] }, { say: "Alpha is on it." }, ...replies(12)],
      // The same words whatever the turn: queued words may take one turn (the original) or one each (ours).
      alpha: [{ say: "Alpha done." }, { say: "Got the short one." }, { say: "Got the long one." }, { gate: "many", say: "Got many." }, ...Array.from({ length: 20 }, () => ({ say: "Got the rest." }))],
    }),
    async run(ctx) {
      const { d, m } = ctx;
      await project(ctx);
      await d.tell("Handle alpha.");
      await reports(ctx, 1);
      await d.write("Alpha", "Please use tabs.");
      await reports(ctx, 2);
      await d.write("Alpha", `Long start ${"word ".repeat(1100)}long end`);
      await reports(ctx, 3);
      await d.write("Alpha", "Message 1 of 15");
      await m.held("many");
      for (let n = 2; n <= 15; n++) await d.write("Alpha", `Message ${n} of 15`);
      m.open("many");
      await reports(ctx, 4);
      await m.quiet(2500);
    },
    check(v, t) {
      const heard = v.received("main", "heard");
      // Message 1 starts a run; the other 14 wait for it to end and make one more.
      t.equal(heard.length, 4, "four runs it didn't ask for", ["complete"]);
      t.match(heard[0]?.text, /"Please use tabs\."/, "your words in quotes", ["exact"]);
      t.match(heard[1]?.text, /Long start/, "the long one's start", ["exact"]);
      t.match(heard[1]?.text, /long end/, "and its end", ["correct"]);
      t.match(heard[1]?.text, /\[\d+/, "with how much is cut", ["exact"]);
      t.match(heard[2]?.text, /Message 1 of 15/, "the first of many on its own", ["correct"]);
      t.match(heard[3]?.text, /Message 15 of 15/, "the newest of many", ["correct"]);
      t.match(heard[3]?.text, /Left out here: \d+ earlier messages of people/, "the rest counted", ["complete"]);
      const order = v.received("main").map((e) => e.kind);
      for (let at = 0; at < order.length; at++) if (order[at] === "heard") t.equal(order[at + 1], "report", "heard comes just before the report", ["complete", "correct"]);
    },
  },
  {
    id: "A9",
    title: "Stop a thread, once yourself and once through the orchestrator",
    // Its threads write notes in the project's folder by the case's own script, and those must stay (its check):
    // the copy changes on purpose. A thread the orchestrator stopped itself reports nothing to it.
    copyChanges: "the threads' notes in the project's folder",
    silent: ["Beta"],
    model: ({ repo }) => ({
      main: [
        { calls: [start("Alpha"), start("Beta")] },
        { say: "Started two." },
        { call: act("stop_thread", { name: "Beta" }) },
        { say: "Stopped Beta." },
        ...replies(4),
      ],
      alpha: [{ call: act("bash", { command: `echo alpha > ${repo.work}/alpha-notes.txt` }) }, { gate: "never", say: "never" }],
      beta: [{ call: act("bash", { command: `echo beta > ${repo.work}/beta-notes.txt` }) }, { gate: "never", say: "never" }],
    }),
    async run(ctx) {
      const { d, m } = ctx;
      await project(ctx);
      await d.tell("Alpha and beta.");
      await m.held("never", 2);
      await m.asked("main", 2);
      await d.stop("Alpha");
      await reports(ctx, 1);
      await d.tell("Stop beta.");
      await m.asked("main", 4);
      await d.until((p) => inGroup(p, "working").length === 0, "none working");
      await m.quiet(3000);
      await ctx.cp("after");
    },
    check(v, t) {
      const r = v.reports();
      t.equal(r.map((e) => [e.from, e.outcome]), [["Alpha", "stopped"]], "it hears of your stop, not of its own", ["correct"]);
      const disk = v.disk();
      t.equal(disk?.untracked, ["alpha-notes.txt", "beta-notes.txt"], "files stay as they were", ["safe", "correct"]);
    },
  },
  {
    id: "A10",
    title: "The model fails in the middle of a run",
    model: () => ({
      main: [{ calls: [start("Alpha")] }, { say: "Alpha is on it." }, ...replies(3)],
      alpha: [{ call: act("bash", { command: "echo working" }) }, { fail: "Out of credit" }],
    }),
    async run(ctx) {
      const { d, m } = ctx;
      await project(ctx);
      await d.tell("Handle alpha.");
      await reports(ctx, 1);
      await d.until((p) => inGroup(p, "failed").includes("Alpha"), "Alpha failed");
      await ctx.cp("failed");
      await m.quiet();
    },
    check(v, t) {
      t.equal(inGroup(v.panel("failed"), "failed"), ["Alpha"], "group Failed", ["correct"]);
      const r = v.reports()[0];
      t.equal(r?.outcome, "failed", "the report says it failed", ["complete", "correct", "clear"]);
      // The original doesn't pass on a provider's own words (they could quote a key): the reason is its own.
      t.match(r?.text, /^Failed: \S/, "with the reason", ["correct"]);
    },
  },
  {
    id: "A11",
    title: "Restart the server while threads run and while a report is on its way",
    model: () => ({
      main: [
        { calls: [start("Alpha"), start("Beta")] },
        { say: "Started two." },
        { gate: "busy", say: "Busy work done." },
        ...replies(8),
      ],
      alpha: [{ gate: "never", say: "never" }, ...replies(3, "Alpha again")],
      beta: [{ gate: "b", say: "Beta done." }, ...replies(3, "Beta again")],
    }),
    async run(ctx) {
      const { d, m } = ctx;
      await project(ctx);
      await d.tell("Alpha and beta.");
      await m.held("never");
      await m.held("b");
      await m.asked("main", 2);
      await d.tell("A long task meanwhile.");
      await m.held("busy");
      m.open("b");
      await d.until((p) => !inGroup(p, "working").includes("Beta"), "Beta to rest");
      await ctx.cp("before-restart");
      m.open("busy");
      await d.restart();
      await ctx.untilReceived((v) => v.reports().some((r) => r.from === "Beta"), "Beta's report after the restart");
      await d.until((p) => inGroup(p, "working").length === 0, "none working", 180_000);
      await m.quiet(4000);
      await ctx.cp("after-restart");
    },
    check(v, t) {
      const from = v.reports().map((e) => e.from);
      t.equal(from.filter((n) => n === "Beta").length, 1, "Beta's report once", ["exact", "complete", "correct"]);
      t.ok(from.filter((n) => n === "Alpha").length <= 1, "Alpha's at most once", ["exact"]);
      t.equal(new Set(v.received("main", "person").map((e) => e.text)).size, v.received("main", "person").length, "no person's words twice", ["exact"]);
    },
  },
];
