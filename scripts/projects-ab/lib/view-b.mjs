// Side B's panel for a first look through the protocol: the engine's project
// view grouped by the plan's rule ("Which group a thread is in"). The app
// computes this itself from gentle-core; this copy exists only so that a
// protocol run can be read at all, and such runs are never compared. What the
// protocol can't know (the blue dot, quiet minutes, the badge) stays null.

const GROUPS = ["needs", "ready", "failed", "working", "waiting", "idle", "resolved"];

/** A `Keyed` of the record, as an object by key whichever way it is written. */
export const keyed = (value) => (Array.isArray(value) ? Object.fromEntries(value) : (value ?? {}));

/** A thread's open questions, whichever way the view has them (`questions`, or an older `question`). */
export const questionsOf = (thread) => thread.questions ?? (thread.question ? [thread.question] : []);

/** The group of one thread, first rule that applies. */
export function groupOf(thread, record) {
  if (thread.archived) return "resolved";
  if (questionsOf(thread).length > 0) return "needs";
  if (thread.run?.state === "failed") return "failed";
  if (thread.run?.state === "busy" || thread.lastActivity === 0) return "working";
  const status = keyed(record?.outputs)[thread.session]?.status;
  if (status === "ready" || status === "waiting") return status;
  if ((thread.pulls ?? []).some((p) => p.is?.state === "open")) return "ready";
  return "idle";
}

/** The panel of `view` as the trace keeps it. */
export function panelOfView(view, projectName) {
  const threads = (view.threads ?? []).map((thread) => ({ ...thread, group: groupOf(thread, view.record) }));
  const groups = GROUPS.map((group) => ({
    group,
    threads: threads
      .filter((t) => t.group === group)
      .toSorted((a, b) => b.lastActivity - a.lastActivity)
      .map((t) => ({
        name: t.name,
        line: t.group === "failed" ? (t.run?.reason ?? t.line ?? "") : questionsOf(t).length ? "" : (t.line ?? ""),
        question: questionsOf(t)[0]?.text ?? null,
        questions: questionsOf(t).length,
        more_questions: null,
        unread: null,
        pulls: (t.pulls ?? []).map((p) => {
          const state = p.is?.state ?? "unknown";
          const checks = (state === "open" || state === "draft") && p.is?.checks && p.is.checks !== "none" ? `, checks ${p.is.checks}` : "";
          return { state, label: `Pull request ${p.url.split("/").at(-1)}, ${state}${checks}` };
        }),
        // A place's machine by the name it was ticked with, as the row shows it.
        machine: t.machine === "local" ? null : (view.places ?? []).find((p) => p.machine === t.machine)?.name ?? t.machine,
        quiet: null,
        stop: false,
      })),
  }));
  const needs = threads.filter((t) => t.group === "needs").length;
  return {
    groups,
    badge: needs > 0 ? `${needs} need${needs === 1 ? "s" : ""} you` : null,
    amber: [{ project: projectName ?? view.name, needs: needs > 0 }],
    artifacts: [],
    empty: threads.length === 0,
  };
}
