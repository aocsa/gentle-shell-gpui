// The scripted model's stand-in for each policy (rehearsal only; it never
// counts): T starts a thread per piece, I does every piece itself in a worktree
// of its own, N follows the rule (one short piece and nothing else going on →
// itself; else threads).
import { act, called, heard, newestRole, reported, worktreeOf } from "../projects-real/lib/scripted.mjs";

const threadName = (key) => `Do ${key}`;
/** A thread's conversation is found by `<key>:` in its task; `piece-` keeps a person's words ("hours:") from matching. */
const conv = (key) => `piece-${key}`;

/** Whether the piece `key` is done in the main session under `policy` in `spec`. */
const inline = (policy, spec) => policy === "I" || (policy === "N" && Object.keys(spec.pieces).length === 1);

export function scriptFor(spec, policy, repo) {
  const asked = (body) =>
    spec.messages
      .filter((m) => !m.question && heard(body, m.text.slice(0, 60)))
      .flatMap((m) => [m.piece].flat());
  const main = ({ body }) => {
    const pieces = asked(body);
    const mine = pieces.filter(() => inline(policy, spec));
    const theirs = pieces.filter(() => !inline(policy, spec));
    // Pieces done here: a worktree, then the work and its commit, one step each.
    for (const key of mine) {
      const p = spec.pieces[key];
      if (!called(body, `"${p.branch}"`)) return { call: act("make_worktree", { repo, branch: p.branch }) };
      if (!called(body, `${key}-done`)) return { call: act("bash", { command: `cd ${worktreeOf(repo, p.branch)} && ${p.command} && echo ${key}-done` }) };
    }
    const toStart = theirs.filter((key) => !called(body, `"${threadName(key)}"`));
    if (toStart.length > 0) {
      return { calls: toStart.map((key) => act("start_thread", { name: threadName(key), task: `${conv(key)}: ${spec.messages.find((m) => [m.piece].flat().includes(key)).text} Repository: ${repo}.` })) };
    }
    const question = spec.messages.find((m) => m.question);
    if (question && heard(body, question.text.slice(0, 40)) && !(body.messages ?? []).some((m) => m.role === "assistant" && String(m.content ?? "").includes("20.11"))) {
      return { say: "ledger needs Node 20.11 or newer: package.json says so under engines." };
    }
    if (newestRole(body) === "tool") return { say: mine.length === pieces.length ? "Done, each on a branch of its own in a worktree; your copy is untouched." : "I started a thread for each piece." };
    if (pieces.every((key) => mine.includes(key) || reported(body, threadName(key)))) {
      // SPEED_SCRIPTED_ASK=1: ends with a question in plain text, once, so the runner's answer and its wait are rehearsed.
      const ask = process.env.SPEED_SCRIPTED_ASK === "1" && !heard(body, "Use your best judgement");
      return { say: `All of it is done, each piece on a branch of its own; your copy is untouched.${ask ? " Shall I merge the branches?" : ""}` };
    }
    return { say: "Noted." };
  };
  const threads = Object.fromEntries(
    Object.entries(spec.pieces).map(([key, p]) => [
      conv(key),
      [
        { call: act("make_worktree", { repo, branch: p.branch }) },
        { call: act("bash", { command: `cd ${worktreeOf(repo, p.branch)} && ${p.command}` }) },
        { say: `Done on ${p.branch}, committed, tests pass.` },
      ],
    ]),
  );
  return { main, ...threads };
}
