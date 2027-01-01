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
export function compareTraces(a, b, rules = DIFFERENCES) {
  const diffs = [];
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
  const ca = last(ea, "chat")?.lines ?? [];
  const cb = last(eb, "chat")?.lines ?? [];
  diffLists("chat", "chat", ca, cb, diffs);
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
  const remote = [...new Set([...facts(ea), ...facts(eb)])];
  return diffs.map((diff) => {
    const rule = acceptedBy({ ...diff, remote }, rules);
    return rule === undefined ? diff : { ...diff, accepted: rule.id };
  });
}

/** "same", "on purpose" or "gap", from the differences. */
export function verdictOf(diffs) {
  if (diffs.length === 0) return "same";
  return diffs.every((diff) => diff.accepted !== undefined) ? "on purpose" : "gap";
}
