// B. Threads and questions.
import { act, allIn, inGroup, project, replies, reports, rowOf, start } from "./util.mjs";

const ask = (question, choices = ["Yes", "No"]) => act("ask", { question, choices });

/** B1 and B2: one question, answered where `where` says. */
const answered = (id, title, where) => ({
  id,
  title,
  model: () => ({
    main: [{ calls: [start("Alpha")] }, { say: "Alpha is on it." }, ...replies(4)],
    // The original's ask doesn't wait: the thread ends its turn, and the answer comes as a message.
    alpha: [{ call: ask("Ship it on Friday?") }, { say: "Asked the person." }, { say: "Going on with Yes." }],
  }),
  async run(ctx) {
    const { d, m } = ctx;
    await project(ctx);
    await d.tell("Handle alpha.");
    await d.until((p) => inGroup(p, "needs").includes("Alpha"), "Alpha waits on you");
    await ctx.cp("asked");
    await ctx.shot("asked");
    await d.answer("Alpha", "Yes", { where });
    await m.asked("alpha", 3);
    await reports(ctx, 2);
    await d.until((p) => !inGroup(p, "needs").includes("Alpha"), "Alpha no longer waits");
    await m.quiet();
    await ctx.cp("answered");
    // What a person sees in the thread's own conversation: its task, its question, the answer.
    if (id === "B1") ctx.note({ type: "threadchat", of: "Alpha", lines: await d.threadChat("Alpha") });
  },
  check(v, t) {
    const asked = v.panel("asked");
    t.equal(inGroup(asked, "needs"), ["Alpha"], "group Waiting on you", ["correct"]);
    t.match(rowOf(asked, "Alpha")?.question, /Ship it on Friday\?/, "the question under its row", ["correct"]);
    t.equal(asked?.amber.find((r) => r.project === "Sample")?.needs, true, "the amber dot", ["clear"]);
    t.match(asked?.badge, /1/, "a count on the tab", ["complete", "clear"]);
    t.equal(v.received("alpha", "answer").length, 1, "the thread got the answer", ["complete"]);
    t.match(v.received("alpha", "answer")[0]?.text, /Yes/, "the chosen answer", ["correct"]);
    t.equal(v.panel("answered")?.amber.find((r) => r.project === "Sample")?.needs, false, "no amber dot after", ["clear"]);
    t.match(v.received("main", "heard")[0]?.text, /answered its question.*Yes/s, "the orchestrator hears of the answer", ["correct"]);
    t.equal(v.reports().map((r) => r.text), ["Asked the person.", "Going on with Yes."], "the thread went on with the answer", ["correct"]);
  },
});

export default [
  answered("B1", "A thread asks a question with choices, answered in the panel", "panel"),
  answered("B2", "The same question, answered in the thread", "thread"),
  {
    id: "B3",
    title: "Decline a question",
    model: () => ({
      main: [{ calls: [start("Alpha")] }, { say: "Alpha is on it." }, ...replies(4)],
      alpha: [{ call: ask("Ship it on Friday?") }, { say: "Asked the person." }, { say: "Understood, not shipping." }],
    }),
    async run(ctx) {
      const { d, m } = ctx;
      await project(ctx);
      await d.tell("Handle alpha.");
      await d.until((p) => inGroup(p, "needs").includes("Alpha"), "Alpha waits on you");
      await d.decline("Alpha");
      await m.asked("alpha", 3);
      await reports(ctx, 2);
      await m.quiet();
    },
    check(v, t) {
      const told = v.received("alpha", "answer");
      t.equal(told.length, 1, "the thread is told", ["correct"]);
      t.match(told[0]?.text, /declined/, "that it was declined", ["clear"]);
      t.match(v.received("main", "heard")[0]?.text, /declined its question/, "the orchestrator hears of it", ["correct"]);
    },
  },
  {
    id: "B4",
    title: "Four questions at once, one of them very long",
    model: () => ({
      main: [{ calls: [start("Alpha")] }, { say: "Alpha is on it." }, ...replies(4)],
      alpha: [
        {
          calls: [
            ask(`Long question: ${"Which of these should we keep for the launch? ".repeat(30)}Pick one.`),
            ask("Second?"),
            ask("Third?"),
            ask("Fourth?"),
          ],
          parallel: true,
        },
        { say: "Asked four." },
        ...replies(6, "Alpha got an answer"),
      ],
    }),
    async run(ctx) {
      const { d, m } = ctx;
      await project(ctx);
      await d.tell("Handle alpha.");
      await d.until((p) => rowOf(p, "Alpha")?.questions >= 2, "Alpha asks");
      await ctx.cp("four");
      await ctx.shot("four");
      await d.moreQuestions("Alpha");
      await ctx.cp("more");
      await d.answer("Alpha", "Yes", { expand: false, question: "Long question" });
      ctx.note({ type: "fact", name: "read-first", value: await d.askedToReadFirst("Alpha") });
      await d.answer("Alpha", "Yes", { question: "Long question" });
      for (let n = 0; n < 3; n++) {
        await d.until((p) => rowOf(p, "Alpha")?.questions > 0, "a question left");
        await d.answer("Alpha", "No");
      }
      await ctx.untilReceived((v) => v.received("alpha", "answer").length === 4, "four answers");
      await m.quiet(2500);
    },
    check(v, t) {
      t.equal(rowOf(v.panel("four"), "Alpha")?.questions, 2, "two shown", ["complete", "clear"]);
      t.match(rowOf(v.panel("four"), "Alpha")?.more_questions ?? "", /2/, "the rest on request", ["correct"]);
      t.equal(rowOf(v.panel("more"), "Alpha")?.questions, 4, "all four once asked for", ["exact", "complete"]);
      t.equal(v.entries.find((e) => e.name === "read-first")?.value, true, "no answer until the long one was shown in full", ["exact", "clear"]);
      t.equal(v.received("alpha", "answer").length, 4, "four answers reached the thread", ["complete"]);
    },
  },
  {
    id: "B5",
    title: "Put threads in every group, and in two at once",
    model: () => ({
      main: [
        {
          calls: ["Res", "Ask", "Both", "Fail", "FailReady", "Work", "Ready", "Hold", "Idle"].map((name) => start(name)),
        },
        { say: "Started nine." },
        ...replies(12),
      ],
      // Each held until the one before it reported: the order isn't the point here, so it is the same on both sides.
      res: [{ gate: "Res", say: "Done, resolve me." }],
      ask: [{ gate: "Ask", call: ask("Which colour?") }, { say: "Asked." }],
      both: [{ gate: "Both", call: act("note", { line: "Ready for a look", status: "ready" }) }, { call: ask("Merge now?") }, { say: "Asked." }],
      fail: [{ gate: "Fail", fail: "Out of credit" }],
      failready: [{ gate: "FailReady", call: act("note", { line: "Ready", status: "ready" }) }, { fail: "Out of credit" }],
      work: [{ gate: "never", say: "never" }],
      ready: [{ gate: "Ready", call: act("note", { line: "Ready to merge", status: "ready" }) }, { say: "Ready." }],
      hold: [{ gate: "Hold", call: act("note", { line: "Waits for Ready", status: "waiting" }) }, { say: "Waiting." }],
      idle: [{ gate: "Idle", say: "Nothing to do." }],
    }),
    async run(ctx) {
      const { d, m } = ctx;
      await project(ctx);
      await d.tell("Nine things.");
      for (const [at, name] of ["Res", "Ask", "Both", "Fail", "FailReady", "Ready", "Hold", "Idle"].entries()) {
        m.open(name);
        await reports(ctx, at + 1);
      }
      const want = { needs: ["Ask", "Both"], failed: ["Fail", "FailReady"], working: ["Work"], ready: ["Ready"], waiting: ["Hold"], idle: ["Res", "Idle"] };
      await d.until((p) => Object.entries(want).every(([group, names]) => allIn(p, group, names)), "every group filled", 180_000);
      await d.resolve("Res");
      await d.until((p) => allIn(p, "resolved", ["Res"]), "Res resolved");
      await ctx.cp("groups");
      await ctx.shot("groups");
    },
    check(v, t) {
      const p = v.panel("groups");
      t.equal(p?.groups.map((g) => g.group), ["needs", "ready", "failed", "working", "waiting", "idle", "resolved"], "the groups in order", ["exact", "correct"]);
      t.equal(inGroup(p, "needs").sort(), ["Ask", "Both"], "a question wins over ready", ["correct"]);
      t.equal(inGroup(p, "failed").sort(), ["Fail", "FailReady"], "a failure wins over ready", ["correct"]);
      t.equal(inGroup(p, "ready"), ["Ready"], "ready by what it said", ["clear"]);
      t.equal(inGroup(p, "waiting"), ["Hold"], "on hold by what it said", ["clear"]);
      t.equal(inGroup(p, "working"), ["Work"], "working", ["correct"]);
      t.equal(inGroup(p, "idle"), ["Idle"], "idle", ["correct"]);
      t.equal(inGroup(p, "resolved"), ["Res"], "resolved", ["correct"]);
    },
  },
  {
    id: "B6",
    title: "A thread is quiet for 9, 10 and 75 minutes, and one never says a word",
    clock: true,
    model: () => ({
      main: [{ calls: [start("Quiet"), start("Mute")] }, { say: "Started two." }, ...replies(4)],
      quiet: [{ call: act("bash", { command: "echo step" }) }, { gate: "never", say: "never" }],
      mute: [{ gate: "never", say: "never" }],
    }),
    async run(ctx) {
      const { d, m } = ctx;
      await project(ctx);
      await d.tell("Two things.");
      await m.held("never", 2);
      await m.asked("main", 2);
      await d.until((p) => allIn(p, "working", ["Quiet"]), "Quiet working");
      await ctx.cp("0min");
      for (const [minutes, at] of [[2, "2min"], [7, "9min"], [1, "10min"], [65, "75min"]]) {
        await d.later(minutes);
        await ctx.cp(at);
      }
      await ctx.shot("75min");
    },
    check(v, t) {
      const quiet = (at) => v.thread(at, "Quiet")?.quiet ?? null;
      t.equal(quiet("9min"), null, "nothing said at 9 minutes", ["clear"]);
      t.match(quiet("10min"), /quiet for 10 min/, "quiet for 10 min at 10", ["clear"]);
      t.match(quiet("75min"), /quiet for 1 h 15 min|quiet for 1 hr? 15 min|quiet for 75 min/, "the hours at 75", ["correct"]);
      // A thread held at its first request has been heard of (its run started): the original calls it quiet like any
      // other. "No news since it started" needs a worker that never reported the thread, which no person's action makes.
      t.equal(v.thread("10min", "Mute")?.quiet, v.thread("10min", "Quiet")?.quiet, "one that said nothing reads as quiet too", ["clear"]);
    },
  },
  {
    id: "B7",
    title: "Give steps, tick them off, tick too many, tick without steps",
    model: () => ({
      // Started one by one, so each has a line of its own in the conversation.
      main: [{ call: start("Alpha") }, { call: start("Beta") }, { say: "Started two." }, ...replies(4)],
      alpha: [
        { call: act("note", { line: "Three steps", steps: ["Read the code", "Write the fix", "Run the tests"] }) },
        { call: act("note", { done: 1 }) },
        { call: act("note", { done: 2 }), mark: "ticked" },
        { gate: "more", call: act("note", { done: 5 }) },
        { say: "Alpha done." },
      ],
      // Beta goes once Alpha has reported, so the two reports come in one order on both sides.
      beta: [{ gate: "beta", call: act("note", { done: 1 }) }, { say: "Beta done." }],
    }),
    async run(ctx) {
      const { d, m } = ctx;
      await project(ctx);
      await d.tell("Two things.");
      await m.held("more");
      await ctx.cp("two-of-three");
      ctx.note({ type: "fact", name: "card", value: await d.card("Alpha") });
      m.open("more");
      await reports(ctx, 1);
      m.open("beta");
      await reports(ctx, 2);
      await m.quiet();
      ctx.note({ type: "fact", name: "card-after", value: await d.card("Alpha") });
    },
    check(v, t) {
      // The original refuses ticking without steps, and takes too many ticks as all done.
      t.equal(v.refused().map((r) => `${r.by}:${r.action}`), ["beta:note"], "ticking without steps is refused", ["correct"]);
      t.match(v.refused("beta")[0]?.text ?? "", /step/i, "it says why", ["clear"]);
      const card = v.entries.find((e) => e.name === "card")?.value;
      t.equal(card?.steps?.map((s) => s.stand), ["done", "done", "now"], "two of three done, the third under way", ["complete"]);
      const after = v.entries.find((e) => e.name === "card-after")?.value;
      t.equal(after?.steps?.length, 3, "still three steps after ticking five", ["complete", "correct"]);
    },
  },
  {
    id: "B8",
    title: "News in a thread you have and haven't opened",
    model: () => ({
      main: [{ calls: [start("Alpha"), start("Beta")] }, { say: "Started two." }, ...replies(8)],
      alpha: [{ gate: "a1", say: "Alpha first." }, { gate: "a2", say: "Alpha second." }, ...replies(3, "Alpha")],
      beta: [{ gate: "b1", say: "Beta first." }, ...replies(3, "Beta")],
    }),
    async run(ctx) {
      const { d, m } = ctx;
      await project(ctx);
      await d.tell("Two things.");
      await m.held("a1");
      await m.held("b1");
      await ctx.cp("working");
      // One after the other: opened together, the order of the two reports would be a race on both sides.
      m.open("a1");
      await reports(ctx, 1);
      m.open("b1");
      await reports(ctx, 2);
      await d.until((p) => rowOf(p, "Alpha")?.unread && rowOf(p, "Beta")?.unread, "both have news");
      await ctx.cp("news-unopened");
      await d.openThread("Alpha");
      await d.write("Alpha", "One more thing.");
      await m.held("a2");
      m.open("a2");
      await reports(ctx, 3);
      await m.quiet();
      await ctx.cp("alpha-opened");
    },
    check(v, t) {
      t.equal([rowOf(v.panel("working"), "Alpha")?.unread, rowOf(v.panel("working"), "Beta")?.unread], [false, false], "no dot while nothing is new", ["clear"]);
      t.equal([rowOf(v.panel("news-unopened"), "Alpha")?.unread, rowOf(v.panel("news-unopened"), "Beta")?.unread], [true, true], "a dot on news", ["clear"]);
      t.equal([rowOf(v.panel("alpha-opened"), "Alpha")?.unread, rowOf(v.panel("alpha-opened"), "Beta")?.unread], [false, true], "gone once opened, also for news seen there", ["exact"]);
    },
  },
  {
    id: "B9",
    title: "Resolve a thread, reopen it, search for it",
    model: () => ({
      main: [{ calls: [start("Alpha"), start("Beta")] }, { say: "Started two." }, ...replies(4)],
      alpha: [{ call: act("note", { line: "Cuts the trailer" }) }, { say: "Alpha done." }],
      // Beta goes once Alpha has reported: which of two at once ends first isn't the point here.
      beta: [{ gate: "beta", say: "Beta done." }],
    }),
    async run(ctx) {
      const { d, m } = ctx;
      await project(ctx);
      await d.tell("Two things.");
      await reports(ctx, 1);
      m.open("beta");
      await reports(ctx, 2);
      await d.until((p) => inGroup(p, "working").length === 0, "both rest");
      await d.resolve("Alpha");
      await d.until((p) => allIn(p, "resolved", ["Alpha"]), "Alpha resolved");
      await ctx.cp("resolved");
      ctx.cpWith("search-name", await d.search("alp"));
      ctx.cpWith("search-line", await d.search("trailer"));
      await d.reopen("Alpha");
      await d.until((p) => !allIn(p, "resolved", ["Alpha"]), "Alpha reopened");
      await ctx.cp("reopened");
    },
    check(v, t) {
      t.equal(inGroup(v.panel("resolved"), "resolved"), ["Alpha"], "resolved", ["correct"]);
      const names = (at) => v.panel(at)?.groups.flatMap((g) => g.threads.map((x) => x.name)) ?? [];
      t.equal(names("search-name"), ["Alpha"], "found by name, resolved too", ["correct", "clear"]);
      t.equal(names("search-line"), ["Alpha"], "found by its line", ["correct", "clear"]);
      t.equal(inGroup(v.panel("reopened"), "resolved"), [], "reopened", ["correct"]);
      t.equal(inGroup(v.panel("reopened"), "idle").sort(), ["Alpha", "Beta"], "back among the open", ["complete"]);
    },
  },
];
