// How a scripted step's neutral actions become each host's real tool calls.
// Copied in small from scripts/projects-ab/lib/host-a.mjs and host-b.mjs (that
// harness changes on its own; this one keeps what it needs).

/** Side A: Pi Roam's tools, reached through code mode. */
const ACTIONS_A = {
  start_thread: (a) => ["pi__subagents__tools__spawn", { name: a.name, task: a.task }],
  message_thread: (a) => ["pi__subagents__tools__send", { to: a.to, message: a.message }],
  ask: (a) => ["pi__things__workspace__ask", { question: a.question, ...(a.choices ? { choices: a.choices } : {}) }],
  make_worktree: (a) => ["benv__projects__project__make_worktree", a],
  bash: (a) => ["bash", { command: a.command }],
};

/** The code-mode script for one turn's calls, run in order. */
function scriptA(calls) {
  const runs = calls.map((call) => {
    const map = ACTIONS_A[call.action];
    if (map === undefined) throw new Error(`side A has no action ${call.action}`);
    const [tool, args] = map(call.args ?? {});
    return `run(${JSON.stringify(call.action)}, () => tools[${JSON.stringify(tool)}](${JSON.stringify(args)}))`;
  });
  return [
    "const run = async (action, go) => { try { const result = await go(); return { action, ok: true, result }; } catch (error) { return { action, ok: false, error: String(error?.message ?? error) }; } };",
    "const ab = [];",
    ...runs.map((one) => `ab.push(await ${one});`),
    "return JSON.stringify({ ab });",
  ].join("\n");
}

export const adapterA = {
  side: "a",
  toCalls: (calls) => [{ name: "codemode", arguments: { code: scriptA(calls) } }],
};

/** Side B: our `project_*` tools and `bash`, one native call each. */
const ACTIONS_B = {
  start_thread: (a) => ["project_start_thread", { name: a.name, task: a.task }],
  message_thread: (a) => ["project_message_thread", { to: a.to, message: a.message }],
  ask: (a) => ["project_ask", { question: a.question, ...(a.choices ? { choices: a.choices } : {}) }],
  make_worktree: (a) => ["project_make_worktree", a],
  bash: (a) => ["bash", { command: a.command }],
};

export const adapterB = {
  side: "b",
  toCalls: (calls) =>
    calls.map((call) => {
      const map = ACTIONS_B[call.action];
      if (map === undefined) throw new Error(`side B has no action ${call.action}`);
      const [name, args] = map(call.args ?? {});
      return { name, arguments: args };
    }),
};
