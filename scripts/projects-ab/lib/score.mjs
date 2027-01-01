// The numbers a run is judged by (docs/projects-plan.html, "How we judge the
// result"), per side and per kind of entry: success rate, the five marks of a
// result's quality, likeness, and time with the harness's own share told apart.
// A run the harness itself couldn't drive or read is "not measured", with its
// reason, and counts for neither side.
import { MARKS } from "./check.mjs";

/** The kinds of entry: planned (A to F), complex (G1 to G17), random (G18). */
export const KINDS_OF_ENTRY = {
  planned: (id) => /^[A-F]\d+$/.test(id),
  complex: (id) => /^G\d+$/.test(id),
  random: (id) => /^G18-\d+$/.test(id),
  all: () => true,
};

const kindOfVerdict = (verdict) => verdict.replace(/ \([^)]*\)/, "").replace(/ — protocol only$/, "");

/** Every run of a row, each with its verdict and its sides. */
const runsOfRow = (row) => row.runs ?? [{ run: 1, verdict: row.verdict, sides: row.sides }];

/** The score of `rows` for `sides`, by kind of entry. */
export function scoreOf(rows, sides) {
  const out = {};
  for (const [kind, belongs] of Object.entries(KINDS_OF_ENTRY)) {
    const chosen = rows.filter((row) => belongs(row.case));
    const runs = chosen.flatMap((row) => runsOfRow(row).map((run) => ({ row, run })));
    const score = { entries: chosen.length, runs: runs.length, sides: {}, likeness: {} };
    for (const side of sides) {
      const results = runs.map(({ row, run }) => ({ id: row.case, run: run.run, result: run.sides[side] })).filter((one) => one.result);
      const notMeasured = results
        .filter(({ result }) => result.notMeasured || result.status === "blocked")
        .map(({ id, run, result }) => ({ case: id, run, reason: result.notMeasured ?? result.failures?.[0]?.split("\n")[0] ?? "blocked" }));
      const measured = results.filter(({ result }) => !(result.notMeasured || result.status === "blocked"));
      const marks = {};
      for (const mark of MARKS) {
        const judged = measured.filter(({ result }) => result.marks?.[mark] !== undefined);
        marks[mark] = { held: judged.filter(({ result }) => result.marks[mark]).length, of: judged.length };
      }
      const ms = measured.reduce((sum, { result }) => sum + (result.ms ?? 0), 0);
      const harness = {};
      for (const { result } of measured) for (const [part, spent] of Object.entries(result.harnessMs ?? {})) harness[part] = (harness[part] ?? 0) + spent;
      const hostWrites = results.filter(({ result }) => result.hostWrites?.length);
      score.sides[side] = {
        hostWrites: { runs: hostWrites.length, entries: new Set(hostWrites.map(({ id }) => id)).size, files: [...new Set(hostWrites.flatMap(({ result }) => result.hostWrites))] },
        success: { held: measured.filter(({ result }) => result.status === "passed").length, of: measured.length },
        marks,
        notMeasured,
        time: { ms, harness },
      };
    }
    for (const { run } of runs) {
      const verdict = kindOfVerdict(run.verdict) + (run.verdict.endsWith("protocol only") ? " — protocol only" : "");
      score.likeness[verdict] = (score.likeness[verdict] ?? 0) + 1;
    }
    score.disagree = chosen.filter((row) => row.disagree).map((row) => row.case);
    out[kind] = score;
  }
  return out;
}
