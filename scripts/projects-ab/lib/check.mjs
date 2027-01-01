// A case's own assertions on its trace: each failed one is kept with its words,
// so a case can't pass because both sides are equally empty.

export function checker() {
  const failures = [];
  const show = (value) => JSON.stringify(value)?.slice(0, 400);
  const t = {
    failures,
    ok: (value, what) => {
      if (!value) failures.push(what);
      return Boolean(value);
    },
    equal: (actual, expected, what) => {
      if (JSON.stringify(actual) !== JSON.stringify(expected)) failures.push(`${what}: got ${show(actual)}, want ${show(expected)}`);
    },
    match: (text, pattern, what) => {
      if (typeof text !== "string" || !pattern.test(text)) failures.push(`${what}: ${show(text)} doesn't match ${pattern}`);
    },
    noMatch: (text, pattern, what) => {
      if (typeof text === "string" && pattern.test(text)) failures.push(`${what}: ${show(text)} matches ${pattern}`);
    },
    atLeast: (actual, least, what) => {
      if (!(actual >= least)) failures.push(`${what}: got ${actual}, want at least ${least}`);
    },
  };
  return t;
}
