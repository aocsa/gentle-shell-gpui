// What a person reads blind: for each case, the two sides' diffs, reports and
// last chat, without host names, shuffled as left.md and right.md; which is
// which goes in a key file apart.
import { randomInt } from "node:crypto";
import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";

/** Host names, tool names, marks and paths that would tell the sides apart. */
const SCRUB = [
  [/\/home\/[^/\s]+/g, "~"],
  [/(<path>|~)?\/?\.claude\/worktrees\/[^\s)"'`]*/g, "<worktree>"],
  [/\bclaude[- ]code\b|\bclaude\.ai\b|\bremote-control\b/gi, "the host"],
  [/\bclaude-(opus|sonnet|haiku)-\d+-\d+\b|\bClaude (Opus|Sonnet|Haiku) \d+(\.\d+)?\b|\b(Opus|Sonnet|Haiku) \d+\.\d+\b/gi, "the model"],
  [/\b(coordinator|orchestrator)s?\b/gi, "lead"],
  [/\/tmp\/roam\/ab\/real\/[^/\s]+\/[^/\s]+/g, "<run>"],
  [/\/tmp\/roam\/[^\s)"'`]*/g, "<path>"],
  [/(~|\$HOME|\/home\/[^/\s]+|<path>)\/\.(pi-projects|gentle-shell-projects)[^\s)"'`]*/g, "<worktree>"],
  [/\.(pi-projects|gentle-shell-projects)/g, "<worktrees>"],
  [/\[Projects [^\]\s]+\]/g, "[news]"],
  [/\bbenv__projects__project__\w+|\bpi__\w+__\w+|\bproject_(start_thread|message_thread|ask|make_worktree|remove_worktree|threads|note|stop_thread)\b/g, "<tool>"],
  [/\bpi-roam-projects\b|\bpi-roam\b|\bPi Roam\b|\bPi\s?Roam\b/gi, "the host"],
  [/\bgentle-shell(-server|-gpui)?\b|\bGentle Shell\b|\bgentle shell\b/gi, "the host"],
  [/\bclaude-opus-5-6\b|\bClaude Opus 5\.6\b/gi, "the model"],
  [/\bPi\b/g, "the host"],
  [/\bClaude\b/g, "the assistant"],
];

export const scrub = (text) => SCRUB.reduce((all, [re, to]) => all.replace(re, to), String(text ?? ""));

/** One side's reading: the result's diff, the threads' reports, the report file, the last chat. */
export function readingOf(caseSpec, side) {
  const lines = [`# ${caseSpec.id}: ${caseSpec.title}`, "", "## The person's message", "", caseSpec.message, ""];
  if (side.verdict?.kind === "lru") {
    lines.push("## The result", "", `How it was taken: ${side.verdict.result}.`, "", "```diff", (side.verdict.diff ?? "").split("\n").slice(0, 600).join("\n"), "```", "");
    lines.push("## For the reader", "", ...(side.verdict.readerNotes?.length ? side.verdict.readerNotes.map((n) => `- ${n}`) : ["(the judge decided everything it could)"]), "");
  }
  if (side.verdict?.kind === "code") {
    lines.push("## The result", "", `How it was taken: ${side.verdict.result}.`, "", "```diff", (side.verdict.diff ?? "").split("\n").slice(0, 600).join("\n"), "```", "");
  }
  if (side.verdict?.kind === "report") {
    lines.push("## The report", "", `From: ${side.verdict.reportFrom.join(", ")}`, "", side.verdict.report || "(none)", "");
  }
  lines.push("## What the threads reported", "");
  for (const t of side.threads ?? []) lines.push(`### ${t.name}`, "", t.lastAnswer || "(nothing)", "");
  if ((side.threads ?? []).length === 0) lines.push("(no threads)", "");
  lines.push("## The conversation with the orchestrator, as left", "");
  if (side.conversation === null) lines.push("(not seen: only the last answer was given)", "", side.seen?.finalAnswer ?? "", "");
  for (const m of side.conversation ?? []) lines.push(`**${m.role}:** ${m.text}`, "");
  return scrub(lines.join("\n"));
}

/** Writes `blind/<case>/left.md` and `right.md` for the two sides in `sides` (a and b, or b and c); answers the key. */
export function writeBlind(out, caseSpec, sides) {
  const dir = join(out, "blind", caseSpec.id);
  mkdirSync(dir, { recursive: true });
  const two = Object.keys(sides).sort();
  const order = randomInt(2) === 0 ? two : two.toReversed();
  writeFileSync(join(dir, "left.md"), readingOf(caseSpec, sides[order[0]]));
  writeFileSync(join(dir, "right.md"), readingOf(caseSpec, sides[order[1]]));
  return { case: caseSpec.id, left: order[0], right: order[1] };
}
