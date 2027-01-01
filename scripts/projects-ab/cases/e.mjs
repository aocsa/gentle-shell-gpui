// E. Pull requests, against the fake gh.
import { join } from "node:path";
import { act, inGroup, project, replies, reports, rowOf, start } from "./util.mjs";

const URL = (n) => `https://github.com/acme/sample/pull/${n}`;
const sha = (n) => `${String(n).repeat(7).slice(0, 7)}${"0".repeat(33)}`;

/** A thread that opens a pull request on its own branch (`draft`: as a draft), then rests. */
const opener = (repo, worktrees, branch, { draft = false } = {}) => [
  { call: act("make_worktree", { repo: repo.work, branch }) },
  {
    call: act("bash", {
      command: `cd ${join(worktrees, "sample", branch)} && git commit --allow-empty -qm '${branch}' && git push -q origin ${branch} && gh pr create --fill${draft ? " --draft" : ""}`,
    }),
  },
  { say: `Opened a pull request for ${branch}.` },
  ...replies(12, "Dealt with it"),
];

/** Waits `n` rounds of the pull request watch. */
const rounds = (ctx, n) => new Promise((done) => setTimeout(done, n * 1000 + 500));

const pulls = (v, to = "alpha") => v.received(to, "pull");

export default [
  {
    id: "E1",
    title: "A thread opens a pull request, and another opens a draft",
    model: ({ repo, worktrees }) => ({
      main: [{ calls: [start("Alpha"), start("Beta")] }, { say: "Started two." }, ...replies(6)],
      alpha: opener(repo, worktrees, "e1-open"),
      // After Alpha's, so that the numbers are the same on both sides.
      beta: opener(repo, worktrees, "e1-draft", { draft: true }).map((step, at) => (at === 1 ? { ...step, gate: "after-alpha" } : step)),
    }),
    async run(ctx) {
      const { d, gh } = ctx;
      await project(ctx);
      await d.tell("Open pull requests.");
      await ctx.poll(() => gh.urls().length === 1, "Alpha's pull request");
      ctx.m.open("after-alpha");
      await reports(ctx, 2);
      await ctx.poll(() => gh.urls().length === 2, "two pull requests on GitHub");
      for (const url of gh.urls()) gh.pull(url, { statusCheckRollup: [{ conclusion: "SUCCESS" }] });
      // Both shown, and the open one with its checks: each pull request is read on its own, so the draft's checks
      // may come first.
      await d.until((p) => rowOf(p, "Beta")?.pulls.length && /passed/i.test(rowOf(p, "Alpha")?.pulls[0]?.label ?? ""), "both shown, Alpha with checks");
      await ctx.cp("opened");
      await ctx.shot("opened");
    },
    check(v, t) {
      const p = v.panel("opened");
      t.equal(rowOf(p, "Alpha")?.pulls.map((x) => x.state), ["open"], "the first open", ["correct"]);
      t.equal(rowOf(p, "Beta")?.pulls.map((x) => x.state), ["draft"], "the second a draft", ["correct"]);
      t.match(rowOf(p, "Alpha")?.pulls[0]?.label, /\d+.*passed/i, "its number and checks", ["correct"]);
      t.equal(inGroup(p, "ready"), ["Alpha"], "only the first is ready for review", ["correct"]);
    },
  },
  {
    id: "E2",
    title: "Checks fail six times, on new commits",
    model: ({ repo, worktrees }) => ({ main: [{ call: start("Alpha") }, { say: "Alpha is on it." }, ...replies(12)], alpha: opener(repo, worktrees, "e2") }),
    async run(ctx) {
      const { d, gh } = ctx;
      await project(ctx);
      await d.tell("Open a pull request.");
      await reports(ctx, 1);
      await ctx.poll(() => gh.urls().length === 1, "the pull request");
      for (let n = 1; n <= 6; n++) {
        gh.pull(URL(7), { headRefOid: sha(n), statusCheckRollup: [{ conclusion: "FAILURE" }] });
        if (n <= 5) await ctx.untilReceived((v) => pulls(v).length === n, `notice ${n}`);
        else await rounds(ctx, 5);
      }
      await ctx.m.quiet();
      // What a person sees in the thread's own conversation: the news of the failed checks, its answers.
      ctx.note({ type: "threadchat", of: "Alpha", lines: await d.threadChat("Alpha") });
    },
    check(v, t) {
      const news = pulls(v);
      t.equal(news.length, 5, "five notices", ["complete"]);
      t.match(news[4]?.text, /notice 5 of 5 .* the last one/, "the fifth says it is the last", ["clear"]);
      t.noMatch(news[3]?.text, /the last one/, "the fourth doesn't", ["complete"]);
      t.match(news[0]?.text, /Checks failed on your pull request/, "what failed", ["correct"]);
    },
  },
  {
    id: "E3",
    title: "The branch conflicts, and stays that way",
    model: ({ repo, worktrees }) => ({ main: [{ call: start("Alpha") }, { say: "Alpha is on it." }, ...replies(8)], alpha: opener(repo, worktrees, "e3") }),
    async run(ctx) {
      const { d, gh } = ctx;
      await project(ctx);
      await d.tell("Open a pull request.");
      await reports(ctx, 1);
      await ctx.poll(() => gh.urls().length === 1, "the pull request");
      gh.pull(URL(7), { headRefOid: sha(1), mergeable: "CONFLICTING" });
      await ctx.untilReceived((v) => pulls(v).length === 1, "the notice");
      await rounds(ctx, 5);
      await ctx.m.quiet();
    },
    check(v, t) {
      t.equal(pulls(v).length, 1, "one notice for that commit", ["correct"]);
      t.match(pulls(v)[0]?.text, /conflicts with its base branch/, "it says so", ["clear"]);
    },
  },
  {
    id: "E4",
    title: "Comments by a maintainer, the author and a stranger",
    model: ({ repo, worktrees }) => ({ main: [{ call: start("Alpha") }, { say: "Alpha is on it." }, ...replies(8)], alpha: opener(repo, worktrees, "e4") }),
    async run(ctx) {
      const { d, gh } = ctx;
      await project(ctx);
      await d.tell("Open a pull request.");
      await reports(ctx, 1);
      await ctx.poll(() => gh.urls().length === 1, "the pull request");
      gh.set({ permissions: { mo: "write", stranger: "read" } });
      const word = (login, authorAssociation, createdAt, body) => ({ author: { login }, authorAssociation, createdAt, body });
      gh.pull(URL(7), {
        comments: [word("maya", "OWNER", "2026-01-01T10:00:00Z", "AUTHOR-WORDS"), word("stranger", "NONE", "2026-01-01T11:00:00Z", "STRANGER-WORDS")],
      });
      await rounds(ctx, 5);
      ctx.note({ type: "fact", name: "before-maintainer", value: ctx.received().filter((e) => e.kind === "pull").length });
      gh.pull(URL(7), {
        comments: [
          word("maya", "OWNER", "2026-01-01T10:00:00Z", "AUTHOR-WORDS"),
          word("stranger", "NONE", "2026-01-01T11:00:00Z", "STRANGER-WORDS"),
          word("mo", "MEMBER", "2026-01-01T12:00:00Z", "MAINTAINER-SECRET-WORDS"),
        ],
      });
      await ctx.untilReceived((v) => pulls(v).length === 1, "the maintainer's notice");
      await rounds(ctx, 3);
      await ctx.m.quiet();
    },
    check(v, t) {
      t.equal(v.entries.find((e) => e.name === "before-maintainer")?.value, 0, "the author's and the stranger's wake nobody", ["correct"]);
      t.equal(pulls(v).length, 1, "only the maintainer's wakes the thread", ["correct"]);
      t.match(pulls(v)[0]?.text, /mo reviewed or commented/, "it names who", ["clear"]);
      t.noMatch(JSON.stringify(v.received()), /SECRET-WORDS|STRANGER-WORDS|AUTHOR-WORDS/, "the comment's text isn't passed on", ["safe", "exact"]);
    },
  },
  {
    id: "E5",
    title: "Merge it, close it, turn following off, sign out of gh",
    watchMs: 1000,
    model: ({ repo, worktrees }) => ({
      main: [{ calls: [start("Alpha"), start("Beta"), start("Gamma")] }, { say: "Started three." }, ...replies(8)],
      // One after the other, so that the numbers and the reports come in one order on both sides.
      alpha: opener(repo, worktrees, "e5-a"),
      beta: opener(repo, worktrees, "e5-b").map((step, at) => (at === 1 ? { ...step, gate: "b-pr" } : step)),
      gamma: opener(repo, worktrees, "e5-c").map((step, at) => (at === 1 ? { ...step, gate: "c-pr" } : step)),
    }),
    async run(ctx) {
      const { d, gh } = ctx;
      await project(ctx);
      await d.tell("Open three pull requests.");
      await reports(ctx, 1);
      ctx.m.open("b-pr");
      await reports(ctx, 2);
      ctx.m.open("c-pr");
      await reports(ctx, 3);
      await ctx.poll(() => gh.urls().length === 3, "three pull requests");
      // Each tied to its thread by its branch.
      const [merged, closed, open] = ["e5-a", "e5-b", "e5-c"].map((branch) => gh.urlOf(branch));
      const views = (url) => gh.calls().filter((c) => c.args[0] === "pr" && c.args[1] === "view" && c.args[2] === url).length;
      const window = async (name) => {
        const before = Object.fromEntries([merged, closed, open].map((u) => [u, views(u)]));
        await rounds(ctx, 5);
        ctx.note({ type: "fact", name, value: [merged, closed, open].map((u) => views(u) - before[u]) });
      };
      gh.pull(merged, { state: "MERGED" });
      gh.pull(closed, { state: "CLOSED" });
      await rounds(ctx, 3);
      await window("after-merge-close");
      gh.set({ signedIn: false });
      await window("signed-out");
      gh.set({ signedIn: true });
      await window("signed-in-again");
      await d.setFollow(false);
      gh.pull(open, { headRefOid: sha(3), statusCheckRollup: [{ conclusion: "FAILURE" }] });
      await window("following-off");
      await ctx.cp("end-state");
    },
    check(v, t) {
      const fact = (name) => v.entries.find((e) => e.name === name)?.value ?? [];
      t.equal(fact("after-merge-close").slice(0, 2), [0, 0], "merged and closed are followed no more", ["correct"]);
      t.atLeast(fact("after-merge-close")[2], 1, "the open one still is", ["correct"]);
      t.equal(fact("signed-out"), [0, 0, 0], "nothing is read while signed out", ["correct"]);
      t.atLeast(fact("signed-in-again")[2], 1, "it goes on once signed in", ["exact"]);
      t.equal(v.received(undefined, "pull").length, 0, "following off: the failed check wakes nobody", ["correct"]);
    },
  },
];
