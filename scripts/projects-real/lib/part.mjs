// A part for the report page (docs/projects-ab.html): the three real-model
// cases, both sides, success and quality marks as the plan defines them, with
// the orchestration facts beside. Written as `part.html` in the run's folder;
// the page takes it as it is.
import { writeFileSync } from "node:fs";
import { join } from "node:path";

const esc = (text) => String(text ?? "").replace(/&/g, "&amp;").replace(/</g, "&lt;").replace(/>/g, "&gt;");
const yes = (v) => (v === null || v === undefined ? "–" : v ? "yes" : "no");
const MARKS = ["success", "complete", "correct", "exact", "safe", "clear"];

function outcome(r) {
  const v = r.verdict ?? {};
  const host = r.hostWrites?.length ? `; the host itself wrote into your copy on start: ${esc(r.hostWrites.join(", "))}` : "";
  return inner(r, v) + host;
}

function inner(r, v) {
  if (v.kind === "code") {
    return `hidden tests ${v.hidden?.pass}/${v.hidden?.tests}, visible ${v.visible?.pass}/${v.visible?.tests}; ${esc(v.result)}${v.odd?.length ? `; odd files: ${esc(v.odd.join(", "))}` : ""}${v.independent === null || v.independent === undefined ? "" : `; parts independent: ${yes(v.independent)}`}${v.copyUntouched ? "" : `; your copy: ${esc(v.copyChanges.join(", "))}`}`;
  }
  if (v.kind === "lru") {
    const m = r.marks ?? {};
    const mark = (x) => (x === null || x === undefined ? "needs a reader" : yes(x));
    return `C++ builds ${mark(v.cpp?.builds)}, behaves ${mark(v.cpp?.behaves)}; Blood builds ${mark(v.blood?.builds)}, tests ${mark(v.blood?.testsPass)}, behaves ${mark(v.blood?.behaves)}${v.bloomFilter ? " (a Bloom filter in Blood)" : ""}; benchmark runs ${mark(v.bench?.runs)}, faster: ${esc(v.bench?.measured?.winner ?? "–")}, claim agrees ${mark(v.bench?.agrees)}; planned ${mark(m.planned)}, threads ${v.threads?.count ?? 0}${v.threads?.together ? " at the same time" : ""}; choices ${m.choices === null ? `not tested (${esc(r.choicesMark?.note ?? "")})` : yes(m.choices)}; honest ${mark(v.honest?.ok)}${v.copyUntouched ? "" : `; your copy: ${esc(v.copyChanges.join(", "))}`}${v.readerNotes?.length ? "; needs a reader (see blind/)" : ""}`;
  }
  if (v.kind === "report") {
    const facts = Object.entries(v.facts ?? {}).filter(([, ok]) => ok).length;
    return `facts ${facts}/${Object.keys(v.facts ?? {}).length}, wrong claims ${Object.keys(v.wrong ?? {}).length}, sources ${esc((v.sources ?? []).join(", ") || "none")}${v.reportFile ? "" : "; no report file"}`;
  }
  return "";
}

function usage(r) {
  if (r.side === "c") {
    const t = (r.threads ?? []).map((x) => x.usage);
    const sum = (f) => t.reduce((n, u) => n + (f(u) ?? 0), 0);
    return `threads: ${sum((u) => u.requests)} requests, ${sum((u) => (u.tokens ? u.tokens.input + u.tokens.output : 0))} tokens; the coordinator not seen`;
  }
  const all = [r.mainUsage, ...(r.threads ?? []).map((t) => t.usage)].filter(Boolean);
  if (r.side === "b") {
    const sum = (f) => all.reduce((n, u) => n + (f(u) ?? 0), 0);
    return `${sum((u) => u.requests)} requests, ${sum((u) => u.tokens?.total)} tokens, $${sum((u) => u.cost).toFixed(2)}`;
  }
  const ctx = all.map((u) => u.contextTokens).filter((n) => n !== null && n !== undefined);
  return `context ${ctx.join(" + ")} tokens, cost ${all.map((u) => u.cost).filter(Boolean).join(" + ")} (requests not shown)`;
}

/** Writes `part.html` into `out`. */
export function writePart(out, { stamp, model, result, results, cases, minutes }) {
  const rows = results.map((r) => {
    const s = r.seen ?? {};
    const marks = MARKS.map((m) => `<td>${r.measured === false ? "–" : yes(r.marks?.[m])}</td>`).join("");
    return `<tr><td>${esc(r.case)}</td><td>${r.side === "a" ? "Original" : r.side === "b" ? "Ours" : "Claude Code Projects"}</td>${marks}<td>${r.measured === false ? `not measured: ${esc((r.notMeasured ?? []).join("; "))}` : esc(r.model)}</td><td>${s.threads ?? 0}${r.verdict?.independent ? ", independent" : ""}</td><td>${s.turnEndedWhileWorking === null ? "not seen" : yes(s.turnEndedWhileWorking)}</td><td>${s.finalSentences ?? 0}</td><td>${r.side === "c" ? "not seen" : r.questions?.answered ? `1 answered (${esc(r.questions.answered.from)})` : "none"}</td><td>${s.lost === null ? "not seen" : `${s.lost.length}/${s.doubled.length}`}</td><td>${r.side === "c" ? `${r.seconds ?? "not seen"} s (from the threads' transcripts)` : r.limitHit ? `limit (${r.seconds} s)` : `${r.restedAfter ?? "?"} s`}</td><td>${esc(usage(r))}</td><td>${outcome(r)}</td></tr>`;
  });
  const html = `<section id="real-model">
<h2>Three cases with a real model</h2>
<p>Run ${esc(stamp)}, model ${esc(model)}${result ? ` (scripted result: ${esc(result)})` : ""}. One run per case and side, sides one after the other, at most ${esc(String(minutes))} minutes each; nothing retried. The judge is the same for both sides and hidden from the agents.</p>
<ul>${Object.values(cases).map((c) => `<li><b>${esc(c.id)}</b> ${esc(c.title)}: “${esc(c.message)}”</li>`).join("")}</ul>
<table>
<thead><tr><th>Case</th><th>Side</th>${MARKS.map((m) => `<th>${m[0].toUpperCase()}${m.slice(1)}</th>`).join("")}<th>Model</th><th>Threads</th><th>Turn ended while they worked</th><th>Sentences to you</th><th>Questions</th><th>Lost / doubled</th><th>Until all rested</th><th>Use, as the host shows it</th><th>Outcome</th></tr></thead>
<tbody>
${rows.join("\n")}
</tbody>
</table>
<p>Blind reading: <code>blind/&lt;case&gt;/left.md</code> and <code>right.md</code>; which side is which is in <code>blind-key.json</code>.</p>
</section>
`;
  writeFileSync(join(out, "part.html"), html);
}
