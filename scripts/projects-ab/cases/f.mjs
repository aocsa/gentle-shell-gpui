// F. Machines, views and the sidebar.
import { act, project, replies, reports, start } from "./util.mjs";

export default [
  {
    id: "F1",
    title: "Start a thread on a machine you didn't tick, and untick the last one",
    model: ({ home }) => ({
      main: [
        { calls: [start("Here", "here", "go.", { machine: "nowhere", folder: home })] },
        { say: "Could not start it there." },
        ...replies(3),
      ],
    }),
    async run(ctx) {
      const { d } = ctx;
      await project(ctx);
      await d.tell("Start a thread on the other machine.");
      await ctx.m.asked("main", 2);
      ctx.note({ type: "fact", name: "machines-before", value: await d.machines() });
      await d.tick("This device", false);
      ctx.note({ type: "fact", name: "machines-after", value: await d.machines() });
      await ctx.shot("machines");
    },
    check(v, t) {
      const refused = v.refused("main");
      t.equal(refused.map((r) => r.action), ["start_thread"], "refused");
      t.match(refused[0]?.text, /chose where|tick|machine/i, "with the reason");
      const after = v.entries.find((e) => e.name === "machines-after")?.value ?? [];
      t.equal(after.map((m) => [m.name, m.ticked]), [["This device", true]], "the last tick stays");
      t.ok(after[0]?.locked, "it can't be unticked");
      t.match(after[0]?.note ?? "", /at least one machine/, "and says why");
    },
  },
  {
    id: "F2",
    title: "Run a thread on a second machine",
    blocked:
      "needs a second machine: Pi Roam reaches one only over SSH, and this machine has no passwordless `ssh 127.0.0.1` for this user. Setting one up would mean writing the person's ~/.ssh, which the harness never touches.",
    model: () => ({ main: [] }),
    async run() {},
    check() {},
  },
  {
    id: "F3",
    title: "Pin an artifact, rename the view, change a widget, remove the view, add a 13th",
    model: () => ({
      main: [
        { calls: [act("make_document", { name: "Launch plan", markdown: "# Launch" })] },
        { say: "Made the plan." },
        ...replies(4),
      ],
    }),
    async run(ctx) {
      const { d, m } = ctx;
      await project(ctx);
      await d.tell("Make a plan document.");
      await m.asked("main", 2);
      await d.addView();
      await d.pickArtifact("Launch plan");
      ctx.note({ type: "fact", name: "picked", value: await d.views() });
      await d.renameView("Launch plan", "Cutting room");
      ctx.note({ type: "fact", name: "renamed", value: await d.views() });
      await d.removeView("Cutting room");
      ctx.note({ type: "fact", name: "removed", value: await d.views() });
      ctx.note({ type: "fact", name: "artifacts", value: (await d.panel()).artifacts });
      const added = [];
      for (let n = 1; n <= 13; n++) added.push(await d.addView());
      ctx.note({ type: "fact", name: "thirteen", value: { added, views: (await d.views()).length } });
      await ctx.shot("views");
    },
    check(v, t) {
      const fact = (name) => v.entries.find((e) => e.name === name)?.value;
      t.equal(fact("picked"), ["Launch plan"], "the view shows the artifact, under its name");
      t.equal(fact("renamed"), ["Cutting room"], "renamed");
      t.equal(fact("removed"), [], "the view went");
      t.ok((fact("artifacts") ?? []).some((a) => /Launch plan/.test(a)), "the artifact stays");
      t.equal(fact("thirteen")?.views, 12, "twelve views at most");
      t.equal(fact("thirteen")?.added.at(-1), false, "the 13th is refused");
    },
  },
  {
    id: "F4",
    title: "Turn an existing chat into a project, take it off the list, and put it back",
    model: () => ({ main: replies(8, "Answer") }),
    async run(ctx) {
      const { d, m } = ctx;
      await project(ctx, "Older");
      await d.tell("Something for the older project.");
      await m.asked("main", 1);
      await d.newChat("A plain chat about trailers.");
      await m.asked("main", 2);
      await d.adoptChat();
      ctx.note({ type: "fact", name: "listed", value: await d.projects() });
      await d.unlist(1);
      ctx.note({ type: "fact", name: "unlisted", value: await d.projects() });
      await d.relist();
      ctx.note({ type: "fact", name: "relisted", value: await d.projects() });
      ctx.note({ type: "fact", name: "kept", value: await d.mainText() });
      await d.tell("News for the older project.", { project: "Older" });
      await m.asked("main", 3);
      ctx.note({ type: "fact", name: "by-activity", value: await d.projects() });
    },
    check(v, t) {
      const fact = (name) => v.entries.find((e) => e.name === name)?.value ?? [];
      t.equal(fact("listed").length, 2, "the chat is a project, listed at once");
      t.equal(fact("unlisted").length, 1, "taken off the list");
      t.equal(fact("relisted").length, 2, "put back");
      t.match(String(fact("kept")), /A plain chat about trailers\./, "everything still in it");
      t.equal(fact("by-activity")[0], "Older", "the list is ordered by activity");
    },
  },
];
