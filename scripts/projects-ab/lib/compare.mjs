// Compares two normalised traces of one case, section by section. Every
// difference is a gap unless a rule of `differences.mjs` accepts it.
import { acceptedBy, DIFFERENCES } from "../differences.mjs";

const same = (a, b) => JSON.stringify(a) === JSON.stringify(b);

/** What of an entry is compared, by section. */
const SECTIONS = {
  received: (e) => ({ kind: e.kind, from: e.from, ...(e.outcome ? { outcome: e.outcome } : {}), text: e.text }),
  refused: (e) => ({ action: e.action, text: e.text }),
  result: (e) => ({ action: e.action, result: e.result }),
};

const byKey = (entries, type, key) => {
  const out = new Map();
  for (const entry of entries.filter((e) => e.type === type)) {
    const name = entry[key];
    if (!out.has(name)) out.set(name, []);
    out.get(name).push(entry);
  }
  return out;
};

/** Differences of two lists, item by item: `where` names the place. */
function diffLists(section, where, a, b, out) {
  const length = Math.max(a.length, b.length);
  for (let at = 0; at < length; at++) {
    if (!same(a[at], b[at])) out.push({ section, where: `${where}[${at}]`, a: a[at] ?? null, b: b[at] ?? null });
  }
}

/** Every difference between `a` and `b`, each with the rule that accepts it, if any. */
export function compareTraces(a, b, rules = DIFFERENCES, notes = {}) {
  const diffs = [];
  // What a row explains that one side has alone is left out first, and shown as accepted.
  const allFacts = [...(Array.isArray(a) ? a : a.entries), ...(Array.isArray(b) ? b : b.entries)].filter((e) => e.type === "fact").map((e) => e.name);
  // The artifacts side B's panel lists (by name), for the row of documents that are files.
  const artifactsB = (Array.isArray(b) ? b : b.entries).filter((e) => e.type === "panel").flatMap((e) => e.artifacts ?? []).map((one) => one.name);
  const leftOut = [];
  const keep = (entries, side) =>
    entries.filter((entry) => {
      const rule = rules.find((one) => one.extra?.(entry, { side, facts: allFacts, artifacts: artifactsB }));
      if (rule === undefined) return true;
      leftOut.push({ section: entry.type, where: `${entry.type}[${entry.to ?? entry.by ?? ""}] (${side} only)`, a: side === "a" ? entry : null, b: side === "b" ? entry : null, accepted: rule.id });
      return false;
    });
  a = keep(Array.isArray(a) ? a : a.entries, "a");
  b = keep(Array.isArray(b) ? b : b.entries, "b");
  // Threads the case ran on another machine, for the rule of that row.
  const facts = (entries) => entries.filter((e) => e.type === "fact" && e.name === "remote-threads").flatMap((e) => e.value);
  const ea = Array.isArray(a) ? a : a.entries;
  const eb = Array.isArray(b) ? b : b.entries;
  for (const [type, key] of [
    ["received", "to"],
    ["refused", "by"],
    ["result", "by"],
  ]) {
    const ma = byKey(ea, type, key);
    const mb = byKey(eb, type, key);
    for (const name of new Set([...ma.keys(), ...mb.keys()])) {
      diffLists(type, `${type}[${name}]`, (ma.get(name) ?? []).map(SECTIONS[type]), (mb.get(name) ?? []).map(SECTIONS[type]), diffs);
    }
  }
  const panels = (entries) => new Map(entries.filter((e) => e.type === "panel").map((e) => [e.at, e]));
  const pa = panels(ea);
  const pb = panels(eb);
  for (const at of new Set([...pa.keys(), ...pb.keys()])) {
    const one = pa.get(at);
    const two = pb.get(at);
    if (one === undefined || two === undefined) {
      diffs.push({ section: "panel", where: `panel[${at}]`, a: one ?? null, b: two ?? null });
      continue;
    }
    for (const field of ["groups", "amber", "badge", "artifacts"]) {
      if (!same(one[field], two[field])) diffs.push({ section: "panel", where: `panel[${at}].${field}`, a: one[field], b: two[field] });
    }
  }
  const last = (entries, type) => entries.filter((e) => e.type === type).at(-1);
  // A conversation as the two are compared: each host shows its own work its own way (tool activity, a compaction's
  // notice), so those are left out; a report's line is compared by its thread and outcome, and whether the words
  // under it are shown is one difference of its own, not one on every line.
  const asRead = (items) =>
    items.filter((item) => !["activity", "compaction"].includes(item.kind)).map((item) => (item.kind === "report" ? { kind: "report", names: item.names, outcome: item.outcome } : item));
  const words = (items) => items.some((item) => item.kind === "report" && (item.text ?? "").trim());
  const ra = last(ea, "chat")?.lines ?? [];
  const rb = last(eb, "chat")?.lines ?? [];
  if (ra.some((item) => item.kind === "report") && rb.some((item) => item.kind === "report") && words(ra) !== words(rb)) {
    diffs.push({ section: "chat", where: "chat: a report's words under its line", a: words(ra) ? "shown" : "not shown", b: words(rb) ? "shown" : "not shown" });
  }
  let ca = asRead(ra);
  let cb = asRead(rb);
  // Pi Roam's page holds only the end of a long conversation: where side A has fewer lines, the two are compared
  // from the end, as far as side A reaches, and the cut is noted. Side B reads all of its own, so fewer there is a
  // difference, never cut. Where side A's list begins as side B's does, it has the start: nothing is cut.
  if (ca.length < cb.length && JSON.stringify(ca[0]) !== JSON.stringify(cb[0])) {
    notes.chatCut = { a: ca.length, b: cb.length, compared: ca.length };
    cb = cb.slice(cb.length - ca.length);
  }
  // Whether the two conversations are the same but for the orchestrator's answers (more turns on one side).
  const noAnswers = (items) => JSON.stringify(items.filter((item) => item.kind !== "agent"));
  const chatButAnswers = noAnswers(ca) === noAnswers(cb);
  const chatAt = diffs.length;
  // A conversation the harness couldn't read whole (screens it couldn't join) isn't compared: said, not counted.
  const unread = [...ca, ...cb].some((item) => item.kind === "unsure");
  if (unread) notes.chatUnread = true;
  else diffLists("chat", "chat", ca, cb, diffs);
  for (const diff of diffs.slice(chatAt)) diff.chatButAnswers = chatButAnswers;
  // A thread's own conversation, where a case read it.
  const threadChats = (entries) => new Map(entries.filter((e) => e.type === "threadchat").map((e) => [e.of, e.lines]));
  const [ta_, tb_] = [threadChats(ea), threadChats(eb)];
  for (const of of new Set([...ta_.keys(), ...tb_.keys()])) diffLists("chat", `threadchat[${of}]`, asRead(ta_.get(of) ?? []), asRead(tb_.get(of) ?? []), diffs);
  const da = last(ea, "disk");
  const db = last(eb, "disk");
  if (da !== undefined || db !== undefined) {
    for (const field of ["worktrees", "branches", "files", "untracked", "checkout_clean"]) {
      const x = da?.[field] ?? null;
      const y = db?.[field] ?? null;
      if (Array.isArray(x) && Array.isArray(y)) diffLists("disk", `disk.${field}`, x.map((v) => (typeof v === "object" ? JSON.stringify(v) : v)), y.map((v) => (typeof v === "object" ? JSON.stringify(v) : v)), diffs);
      else if (!same(x, y)) diffs.push({ section: "disk", where: `disk.${field}`, a: x, b: y });
    }
  }
  // How many model turns each conversation took.
  const turns = (entries) => new Map(entries.filter((e) => e.type === "turns").map((e) => [e.to, e.count]));
  const ta = turns(ea);
  const tb = turns(eb);
  const receivedOf = (entries, to) => JSON.stringify(entries.filter((e) => e.type === "received" && e.to === to).map(SECTIONS.received));
  for (const to of new Set([...ta.keys(), ...tb.keys()])) {
    if (ta.get(to) === tb.get(to)) continue;
    diffs.push({
      section: "turns",
      where: `turns[${to}]`,
      a: ta.get(to) ?? null,
      b: tb.get(to) ?? null,
      receivedSame: receivedOf(ea, to) === receivedOf(eb, to),
      mainSame: receivedOf(ea, "main") === receivedOf(eb, "main"),
    });
  }
  const remote = [...new Set([...facts(ea), ...facts(eb)])];
  // The orchestrator took more turns on one side, and all it heard was the same (the row of queued words): its extra
  // answers in the chat come from those turns.
  const queued = diffs.some((diff) => diff.section === "turns" && diff.receivedSame && diff.mainSame);
  for (const diff of diffs) diff.queued = queued;
  return [
    ...leftOut,
    ...diffs.map((diff) => {
      const rule = acceptedBy({ ...diff, remote }, rules);
      const { receivedSame: _, mainSame: __, chatButAnswers: ___, queued: ____, ...shown } = diff;
      return rule === undefined ? shown : { ...shown, accepted: rule.id };
    }),
  ];
}

/** "same", "on purpose" (only accepted ones, by rule) or "differs (n)", from the differences. */
export function verdictOf(diffs) {
  if (diffs.length === 0) return "same";
  const left = diffs.filter((diff) => diff.accepted === undefined).length;
  return left === 0 ? "on purpose" : `differs (${left})`;
}
