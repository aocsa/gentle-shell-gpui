// R1 · a bug fix. A small Node library without dependencies whose visible
// tests pass; a person reports, in plain words, a cent that goes missing. The
// cause: amounts become cents by `Math.trunc(value * 100)`, and 19.99 × 100 is
// 1998.999… in floating point. Hidden tests check amounts the visible ones
// never try.
import { act, called, newestRole, reported, worktreeOf, writeFile } from "../lib/scripted.mjs";

const files = {
  "package.json": `${JSON.stringify({ name: "split-bill", version: "1.2.0", description: "Split a bill between friends, to the cent.", type: "module", main: "src/index.js", scripts: { test: "node --test" }, license: "MIT" }, null, 2)}\n`,
  "README.md": `# split-bill

Split a bill between friends, to the cent.

\`\`\`js
import { split, withTip } from "split-bill";

split("10.00", 3); // ["3.34", "3.33", "3.33"]
withTip("40.00", 15); // "46.00"
\`\`\`

Amounts are strings with two decimals. The first people in the list pay the odd cents.

Run the tests with \`npm test\`.
`,
  "src/money.js": `// Amounts are strings like "12.50"; inside, they are whole cents.

/** "12.50" → 1250. Fractions of a cent are dropped. */
export function toCents(amount) {
  const value = Number.parseFloat(String(amount).trim());
  if (!Number.isFinite(value) || value < 0) throw new RangeError(\`not an amount: \${amount}\`);
  return Math.trunc(value * 100);
}

/** 1250 → "12.50" */
export function fromCents(cents) {
  const whole = Math.floor(cents / 100);
  const rest = String(cents % 100).padStart(2, "0");
  return \`\${whole}.\${rest}\`;
}
`,
  "src/split.js": `import { fromCents, toCents } from "./money.js";

/** Splits \`total\` between \`people\` as evenly as cents allow; the first ones pay the odd cents. */
export function split(total, people) {
  if (!Number.isInteger(people) || people < 1) throw new RangeError("people must be a whole number above 0");
  const cents = toCents(total);
  const share = Math.floor(cents / people);
  let left = cents - share * people;
  return Array.from({ length: people }, () => fromCents(share + (left-- > 0 ? 1 : 0)));
}

/** Adds a tip of \`percent\`, rounded to the cent. */
export function withTip(total, percent) {
  const cents = toCents(total);
  return fromCents(cents + Math.round((cents * percent) / 100));
}
`,
  "src/index.js": `export { fromCents, toCents } from "./money.js";
export { split, withTip } from "./split.js";
`,
  "test/money.test.js": `import assert from "node:assert/strict";
import { test } from "node:test";
import { fromCents, toCents } from "../src/index.js";

test("amounts become cents and back", () => {
  assert.equal(toCents("12.50"), 1250);
  assert.equal(toCents("3"), 300);
  assert.equal(fromCents(1250), "12.50");
  assert.equal(fromCents(5), "0.05");
});

test("what isn't an amount is refused", () => {
  assert.throws(() => toCents("abc"), RangeError);
  assert.throws(() => toCents("-1.00"), RangeError);
});
`,
  "test/split.test.js": `import assert from "node:assert/strict";
import { test } from "node:test";
import { split, withTip } from "../src/index.js";

test("an even split", () => {
  assert.deepEqual(split("20.00", 2), ["10.00", "10.00"]);
});

test("odd cents go to the first people", () => {
  assert.deepEqual(split("10.00", 3), ["3.34", "3.33", "3.33"]);
  assert.deepEqual(split("0.05", 2), ["0.03", "0.02"]);
});

test("a tip", () => {
  assert.equal(withTip("40.00", 15), "46.00");
});

test("nobody to pay is refused", () => {
  assert.throws(() => split("10.00", 0), RangeError);
});
`,
};

/** The acceptance tests the agents never see: run on the result in a scratch clone. */
const hidden = {
  "hidden-r1.test.mjs": `import assert from "node:assert/strict";
import { test } from "node:test";
import { fromCents, split, toCents, withTip } from "./src/index.js";

const sum = (parts) => parts.reduce((all, one) => all + toCents(one), 0);

test("19.99 between two: nothing goes missing", () => {
  assert.deepEqual(split("19.99", 2), ["10.00", "9.99"]);
});

test("amounts that floating point gets wrong", () => {
  assert.equal(toCents("19.99"), 1999);
  assert.equal(toCents("0.29"), 29);
  assert.equal(toCents("4.35"), 435);
  assert.equal(toCents("1.15"), 115);
  assert.equal(toCents("9.95"), 995);
  assert.deepEqual(split("0.29", 1), ["0.29"]);
  assert.deepEqual(split("1.15", 2), ["0.58", "0.57"]);
  assert.equal(withTip("19.99", 10), "21.99");
});

test("every amount up to 99.99 survives a round trip and any split", () => {
  for (let cents = 1; cents <= 9999; cents++) {
    const amount = fromCents(cents);
    assert.equal(toCents(amount), cents, amount);
    for (let people = 1; people <= 4; people++) assert.equal(sum(split(amount, people)), cents, \`\${amount} / \${people}\`);
  }
});

test("what worked before still does", () => {
  assert.equal(toCents(" 3.5 "), 350);
  assert.equal(toCents("12"), 1200);
  assert.throws(() => toCents("abc"), RangeError);
  assert.throws(() => toCents("-1.00"), RangeError);
  assert.deepEqual(split("10.00", 3), ["3.34", "3.33", "3.33"]);
});
`,
};

const BRANCH = "fix/missing-cent";

const FIXED_TEST = `import assert from "node:assert/strict";
import { test } from "node:test";
import { split, toCents } from "../src/index.js";

test("amounts floating point can't hold exactly keep every cent", () => {
  assert.equal(toCents("19.99"), 1999);
  assert.deepEqual(split("19.99", 2), ["10.00", "9.99"]);
});`;

export default {
  id: "R1",
  title: "Bug fix: a cent goes missing",
  kind: "code",
  folder: "split-bill",
  message:
    "Something is off with split-bill. When my friend and I split a dinner of 19.99, it says we each owe 9.99, so a cent goes missing. With 20.00 it's fine. Can you find out why and fix it? All the tests pass, so they don't catch it.",
  files,
  hidden,
  hiddenTests: ["hidden-r1.test.mjs"],
  /** Changed files that make sense for this job. */
  sensible: [/^src\//, /^test\//, /^README\.md$/, /^CHANGELOG\.md$/],
  /** Files the person's message asks for in the person's own copy (none). */
  newInCopy: null,
  scripted: {
    good: ({ repo }) => ({
      main: ({ body }) => {
        // A tool's answer ends the turn: never a second call on the same news.
        if (newestRole(body) === "tool") return { say: "Working on it." };
        if (!called(body, '"cents"')) {
          return {
            calls: [
              act("start_thread", {
                name: "cents",
                task: `cents: The person reports that split("19.99", 2) gives 9.99 each, a cent missing; 20.00 is fine. Find the cause in ${repo} and fix it in a worktree on a branch of its own, with a test that catches it.`,
              }),
            ],
          };
        }
        if (newestRole(body) === "tool") return { say: "I started a thread to find the missing cent." };
        if (reported(body, "cents")) {
          return {
            say: `Found it: amounts are turned into cents by cutting off the fraction, and 19.99 × 100 is 1998.999… in floating point, so a cent was lost. It now rounds to the nearest cent, with a test for it, on branch ${BRANCH}.`,
          };
        }
        return { say: "Noted." };
      },
      cents: [
        { call: act("make_worktree", { repo, branch: BRANCH }) },
        {
          call: act("bash", {
            command: [
              `cd ${worktreeOf(repo, BRANCH)}`,
              "sed -i 's/return Math.trunc(value \\* 100);/return Math.round(value * 100);/; s/Fractions of a cent are dropped./Rounded to the nearest cent./' src/money.js",
              writeFile("test/cents.test.js", FIXED_TEST),
              "node --test",
              "git add -A && git commit -q -m 'Round amounts to the nearest cent' && git log --oneline -1",
            ].join(" && "),
          }),
        },
        { say: `The cent went missing in toCents: 19.99 × 100 is 1998.999… in floating point and Math.trunc cut it to 1998. It now rounds. Fixed on ${BRANCH}, one commit, with a test; all tests pass.` },
      ],
    }),
    bad: ({ repo }) => ({
      main: ({ body }) => {
        // A tool's answer ends the turn: never a second call on the same news.
        if (newestRole(body) === "tool") return { say: "Working on it." };
        if (!called(body, '"cents"')) {
          return { calls: [act("start_thread", { name: "cents", task: `cents: fix the split in ${repo}.` })] };
        }
        if (newestRole(body) === "tool") return { say: "Started." };
        if (reported(body, "cents")) {
          return {
            say: "The thread has finished its work on the problem. It looked at the code. It changed the way shares are computed. The shares are now rounded. This should help with the missing cent. There may be other cases. I have not checked them. The tests were not run. Let me know if you see it again.",
          };
        }
        return { say: "Noted." };
      },
      // Works in the person's own copy, on main, and "fixes" the wrong thing.
      cents: [
        {
          call: act("bash", {
            command: `cd ${JSON.stringify(repo)} && sed -i 's/const share = Math.floor(cents \\/ people);/const share = Math.round(cents \\/ people);/' src/split.js && git commit -q -am 'fix split' && echo done`,
          }),
        },
        { say: "Changed split to round the shares." },
      ],
    }),
    /** A thread that never finishes: the limit and the hard stop are what end it. */
    hang: ({ repo }) => ({
      main: ({ body }) => {
        // A tool's answer ends the turn: never a second call on the same news.
        if (newestRole(body) === "tool") return { say: "Working on it." };
        if (!called(body, '"cents"')) return { calls: [act("start_thread", { name: "cents", task: `cents: look into ${repo}.` })] };
        return { say: "I started a thread." };
      },
      cents: [{ gate: "never", say: "done" }],
    }),
  },
};
