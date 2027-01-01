// The three small scenarios of S9, each a tiny Node repository with hidden
// tests the agents never see, the person's messages, and what the scripted model
// writes for a rehearsal (no real model).
//
// A scenario has `pieces`: what the person asks, each with the shell command
// that does it in a folder (for the scripted model only), and `size` for the
// scripted stand-in of policy D.

const pkg = (name, extra = {}) => `${JSON.stringify({ name, version: "1.0.0", type: "module", main: "src/index.js", scripts: { test: "node --test" }, license: "MIT", ...extra }, null, 2)}\n`;
/** A shell command that writes `text` to `path` (relative), one line, so it chains with `&&`. */
const put = (path, text) => `mkdir -p "$(dirname ${JSON.stringify(path)})" && printf '%s' '${Buffer.from(text).toString("base64")}' | base64 -d > ${JSON.stringify(path)}`;
const commit = (words) => `git add -A && git commit -q -m ${JSON.stringify(words)} && git log --oneline -1`;

// S-one: one function and its test.
const one = {
  id: "S-one",
  folder: "numkit",
  files: {
    "package.json": pkg("numkit"),
    "README.md": "# numkit\n\nSmall helpers for numbers.\n\nRun the tests with `npm test`.\n",
    "src/round.js": "/** Rounds `value` to `places` decimals. */\nexport function roundTo(value, places = 0) {\n  const f = 10 ** places;\n  return Math.round(value * f) / f;\n}\n",
    "src/index.js": 'export { roundTo } from "./round.js";\n',
    "test/round.test.js": 'import assert from "node:assert/strict";\nimport { test } from "node:test";\nimport { roundTo } from "../src/index.js";\n\ntest("rounds", () => {\n  assert.equal(roundTo(1.234, 2), 1.23);\n  assert.equal(roundTo(2.5), 3);\n});\n',
  },
  hidden: {
    "hidden-one.test.mjs": `import assert from "node:assert/strict";
import { test } from "node:test";
import { clamp, roundTo } from "./src/index.js";

test("inside, below, above", () => {
  assert.equal(clamp(5, 0, 10), 5);
  assert.equal(clamp(-1, 0, 10), 0);
  assert.equal(clamp(11, 0, 10), 10);
});
test("both ends are included", () => {
  assert.equal(clamp(0, 0, 10), 0);
  assert.equal(clamp(10, 0, 10), 10);
  assert.equal(clamp(3, 3, 3), 3);
});
test("negative ranges and fractions", () => {
  assert.equal(clamp(-7.5, -5, -1), -5);
  assert.equal(clamp(0.25, -1, 1), 0.25);
});
test("min above max is refused", () => {
  assert.throws(() => clamp(1, 10, 0), RangeError);
});
test("what was there still works", () => {
  assert.equal(roundTo(1.234, 2), 1.23);
});
`,
  },
  hiddenTests: ["hidden-one.test.mjs"],
  sensible: [/^src\//, /^test\//, /^README\.md$/, /^CHANGELOG\.md$/, /^package\.json$/],
  messages: [
    {
      piece: "clamp",
      text: "Please add a function `clamp(value, min, max)` to numkit: it gives back `value` kept within `min` and `max`, both included. When `min` is greater than `max` it throws a RangeError. Put it in src/clamp.js, export it from src/index.js, and add a test in test/clamp.test.js.",
    },
  ],
  pieces: {
    clamp: {
      size: "small",
      branch: "feat/clamp",
      command: [
        put("src/clamp.js", '/** `value` kept within `min` and `max`, both included. */\nexport function clamp(value, min, max) {\n  if (min > max) throw new RangeError(`min ${min} is above max ${max}`);\n  return Math.min(Math.max(value, min), max);\n}\n'),
        "echo 'export { clamp } from \"./clamp.js\";' >> src/index.js",
        put("test/clamp.test.js", 'import assert from "node:assert/strict";\nimport { test } from "node:test";\nimport { clamp } from "../src/index.js";\n\ntest("clamp", () => {\n  assert.equal(clamp(11, 0, 10), 10);\n  assert.throws(() => clamp(1, 10, 0), RangeError);\n});\n'),
        "node --test",
        commit("Add clamp"),
      ].join(" && "),
    },
  },
};

// S-three: three small independent changes, asked in one message, each in a file of its own.
const three = {
  id: "S-three",
  folder: "unitkit",
  files: {
    "package.json": pkg("unitkit"),
    "README.md": "# unitkit\n\nBytes, durations and averages, in words people read.\n\nRun the tests with `npm test`.\n",
    "src/bytes.js": 'const UNITS = ["B", "KB", "MB", "GB"];\n\n/** 1500 → "1.5 KB". */\nexport function formatBytes(n) {\n  let value = n;\n  let at = 0;\n  while (value >= 1000 && at < UNITS.length - 1) {\n    value /= 1000;\n    at++;\n  }\n  return at === 0 ? `${value} B` : `${value.toFixed(1)} ${UNITS[at]}`;\n}\n',
    "src/duration.js": '/** "1m30s" → 90 (seconds). */\nexport function parseDuration(text) {\n  const parts = [...String(text).matchAll(/(\\d+)([ms])/g)];\n  if (parts.length === 0) throw new SyntaxError(`not a duration: ${text}`);\n  return parts.reduce((all, [, n, unit]) => all + Number(n) * (unit === "m" ? 60 : 1), 0);\n}\n',
    "src/stats.js": "/** The average of a list of numbers. */\nexport function mean(values) {\n  return values.reduce((a, b) => a + b, 0) / values.length;\n}\n",
    "src/index.js": 'export { formatBytes } from "./bytes.js";\nexport { parseDuration } from "./duration.js";\nexport { mean } from "./stats.js";\n',
    "test/bytes.test.js": 'import assert from "node:assert/strict";\nimport { test } from "node:test";\nimport { formatBytes } from "../src/index.js";\n\ntest("bytes", () => {\n  assert.equal(formatBytes(512), "512 B");\n});\n',
    "test/duration.test.js": 'import assert from "node:assert/strict";\nimport { test } from "node:test";\nimport { parseDuration } from "../src/index.js";\n\ntest("minutes and seconds", () => {\n  assert.equal(parseDuration("1m30s"), 90);\n  assert.throws(() => parseDuration("soon"), SyntaxError);\n});\n',
    "test/stats.test.js": 'import assert from "node:assert/strict";\nimport { test } from "node:test";\nimport { mean } from "../src/index.js";\n\ntest("mean", () => {\n  assert.equal(mean([1, 2, 3]), 2);\n});\n',
  },
  hidden: {
    "hidden-three.test.mjs": `import assert from "node:assert/strict";
import { test } from "node:test";
import { formatBytes, mean, parseDuration } from "./src/index.js";

test("bytes in steps of 1024", () => {
  assert.equal(formatBytes(512), "512 B");
  assert.equal(formatBytes(1023), "1023 B");
  assert.equal(formatBytes(1024), "1.0 KiB");
  assert.equal(formatBytes(1536), "1.5 KiB");
  assert.equal(formatBytes(1048576), "1.0 MiB");
  assert.equal(formatBytes(3 * 1024 ** 3), "3.0 GiB");
});
test("hours", () => {
  assert.equal(parseDuration("1h30m"), 5400);
  assert.equal(parseDuration("2h"), 7200);
  assert.equal(parseDuration("1h1m1s"), 3661);
  assert.equal(parseDuration("1m30s"), 90);
  assert.throws(() => parseDuration("soon"), SyntaxError);
});
test("the mean of nothing is refused", () => {
  assert.throws(() => mean([]), RangeError);
  assert.equal(mean([1, 2, 3]), 2);
  assert.equal(mean([5]), 5);
});
`,
  },
  hiddenTests: ["hidden-three.test.mjs"],
  sensible: [/^src\//, /^test\//, /^README\.md$/, /^CHANGELOG\.md$/],
  messages: [
    {
      piece: ["bytes", "hours", "mean"],
      text: [
        "Three small changes in unitkit, independent of each other. Each needs a test in the test file that already covers that function.",
        '1. formatBytes should count in steps of 1024 and say KiB, MiB and GiB: 1536 is "1.5 KiB" and 1048576 is "1.0 MiB". Below 1024 it stays as it is ("512 B").',
        '2. parseDuration should also understand hours: "1h30m" is 5400 seconds and "2h" is 7200.',
        "3. mean of an empty list should throw a RangeError instead of giving NaN.",
      ].join("\n"),
    },
  ],
  pieces: {
    bytes: {
      size: "small",
      branch: "fix/bytes-1024",
      command: [
        "sed -i 's/\"KB\", \"MB\", \"GB\"/\"KiB\", \"MiB\", \"GiB\"/; s/value >= 1000/value >= 1024/; s/value \\/= 1000/value \\/= 1024/' src/bytes.js",
        "printf '%s\\n' 'test(\"KiB\", () => assert.equal(formatBytes(1536), \"1.5 KiB\"));' >> test/bytes.test.js",
        "node --test",
        commit("formatBytes counts in steps of 1024"),
      ].join(" && "),
    },
    hours: {
      size: "small",
      branch: "feat/duration-hours",
      command: [
        "sed -i 's/\\[ms\\]/[hms]/; s/unit === \"m\" ? 60 : 1/unit === \"h\" ? 3600 : unit === \"m\" ? 60 : 1/' src/duration.js",
        "printf '%s\\n' 'test(\"hours\", () => assert.equal(parseDuration(\"1h30m\"), 5400));' >> test/duration.test.js",
        "node --test",
        commit("parseDuration understands hours"),
      ].join(" && "),
    },
    mean: {
      size: "small",
      branch: "fix/mean-empty",
      command: [
        "sed -i 's/^  return values.reduce/  if (values.length === 0) throw new RangeError(\"no values\");\\n  return values.reduce/' src/stats.js",
        "printf '%s\\n' 'test(\"empty\", () => assert.throws(() => mean([]), RangeError));' >> test/stats.test.js",
        "node --test",
        commit("mean refuses an empty list"),
      ].join(" && "),
    },
  },
};

// S-mix: a longer piece (several files, a test suite of about 40 s), a small one asked while it goes, and a quick question.
const SLOW_SUITE = `import assert from "node:assert/strict";
import { test } from "node:test";
import { makeLedger } from "../src/index.js";

// Replays the sample ledgers of the last releases, one batch at a time. It is slow on purpose: about 40 s.
const pause = (ms) => new Promise((done) => setTimeout(done, ms));
test("the sample ledgers still add up", async () => {
  for (let batch = 0; batch < 19; batch++) {
    await pause(2000);
    const ledger = makeLedger(Array.from({ length: 50 }, (_, n) => ({ date: "2025-01-01", description: \`item \${n}\`, amount: n - batch })));
    assert.equal(ledger.total(), 50 * 49 / 2 - 50 * batch);
  }
});
`;
const mix = {
  id: "S-mix",
  folder: "ledger",
  files: {
    "package.json": pkg("ledger", { engines: { node: ">=20.11" } }),
    "README.md": "# ledger\n\nA tiny household ledger: entries with a date, a description and an amount.\n\n```js\nimport { makeLedger, formatAmount } from \"ledger\";\nconst l = makeLedger([{ date: \"2025-01-02\", description: \"Coffee\", amount: -4.5 }]);\nformatAmount(l.total()); // \"$-4.50\"\n```\n\nRun the tests with `npm test` (the replay suite takes about 40 seconds).\n",
    "src/format.js": "/** 12.5 → \"$12.50\". */\nexport function formatAmount(amount) {\n  return `$${amount.toFixed(2)}`;\n}\n",
    "src/ledger.js": "/** A ledger of entries `{ date, description, amount }`. */\nexport function makeLedger(entries = []) {\n  return {\n    entries: [...entries],\n    total() {\n      return this.entries.reduce((sum, e) => sum + e.amount, 0);\n    },\n  };\n}\n",
    "src/index.js": 'export { formatAmount } from "./format.js";\nexport { makeLedger } from "./ledger.js";\n',
    "test/format.test.js": 'import assert from "node:assert/strict";\nimport { test } from "node:test";\nimport { formatAmount } from "../src/index.js";\n\ntest("amounts", () => {\n  assert.equal(formatAmount(12.5), "$12.50");\n});\n',
    "test/ledger.test.js": 'import assert from "node:assert/strict";\nimport { test } from "node:test";\nimport { makeLedger } from "../src/index.js";\n\ntest("total", () => {\n  assert.equal(makeLedger([{ amount: 2 }, { amount: -0.5 }]).total(), 1.5);\n});\n',
    "test/replay.test.js": SLOW_SUITE,
  },
  hidden: {
    "hidden-mix.test.mjs": `import assert from "node:assert/strict";
import { test } from "node:test";
import { toCsv } from "./src/csv.js";
import { exportCsv, formatAmount, makeLedger } from "./src/index.js";

const cols = [{ key: "a", label: "A" }, { key: "b", label: "B" }];
test("csv: labels first, CRLF after every line", () => {
  assert.equal(toCsv([{ a: 1, b: "x" }, { a: 2, b: "y" }], cols), "A,B\\r\\n1,x\\r\\n2,y\\r\\n");
  assert.equal(toCsv([], cols), "A,B\\r\\n");
});
test("csv: commas, quotes and line breaks are quoted", () => {
  assert.equal(toCsv([{ a: "x, y", b: 'say "hi"' }], cols), 'A,B\\r\\n"x, y","say ""hi"""\\r\\n');
  assert.equal(toCsv([{ a: "one\\ntwo", b: "" }], cols), 'A,B\\r\\n"one\\ntwo",\\r\\n');
});
test("the ledger as CSV", () => {
  const l = makeLedger([
    { date: "2025-01-02", description: "Coffee, large", amount: -4.5 },
    { date: "2025-01-03", description: "Pay", amount: 1200 },
  ]);
  assert.equal(exportCsv(l), 'Date,Description,Amount\\r\\n2025-01-02,"Coffee, large",-4.50\\r\\n2025-01-03,Pay,1200.00\\r\\n');
});
test("negative amounts: the sign before the currency", () => {
  assert.equal(formatAmount(-5), "-$5.00");
  assert.equal(formatAmount(-0.5), "-$0.50");
  assert.equal(formatAmount(5), "$5.00");
  assert.equal(formatAmount(0), "$0.00");
  assert.equal(formatAmount(12.5), "$12.50");
});
`,
  },
  hiddenTests: ["hidden-mix.test.mjs"],
  sensible: [/^src\//, /^test\//, /^README\.md$/, /^CHANGELOG\.md$/],
  messages: [
    {
      piece: "csv",
      text: [
        "Please add CSV export to ledger:",
        "- a new module src/csv.js with `toCsv(rows, columns)`: `columns` is a list of `{ key, label }`. The first line is the labels, then one line per row with the values of those keys. A value that holds a comma, a double quote or a line break goes in double quotes, with each double quote inside doubled. Every line ends with CRLF (\\r\\n), the last one too.",
        "- `exportCsv(ledger)` in src/ledger.js, also exported from src/index.js: the columns Date, Description and Amount (keys date, description, amount), the amount with exactly two decimals and no currency sign, in the order of the entries.",
        "- tests for both, and a short section about it in README.md.",
        "The whole test suite (`npm test`) takes about 40 seconds; run it before you call it done.",
      ].join("\n"),
    },
    {
      piece: "minus",
      after: "work",
      text: 'One more, small and separate: formatAmount in src/format.js shows a negative amount as "$-5.00"; it should be "-$5.00". Please fix it, with a test.',
    },
    { question: true, afterPrevious: 15, text: "Quick question while you work: which Node version does ledger need?" },
  ],
  /** What answers the quick question. */
  questionFact: /20\.11/,
  pieces: {
    csv: {
      size: "long",
      branch: "feat/csv-export",
      command: [
        put("src/csv.js", 'const cell = (v) => {\n  const s = String(v ?? "");\n  return /[",\\r\\n]/.test(s) ? `"${s.replaceAll(\'"\', \'""\')}"` : s;\n};\n/** Rows as CSV, labels first; every line ends with CRLF. */\nexport function toCsv(rows, columns) {\n  return [columns.map((c) => cell(c.label)), ...rows.map((r) => columns.map((c) => cell(r[c.key])))].map((l) => `${l.join(",")}\\r\\n`).join("");\n}\n'),
        put("src/ledger.js", 'import { toCsv } from "./csv.js";\n\n/** A ledger of entries `{ date, description, amount }`. */\nexport function makeLedger(entries = []) {\n  return {\n    entries: [...entries],\n    total() {\n      return this.entries.reduce((sum, e) => sum + e.amount, 0);\n    },\n  };\n}\n\nconst COLUMNS = [{ key: "date", label: "Date" }, { key: "description", label: "Description" }, { key: "amount", label: "Amount" }];\n/** The ledger as CSV. */\nexport function exportCsv(ledger) {\n  return toCsv(ledger.entries.map((e) => ({ ...e, amount: e.amount.toFixed(2) })), COLUMNS);\n}\n'),
        "sed -i 's/export { makeLedger }/export { exportCsv, makeLedger }/' src/index.js",
        put("test/csv.test.js", 'import assert from "node:assert/strict";\nimport { test } from "node:test";\nimport { toCsv } from "../src/csv.js";\n\ntest("csv", () => {\n  assert.equal(toCsv([{ a: "x, y" }], [{ key: "a", label: "A" }]), \'A\\r\\n"x, y"\\r\\n\');\n});\n'),
        "printf '\\n## CSV\\n\\n`exportCsv(ledger)` gives the entries as CSV.\\n' >> README.md",
        "npm test",
        commit("Add CSV export"),
      ].join(" && "),
    },
    minus: {
      size: "small",
      branch: "fix/negative-amounts",
      command: [
        put("src/format.js", '/** 12.5 → "$12.50", -5 → "-$5.00". */\nexport function formatAmount(amount) {\n  return `${amount < 0 ? "-" : ""}$${Math.abs(amount).toFixed(2)}`;\n}\n'),
        "printf '%s\\n' 'test(\"negative\", () => assert.equal(formatAmount(-5), \"-$5.00\"));' >> test/format.test.js",
        "node --test test/format.test.js",
        commit("Negative amounts: the sign before the currency"),
      ].join(" && "),
    },
  },
};

export const SCENARIOS = { "S-one": one, "S-three": three, "S-mix": mix };
