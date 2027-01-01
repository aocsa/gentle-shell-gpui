// One run of one case on one side, as a list of entries:
//
//   received { to, kind: person|task|heard|report|news|pull|answer, from, outcome?, text }
//   refused  { by, action, text }
//   result   { by, action, result }     what a call that makes something answered (worktrees)
//   panel    { at, groups: [{ group, threads: [{ name, line, steps, question, unread, pulls, machine, quiet }] }], amber, badge }
//   chat     { lines }
//   disk     { worktrees, branches, files, checkout_clean }
//
// `received` and `refused` come from the requests the scripted model got; the
// rest from what the side shows and what is on disk, at checkpoints the case names.

/**
 * Every request of a run as entries, through the side's `entriesOfMessage`:
 * for each conversation only the messages that are new since its last request.
 */
export function entriesFromRequests(records, entriesOfMessage, extra) {
  const seen = new Map();
  const entries = [];
  // The news marks each conversation was given so far.
  const marks = new Map();
  const markIn = (record) =>
    (record.body.messages ?? [])
      .filter((m) => m.role === "system")
      .map((m) => (typeof m.content === "string" ? m.content : JSON.stringify(m.content)))
      .join("\n")
      .match(/News always begins with (\[Projects [^\]\s]+\])/)?.[1];
  for (let record of records) {
    const to = record.conv;
    if (to === "aux") continue;
    const mark = markIn(record);
    if (mark) marks.set(to, [...new Set([...(marks.get(to) ?? []), mark])]);
    record = { ...record, marks: marks.get(to) ?? [] };
    const messages = (record.body.messages ?? []).filter((message) => message.role !== "system");
    const flat = messages.map((message) => JSON.stringify([message.role, message.content]));
    const before = seen.get(to) ?? [];
    let same = 0;
    while (same < before.length && same < flat.length && before[same] === flat[same]) same += 1;
    let from = same;
    if (same < before.length) {
      // History was rewritten (a compaction, news put into a message): only what wasn't there before counts.
      const known = new Set(before);
      from = flat.findIndex((one, at) => at >= 0 && !known.has(one));
      if (from === -1) from = flat.length;
    }
    seen.set(to, flat);
    for (const message of messages.slice(from)) {
      if (message.role === "assistant") continue;
      for (const entry of entriesOfMessage(to, message, record, extra)) entries.push({ ...entry, n: record.n });
    }
  }
  return entries;
}

/** A trace being written: entries in the order they were taken. */
export function newTrace(caseId, side) {
  const entries = [];
  return {
    caseId,
    side,
    entries,
    add: (entry) => entries.push(entry),
    panel: (at, panel) => entries.push({ type: "panel", at, ...shapePanel(panel) }),
    chat: (lines) => entries.push({ type: "chat", lines }),
    disk: (disk) => entries.push({ type: "disk", ...disk }),
    toJSON: () => ({ case: caseId, side, entries }),
  };
}

/** The panel as the trace keeps it: only the fields that are compared. */
export function shapePanel(panel) {
  if (panel === null || panel === undefined) return { groups: [], amber: [], badge: null };
  return {
    groups: panel.groups
      .filter(({ threads }) => threads.length > 0)
      .map(({ group, threads }) => ({
        group,
        threads: threads.map((thread) => ({
          name: thread.name,
          line: thread.line ?? "",
          steps: thread.steps ?? null,
          question: thread.question ?? null,
          questions: thread.questions ?? (thread.question ? 1 : 0),
          more_questions: thread.more_questions ?? null,
          unread: thread.unread === true,
          pulls: thread.pulls ?? [],
          machine: thread.machine ?? null,
          quiet: thread.quiet ?? null,
        })),
      })),
    amber: panel.amber ?? [],
    badge: panel.badge ?? null,
    artifacts: panel.artifacts ?? [],
  };
}

/** Helpers a case's own assertions read the trace with. */
export function view(trace) {
  const entries = Array.isArray(trace) ? trace : trace.entries;
  const received = (to, kind) => entries.filter((e) => e.type === "received" && (to === undefined || e.to === to) && (kind === undefined || e.kind === kind));
  return {
    entries,
    received,
    refused: (by) => entries.filter((e) => e.type === "refused" && (by === undefined || e.by === by)),
    results: (by, action) => entries.filter((e) => e.type === "result" && (by === undefined || e.by === by) && (action === undefined || e.action === action)),
    panel: (at) => entries.find((e) => e.type === "panel" && e.at === at),
    panels: () => entries.filter((e) => e.type === "panel"),
    chat: () => entries.filter((e) => e.type === "chat").at(-1)?.lines ?? [],
    disk: () => entries.filter((e) => e.type === "disk").at(-1),
    /** The group a thread stands in at checkpoint `at`; none when it isn't listed. */
    groupOf: (at, name) =>
      entries.find((e) => e.type === "panel" && e.at === at)?.groups.find((g) => g.threads.some((t) => t.name === name))?.group ?? null,
    thread: (at, name) =>
      entries.find((e) => e.type === "panel" && e.at === at)?.groups.flatMap((g) => g.threads).find((t) => t.name === name) ?? null,
    reports: (to = "main") => received(to, "report"),
  };
}
