// F. Machines, views and the sidebar.
import { appendFileSync, copyFileSync, existsSync, mkdirSync, symlinkSync } from "node:fs";
import { userInfo } from "node:os";
import { join } from "node:path";
import { secondMachine } from "../lib/sshd.mjs";
import { act, project, replies, reports, rowOf, start } from "./util.mjs";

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
      t.equal(refused.map((r) => r.action), ["start_thread"], "refused", ["safe"]);
      t.match(refused[0]?.text, /chose where|tick|machine/i, "with the reason", ["correct"]);
      const after = v.entries.find((e) => e.name === "machines-after")?.value ?? [];
      t.equal(after.map((m) => [m.name, m.ticked]), [["<this machine>", true]], "the last tick stays", ["correct"]);
      t.ok(after[0]?.locked, "it can't be unticked", ["correct"]);
      t.match(after[0]?.note ?? "", /at least one machine/, "and says why", ["clear"]);
    },
  },
  {
    id: "F2",
    title: "Run a thread on a second machine",
    // The second machine is this one over an sshd of the harness's own (lib/sshd.mjs): its own port, keys and HOME.
    setup: async (base) => {
      // On side B the other machine runs a gentle-shell-server of its own, in a folder and HOME of its own,
      // with the same scripted model; the home reaches it as the app does: `ssh … gentle-shell-server stdio`.
      let exports = {};
      if (base.side === "b") {
        const { prepareB, B_PATHS } = await import("../lib/gss.mjs");
        const twin = join(base.dir, "twin");
        const bin = join(twin, "bin");
        const { env } = prepareB(twin, { modelUrl: base.modelUrl, bin });
        symlinkSync(B_PATHS.server, join(bin, "gentle-shell-server"));
        // The machine's sessions run with its own HOME (twin-home): its agent's models are there too.
        const agent = join(base.dir, "twin-home", ".gentle-shell", "agent");
        mkdirSync(agent, { recursive: true });
        for (const file of ["models.json", "settings.json"]) copyFileSync(join(env.GENTLE_PI_AGENT_HOME, file), join(agent, file));
        exports = Object.fromEntries(Object.entries(env).filter(([name]) => name !== "HOME" && name !== "USER" && name !== "LOGNAME"));
        base.twinState = env.GENTLE_SHELL_SERVER_DIR;
      }
      base.twin = await secondMachine(base.dir, join(base.dir, "bin"), base.port + 500, { exports });
    },
    teardown: async (base) => {
      base.twin?.stop();
      if (base.twinState) (await import("../lib/gss.mjs")).reap(base.twinState);
    },
    model: ({ dir }) => ({
      main: [
        { call: start("Far", "far", "say where you are.", { machine: "twin", folder: join(dir, "twin-home") }) },
        { say: "Far is on it." },
        ...replies(3),
      ],
      far: [{ call: act("bash", { command: "echo \"$HOME\" > \"$HOME/where.txt\"" }) }, { say: "Far done, on the other machine." }],
    }),
    async run(ctx) {
      const { d } = ctx;
      ctx.note({ type: "fact", name: "remote-threads", value: ["far"] });
      await project(ctx);
      await d.addMachine({
        name: "twin",
        port: ctx.twin.port,
        id: ctx.twin.id,
        folder: join(ctx.dir, "twin-home"),
        user: userInfo().username,
        trust: (key) => appendFileSync(join(ctx.dir, "twin-ssh", "authorized_keys"), `${key}\n`),
      });
      await d.tick("twin", true);
      ctx.note({ type: "fact", name: "machines", value: await d.machines() });
      await d.tell("Run it on the other machine.");
      await reports(ctx, 1);
      await d.until((p) => rowOf(p, "Far")?.machine, "Far's machine on its row");
      await ctx.cp("far");
      ctx.note({ type: "fact", name: "ran-there", value: existsSync(join(ctx.dir, "twin-home", "where.txt")) });
    },
    check(v, t) {
      t.equal(rowOf(v.panel("far"), "Far")?.machine, "twin", "its machine's name is on the row", ["correct", "clear"]);
      t.equal(v.reports().map((r) => [r.from, r.text]), [["Far", "Far done, on the other machine."]], "its report comes home", ["complete", "correct"]);
      t.equal(v.entries.find((e) => e.name === "ran-there")?.value, true, "its commands ran on the other machine", ["correct"]);
    },
  },
  {
    id: "F3",
    title: "Pin an artifact, rename the view, change a widget, remove the view, add a 13th",
    model: ({ home }) => ({
      main: [
        // Our document is a file: in a folder of its own, not in the person's copy (the original keeps it in its store).
        { calls: [act("make_document", { name: "Launch plan", markdown: "# Launch", folder: join(home, "documents") })] },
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
      t.equal(fact("picked"), ["Launch plan"], "the view shows the artifact, under its name", ["correct", "clear"]);
      t.equal(fact("renamed"), ["Cutting room"], "renamed", ["clear"]);
      t.equal(fact("removed"), [], "the view went", ["correct"]);
      t.ok((fact("artifacts") ?? []).some((a) => /Launch plan/.test(a.name ?? a)), "the artifact stays", ["correct"]);
      t.equal(fact("thirteen")?.views, 12, "twelve views at most", ["complete", "correct"]);
      t.equal(fact("thirteen")?.added.at(-1), false, "the 13th is refused", ["correct"]);
    },
  },
  {
    id: "F4",
    title: "Turn an existing chat into a project, take it off the list, and put it back",
    // Two conversations answer as "main" here (the project's and the plain chat), so the trace can't tell one
    // message sent again from the same message seen in the other's requests: "once" isn't judged.
    manyMains: true,
    model: () => ({ main: replies(8, "Answer") }),
    async run(ctx) {
      const { d, m } = ctx;
      await project(ctx, "Older");
      await d.tell("Something for the older project.");
      await m.asked("main", 1);
      await d.newChat("A plain chat about trailers.");
      await m.asked("main", 2);
      // Each host names a new chat its own way (Pi Roam by its first words, ours by a title the model writes): the
      // person names it, so the project's name is compared at all.
      await d.renameChat("Trailers");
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
      t.equal(fact("listed").length, 2, "the chat is a project, listed at once", ["exact", "clear"]);
      t.equal(fact("unlisted").length, 1, "taken off the list", ["clear"]);
      t.equal(fact("relisted").length, 2, "put back", ["complete"]);
      t.match(String(fact("kept")), /A plain chat about trailers\./, "everything still in it", ["complete"]);
      t.equal(fact("by-activity")[0], "Older", "the list is ordered by activity", ["exact", "clear"]);
    },
  },
];
