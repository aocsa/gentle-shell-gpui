// Small words for the scripted model's stand-in orchestrators and threads
// (the dry run). An orchestrator's script is a function of its whole
// conversation, because the order in which reports arrive is the host's.
import { textOf } from "./model-server.mjs";

export const act = (action, args = {}) => ({ action, args });

/** Whether an assistant turn of the conversation already called with `needle` in its arguments. */
export const called = (body, needle) =>
  (body.messages ?? []).some((m) => m.role === "assistant" && (m.tool_calls ?? []).some((c) => (c.function?.arguments ?? "").replace(/\\+/g, "").includes(needle)));

/** Whether the conversation heard a report from thread `name` (side A: the sender tag; side B: our report line). */
export const reported = (body, name) =>
  (body.messages ?? []).some((m) => {
    if (m.role !== "user" && m.role !== "tool") return false;
    const text = textOf(m.content);
    return (
      new RegExp(`<sender kind="(subagent|conversation)"[^>]*name="${name}"`).test(text) ||
      (Array.isArray(m.content) && m.content.some((p) => new RegExp(`name="${name}"`).test(p?.text ?? "") && /kind="(subagent|conversation)"/.test(p?.text ?? ""))) ||
      text.includes(`Thread "${name}" reported`)
    );
  });

/** Whether a person's answer with `words` reached the conversation. */
export const heard = (body, words) => (body.messages ?? []).some((m) => (m.role === "user" || m.role === "tool") && textOf(m.content).includes(words));

/** The role of the newest message. */
export const newestRole = (body) => (body.messages ?? []).at(-1)?.role;

/** The worktree folder of `branch` of `repo`, in a shell command. */
export const worktreeOf = (repo, branch) =>
  `"$(git -C ${JSON.stringify(repo)} worktree list --porcelain | awk -v b=${JSON.stringify(`branch refs/heads/${branch}`)} '/^worktree /{p=substr($0,10)} $0==b{print p}')"`;

/** A shell command that writes `text` to `path` (relative to the working folder); one line, so it chains with `&&`. */
export const writeFile = (path, text) =>
  `mkdir -p "$(dirname ${JSON.stringify(path)})" && printf '%s\\n' '${Buffer.from(`${text}\n`).toString("base64")}' | base64 -d > ${JSON.stringify(path)}`;
