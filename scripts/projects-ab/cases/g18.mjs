// G18: random sequences from fixed seeds, the same on both sides. The panel is
// taken after every step and checked against the generator's model; at the end
// no report may be lost or doubled, and each goes to the orchestrator.
import { generate, scriptsFor } from "../lib/random.mjs";
import { inGroup, project } from "./util.mjs";

/** The seeds: 50 by default; `AB_SEEDS=1,2,3` or `AB_SEEDS=1-10` picks others. */
export function seeds() {
  const given = process.env.AB_SEEDS;
  if (given === undefined) return Array.from({ length: 50 }, (_, n) => n + 1);
  return given.split(",").flatMap((part) => {
    const [from, to] = part.split("-").map(Number);
    return to === undefined ? [from] : Array.from({ length: to - from + 1 }, (_, n) => from + n);
  });
}

const LENGTH = Number(process.env.AB_STEPS ?? 30);

/** Whether the panel shows each thread in the group the model says. */
const matches = (panel, groups) =>
  Object.entries(groups).every(([name, group]) => inGroup(panel, group).includes(name));

/** Runs one action of a sequence through the driver. */
async function step(ctx, action) {
  const { d, m } = ctx;
  switch (action.do) {
    case "start":
      await d.tell(`Start ${action.name}.`);
      await m.held(action.name);
      break;
    case "finish": {
      const before = ctx.received().filter((e) => e.kind === "report" && e.from === action.name).length;
      m.open(action.name);
      await ctx.untilReceived((v) => v.reports().filter((e) => e.from === action.name).length > before, `${action.name}'s report`);
      m.shut(action.name);
      break;
    }
    case "stop":
      await d.stop(action.name);
      break;
    case "write":
      await d.write(action.name, action.text);
      await m.held(action.name, 1);
      break;
    case "resolve":
      await d.resolve(action.name);
      break;
    case "reopen":
      await d.reopen(action.name);
      break;
    case "tell":
      await d.tell(action.text);
      break;
    case "instructions":
      await d.setInstructions(action.text);
      break;
    default:
      throw new Error(`no action ${action.do}`);
  }
}

/** The case of one seed. */
export function seedCase(seed) {
  const actions = generate(seed, LENGTH);
  return {
    id: `G18-${seed}`,
    title: `Random sequence from seed ${seed}: ${actions.map((a) => a.do + (a.name ? ` ${a.name}` : "")).join(", ")}`,
    actions,
    model: () => scriptsFor(actions),
    async run(ctx) {
      const { d, m } = ctx;
      await project(ctx);
      ctx.note({ type: "fact", name: "sequence", value: actions.map(({ expect, ...a }) => a) });
      for (const [at, action] of actions.entries()) {
        await step(ctx, action);
        const panel = await d.until((p) => matches(p, action.expect.groups), `step ${at + 1} (${action.do} ${action.name ?? ""}) to show`, 60_000).catch(
          async (error) => {
            ctx.note({ type: "fact", name: `mismatch-${at + 1}`, value: String(error.message).slice(0, 600) });
            return d.panel();
          },
        );
        ctx.cpWith(`step-${at + 1}`, panel);
      }
      await m.quiet(2000);
    },
    check(v, t) {
      for (const e of v.entries.filter((x) => x.type === "fact" && x.name.startsWith("mismatch-"))) t.ok(false, `the panel after ${e.name.slice(9)}: ${e.value}`, ["clear"]);
      const last = actions.at(-1).expect.reports;
      const reports = v.reports();
      for (const [name, count] of Object.entries(last)) {
        t.equal(reports.filter((r) => r.from === name).length, count, `${name}: no report lost or doubled`, ["exact", "complete", "correct"]);
      }
      const runs = new Set();
      for (const r of reports.filter((x) => x.outcome === "answered")) {
        t.ok(!runs.has(r.text), `the report "${r.text}" once`, ["exact", "complete", "correct"]);
        runs.add(r.text);
      }
      t.equal(v.received().filter((e) => e.kind === "report" && e.to !== "main").length, 0, "every report to the orchestrator", ["complete", "correct"]);
    },
  };
}

export default seeds().map(seedCase);
