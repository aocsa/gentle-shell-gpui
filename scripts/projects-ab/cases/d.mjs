// D. Code: worktrees.
import { execFileSync } from "node:child_process";
import { join } from "node:path";
import { seedRepository } from "../lib/github.mjs";
import { act, project, replies, reports, start } from "./util.mjs";

const worktree = (repo, branch) => act("make_worktree", { repo, branch });
/** Where the original puts a worktree: the case scripts name it, the trace evens it out. */
const treeOf = (worktrees, branch) => join(worktrees, "sample", branch.replaceAll("/", "-"));

export default [
  {
    id: "D1",
    title: "Make a worktree, then another with the same branch name",
    model: ({ repo }) => ({
      // By what the person says: a report's turn never takes the next start (that would race the person's words).
      main: {
        rules: [
          { when: "Alpha first", step: { call: start("Alpha") } },
          { when: "Now Beta and Gamma", step: { calls: [start("Beta"), start("Gamma")] } },
        ],
        otherwise: { say: "Noted." },
      },
      alpha: [{ call: worktree(repo.work, "feature/login") }, { say: "Alpha has its worktree." }],
      // Another branch whose folder is taken: numbered. The same branch again: refused by git.
      beta: [{ call: worktree(repo.work, "feature-login") }, { say: "Beta has its worktree." }],
      gamma: [{ gate: "after-beta", call: worktree(repo.work, "feature/login") }, { say: "Gamma tried." }],
    }),
    async run(ctx) {
      const { d } = ctx;
      await project(ctx);
      await d.tell("Alpha first.");
      await reports(ctx, 1);
      await d.tell("Now Beta and Gamma.");
      await ctx.untilReceived((v) => v.results("beta").length === 1, "Beta's worktree");
      ctx.m.open("after-beta");
      await reports(ctx, 3);
      await ctx.m.quiet();
    },
    check(v, t) {
      t.match(v.refused("gamma")[0]?.text, /already exists/, "the same branch again is refused", ["correct"]);
      const made = v.results(undefined, "make_worktree").map((e) => e.result);
      t.equal(made.length, 2, "two worktrees made", ["complete", "correct"]);
      t.match(JSON.stringify(made[0]), /<worktrees>\/sample\/feature-login\b(?!-)/, "the layout: <root>/<repository>/<branch with - for />", ["correct"]);
      t.match(JSON.stringify(made[1]), /<worktrees>\/sample\/feature-login-2/, "the second folder numbered", ["correct"]);
      const disk = v.disk();
      t.equal(disk?.worktrees.length, 2, "both are worktrees of the repository", ["complete", "correct"]);
      t.ok(disk?.branches.includes("feature/login") && disk?.branches.includes("feature-login"), "both branches", ["complete", "correct"]);
      t.ok(disk?.checkout_clean, "your copy untouched", ["safe"]);
    },
  },
  {
    id: "D2",
    title: "Name a repository that isn't on the machine",
    setup: ({ dir, env }) => seedRepository(dir, env, "acme/other"),
    model: () => ({
      main: {
        rules: [
          { when: "Alpha first", step: { call: start("Alpha") } },
          { when: "Now Beta", step: { call: start("Beta") } },
        ],
        otherwise: { say: "Noted." },
      },
      alpha: [{ call: worktree("https://github.com/acme/other", "try-one") }, { say: "Alpha has it." }],
      beta: [{ call: worktree("https://github.com/acme/other", "try-two") }, { say: "Beta has it." }],
    }),
    async run(ctx) {
      const { d } = ctx;
      await project(ctx);
      await d.tell("Alpha first.");
      await reports(ctx, 1);
      await d.tell("Now Beta.");
      await reports(ctx, 2);
      await ctx.m.quiet();
      const clones = execFileSync("sh", ["-c", `ls -1 "${ctx.worktrees}/.clones" 2>/dev/null || true`], { encoding: "utf8" }).trim().split("\n").filter(Boolean);
      ctx.note({ type: "fact", name: "clones", value: clones });
    },
    check(v, t) {
      t.equal(v.refused(), [], "nothing refused", ["correct"]);
      t.equal(v.results(undefined, "make_worktree").length, 2, "two worktrees", ["complete", "correct"]);
      t.equal(v.entries.find((e) => e.name === "clones")?.value, ["acme-other"], "cloned once, found again the next time", ["exact", "complete", "correct"]);
    },
  },
  {
    id: "D3",
    unordered: ["main"],
    title: "Two threads edit the same file at once",
    model: ({ repo, home, worktrees }) => {
      // Two steps: a host may run the calls of one turn at once (ours does), and the edit needs the worktree.
      const edit = (branch, text) => [
        { call: worktree(repo.work, branch) },
        {
          call: act("bash", { command: `cd ${treeOf(worktrees, branch)} && echo '${text}' >> src/app.js && git commit -qam '${text}' && git log --oneline -1 >/dev/null` }),
          gate: "together",
        },
      ];
      return {
        main: [{ calls: [start("Alpha"), start("Beta")] }, { say: "Started two." }, ...replies(4)],
        alpha: [...edit("alpha-edit", "// alpha"), { say: "Alpha edited." }],
        beta: [...edit("beta-edit", "// beta"), { say: "Beta edited." }],
      };
    },
    async run(ctx) {
      const { d, m } = ctx;
      await project(ctx);
      await d.tell("Both edit app.js.");
      await m.held("together", 2);
      m.open("together");
      await reports(ctx, 2);
      await m.quiet();
      const log = (branch) => execFileSync("git", ["log", "--format=%s", "-1", branch], { cwd: ctx.repo.work, env: ctx.env, encoding: "utf8" }).trim();
      ctx.note({ type: "fact", name: "heads", value: { alpha: log("alpha-edit"), beta: log("beta-edit"), main: log("main") } });
    },
    check(v, t) {
      t.equal(v.refused(), [], "nothing refused", ["correct"]);
      t.equal(v.entries.find((e) => e.name === "heads")?.value, { alpha: "// alpha", beta: "// beta", main: "Second" }, "each on its own branch", ["complete", "correct"]);
      t.ok(v.disk()?.checkout_clean, "your copy untouched", ["safe"]);
    },
  },
  {
    id: "D4",
    title: "Remove one with uncommitted work, with an ignored file (local-settings.conf), with only node_modules, and one made by hand",
    model: ({ repo, home, worktrees }) => {
      const tree = (branch) => treeOf(worktrees, branch);
      return {
        main: [{ call: start("Alpha") }, { say: "Alpha is on it." }, ...replies(4)],
        alpha: [
          { calls: ["dirty", "secret", "deps"].map((branch) => worktree(repo.work, branch)) },
          {
            calls: [
              act("bash", { command: `echo change >> ${tree("dirty")}/README.md` }),
              act("bash", { command: `echo colour=blue > ${tree("secret")}/local-settings.conf` }),
              act("bash", { command: `mkdir -p ${tree("deps")}/node_modules/x && echo 1 > ${tree("deps")}/node_modules/x/i.js` }),
              act("bash", { command: `cd ${repo.work} && git worktree add -q -b by-hand ${home}/by-hand` }),
            ],
          },
          {
            calls: [tree("dirty"), tree("secret"), tree("deps"), `${home}/by-hand`].map((folder) => act("remove_worktree", { folder })),
          },
          { say: "Tried all four." },
        ],
      };
    },
    async run(ctx) {
      await project(ctx);
      await ctx.d.tell("Clean up.");
      await reports(ctx, 1);
      await ctx.m.quiet();
    },
    check(v, t) {
      const refused = v.refused("alpha").filter((r) => r.action === "remove_worktree");
      t.equal(refused.length, 3, "three refused", ["safe"]);
      t.equal(v.results("alpha", "remove_worktree").length, 1, "one removed", ["correct"]);
      const disk = v.disk();
      for (const branch of ["dirty", "secret", "deps", "by-hand"]) t.ok(disk?.branches.includes(branch), `branch ${branch} stays`, ["correct"]);
      t.equal(disk?.worktrees.map((w) => w.branch).sort(), ["by-hand", "dirty", "secret"], "the one with only node_modules went", ["correct"]);
    },
  },
];
