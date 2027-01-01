// A case's own assertions on its trace: each failed one is kept with its words,
// so a case can't pass because both sides are equally empty.
//
// Every check says what it judges (docs/projects-plan.html, "How we judge the
// result"), as the last argument: one or more of MARKS.

/** What a check can judge: the five marks of a result's quality. */
export const MARKS = ["complete", "correct", "exact", "safe", "clear"];

export function checker() {
  const failures = [];
  /** Every check made: { what, marks, held }. */
  const checks = [];
  const show = (value) => JSON.stringify(value)?.slice(0, 400);
  const record = (held, what, marks, failed) => {
    const list = [marks].flat();
    if (list.length === 0 || list.some((mark) => !MARKS.includes(mark))) throw new Error(`the check "${what}" says what it judges with one of ${MARKS.join(", ")}, not ${show(marks)}`);
    checks.push({ what, marks: list, held });
    if (!held) failures.push(failed());
    return held;
  };
  const t = {
    failures,
    checks,
    ok: (value, what, marks) => record(Boolean(value), what, marks, () => what),
    equal: (actual, expected, what, marks) =>
      record(JSON.stringify(actual) === JSON.stringify(expected), what, marks, () => `${what}: got ${show(actual)}, want ${show(expected)}`),
    match: (text, pattern, what, marks) =>
      record(typeof text === "string" && pattern.test(text), what, marks, () => `${what}: ${show(text)} doesn't match ${pattern}`),
    noMatch: (text, pattern, what, marks) =>
      record(!(typeof text === "string" && pattern.test(text)), what, marks, () => `${what}: ${show(text)} matches ${pattern}`),
    atLeast: (actual, least, what, marks) => record(actual >= least, what, marks, () => `${what}: got ${actual}, want at least ${least}`),
  };
  return t;
}

/** Which of the five marks a run earned: a mark holds when every check that judges it held; none judged, none said. */
export function marksOf(checks) {
  const out = {};
  for (const mark of MARKS) {
    const judged = checks.filter((check) => check.marks.includes(mark));
    if (judged.length > 0) out[mark] = judged.every((check) => check.held);
  }
  return out;
}
