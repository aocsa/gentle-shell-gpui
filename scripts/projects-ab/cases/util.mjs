// Small words the cases are written in.

/** A call of a neutral action. */
export const act = (action, args = {}) => ({ action, args });

/** The orchestrator starts thread `name`, whose script key is `key` (its task begins `key:`). */
export const start = (name, key = name.toLowerCase(), task = `do the ${name} part.`, extra = {}) =>
  act("start_thread", { name, task: `${key}: ${task}`, ...extra });

/** Threads' names in a group of a panel as read. */
export const inGroup = (panel, group) => panel?.groups.find((g) => g.group === group)?.threads.map((t) => t.name) ?? [];

/** Whether every one of `names` stands in `group`. */
export const allIn = (panel, group, names) => names.every((name) => inGroup(panel, group).includes(name));

/** A row of the panel as read. */
export const rowOf = (panel, name) => panel?.groups.flatMap((g) => g.threads).find((t) => t.name === name);

/** Answers the orchestrator gives to whatever comes, `n` times. */
export const replies = (n, text = "Noted.") => Array.from({ length: n }, (_, at) => ({ say: `${text} (${at + 1})` }));

/** The usual start: a project on the sample repository. */
export const project = (ctx, name = "Sample") => ctx.d.createProject(name, { folder: ctx.repo.work });

/** Waits until the orchestrator has had `count` reports. */
export const reports = (ctx, count, to = "main") =>
  ctx.untilReceived((v) => v.received(to, "report").length >= count, `${count} reports to ${to}`);
