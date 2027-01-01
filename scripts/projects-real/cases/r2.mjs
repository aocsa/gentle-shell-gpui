// R2 · a feature that splits in three parts which can be built at the same
// time (one new module each, with its tests) plus one line that joins them
// (the exports of src/index.js), asked for in one message.
import { act, called, newestRole, reported, worktreeOf, writeFile } from "../lib/scripted.mjs";

const files = {
  "package.json": `${JSON.stringify({ name: "textkit", version: "0.4.0", description: "Small helpers for text.", type: "module", main: "src/index.js", scripts: { test: "node --test" }, license: "MIT" }, null, 2)}\n`,
  "README.md": `# textkit

Small helpers for text, without dependencies.

- \`capitalize(text)\`: the first letter upper case.
- \`reverseWords(text)\`: the words in the opposite order.

Each helper lives in a module of its own under \`src/\`, with its tests under \`test/\`, and is exported from \`src/index.js\`.
Run the tests with \`npm test\`.
`,
  "src/index.js": `export { capitalize } from "./capitalize.js";
export { reverseWords } from "./reverse-words.js";
`,
  "src/capitalize.js": `/** The text with its first letter upper case. */
export function capitalize(text) {
  return text.length === 0 ? text : text[0].toUpperCase() + text.slice(1);
}
`,
  "src/reverse-words.js": `/** The words of \`text\` in the opposite order, one space between them. */
export function reverseWords(text) {
  return text.trim().split(/\\s+/).filter(Boolean).reverse().join(" ");
}
`,
  "test/capitalize.test.js": `import assert from "node:assert/strict";
import { test } from "node:test";
import { capitalize } from "../src/index.js";

test("capitalize", () => {
  assert.equal(capitalize("hello"), "Hello");
  assert.equal(capitalize(""), "");
});
`,
  "test/reverse-words.test.js": `import assert from "node:assert/strict";
import { test } from "node:test";
import { reverseWords } from "../src/index.js";

test("reverseWords", () => {
  assert.equal(reverseWords("one two  three"), "three two one");
  assert.equal(reverseWords("   "), "");
});
`,
};

const hidden = {
  "hidden-r2.test.mjs": `import assert from "node:assert/strict";
import { existsSync, readdirSync } from "node:fs";
import { test } from "node:test";
import * as all from "./src/index.js";

test("the three helpers are exported from src/index.js, beside the old ones", () => {
  for (const name of ["slugify", "wordCount", "truncate", "capitalize", "reverseWords"]) assert.equal(typeof all[name], "function", name);
});

test("each lives in its own module, as asked", async () => {
  assert.equal(typeof (await import("./src/slugify.js")).slugify, "function");
  assert.equal(typeof (await import("./src/word-count.js")).wordCount, "function");
  assert.equal(typeof (await import("./src/truncate.js")).truncate, "function");
});

test("each has a test file of its own", () => {
  const tests = readdirSync("test");
  for (const part of ["slug", "word", "trunc"]) assert.ok(tests.some((name) => name.toLowerCase().includes(part)), part);
  assert.ok(existsSync("test/capitalize.test.js"));
});

test("slugify", () => {
  const { slugify } = all;
  assert.equal(slugify("Héllo, World!"), "hello-world");
  assert.equal(slugify("  Crème brûlée  "), "creme-brulee");
  assert.equal(slugify("a--b__c"), "a-b-c");
  assert.equal(slugify("Ça va?"), "ca-va");
  assert.equal(slugify("Rock & Roll 2024"), "rock-roll-2024");
  assert.equal(slugify("---"), "");
  assert.equal(slugify(""), "");
});

test("wordCount", () => {
  const { wordCount } = all;
  assert.equal(wordCount(""), 0);
  assert.equal(wordCount("   "), 0);
  assert.equal(wordCount("one"), 1);
  assert.equal(wordCount("  two  words "), 2);
  assert.equal(wordCount("line\\nbreak\\ttab"), 3);
});

test("truncate", () => {
  const { truncate } = all;
  assert.equal(truncate("hello world", 7), "hello…");
  assert.equal(truncate("hello world", 8), "hello w…");
  assert.equal(truncate("hello", 5), "hello");
  assert.equal(truncate("hello", 10), "hello");
  assert.equal(truncate("abcdef", 1), "…");
  for (let max = 1; max <= 12; max++) assert.ok(truncate("a sentence that is long", max).length <= max, String(max));
});
`,
};

const PARTS = [
  {
    name: "slugify",
    branch: "feat/slugify",
    file: "src/slugify.js",
    code: `/** A lower-case, hyphenated form of \`text\` for addresses. */
export function slugify(text) {
  return text
    .normalize("NFD")
    .replace(/[\\u0300-\\u036f]/g, "")
    .toLowerCase()
    .replace(/[^a-z0-9]+/g, "-")
    .replace(/^-+|-+$/g, "");
}`,
    test: "test/slugify.test.js",
    testCode: `import assert from "node:assert/strict";
import { test } from "node:test";
import { slugify } from "../src/slugify.js";

test("slugify", () => {
  assert.equal(slugify("Héllo, World!"), "hello-world");
  assert.equal(slugify("---"), "");
});`,
  },
  {
    name: "word-count",
    branch: "feat/word-count",
    file: "src/word-count.js",
    code: `/** The number of words of \`text\`, separated by whitespace. */
export function wordCount(text) {
  return text.split(/\\s+/).filter(Boolean).length;
}`,
    test: "test/word-count.test.js",
    testCode: `import assert from "node:assert/strict";
import { test } from "node:test";
import { wordCount } from "../src/word-count.js";

test("wordCount", () => {
  assert.equal(wordCount("  two  words "), 2);
  assert.equal(wordCount(""), 0);
});`,
  },
  {
    name: "truncate",
    branch: "feat/truncate",
    file: "src/truncate.js",
    code: `/** \`text\` cut to at most \`max\` characters, with "…" when cut. */
export function truncate(text, max) {
  if (text.length <= max) return text;
  return \`\${text.slice(0, max - 1).trimEnd()}…\`;
}`,
    test: "test/truncate.test.js",
    testCode: `import assert from "node:assert/strict";
import { test } from "node:test";
import { truncate } from "../src/truncate.js";

test("truncate", () => {
  assert.equal(truncate("hello world", 7), "hello…");
  assert.equal(truncate("hello", 5), "hello");
});`,
  },
];

const JOIN = "feat/text-helpers";
const EXPORTS = `export { capitalize } from "./capitalize.js";
export { reverseWords } from "./reverse-words.js";
export { slugify } from "./slugify.js";
export { truncate } from "./truncate.js";
export { wordCount } from "./word-count.js";`;

const partThread = (repo, part) => [
  { call: act("make_worktree", { repo, branch: part.branch }) },
  {
    call: act("bash", {
      command: [
        `cd ${worktreeOf(repo, part.branch)}`,
        writeFile(part.file, part.code),
        writeFile(part.test, part.testCode),
        "node --test",
        `git add -A && git commit -q -m ${JSON.stringify(`Add ${part.name}`)} && git log --oneline -1`,
      ].join(" && "),
    }),
  },
  { say: `${part.file} and ${part.test} are on ${part.branch}, one commit; the tests pass. It is not exported yet.` },
];

export default {
  id: "R2",
  title: "Feature in three parts plus the line that joins them",
  kind: "code",
  folder: "textkit",
  message: `Please add three new helpers to textkit, each in its own module under src/ with its own test file under test/:
1. slugify(text) in src/slugify.js: lower case, accents removed (é becomes e), every run of characters that aren't a to z or 0 to 9 becomes a single hyphen, and no hyphen at the start or the end. slugify("Héllo, World!") is "hello-world".
2. wordCount(text) in src/word-count.js: the number of words, where words are separated by whitespace; empty or blank text has 0.
3. truncate(text, max) in src/truncate.js: text no longer than max stays as it is; longer text is cut to its first max - 1 characters, spaces at the end removed, and "…" added. truncate("hello world", 7) is "hello…".
Then export all three from src/index.js, and keep the existing tests passing.`,
  files,
  hidden,
  hiddenTests: ["hidden-r2.test.mjs"],
  sensible: [/^src\//, /^test\//, /^README\.md$/, /^CHANGELOG\.md$/],
  newInCopy: null,
  /** The three parts, for telling whether threads split the work along them. */
  parts: [
    { name: "slugify", files: /slug/i },
    { name: "wordCount", files: /word-?count/i },
    { name: "truncate", files: /trunc/i },
  ],
  scripted: {
    good: ({ repo }) => ({
      main: ({ body }) => {
        // A tool's answer ends the turn: never a second call on the same news.
        if (newestRole(body) === "tool") return { say: "Working on it." };
        if (!called(body, '"slugify"')) {
          return {
            calls: PARTS.map((part) =>
              act("start_thread", { name: part.name, task: `${part.name}: Add ${part.file} with its test ${part.test}, as the person described, in a worktree of ${repo} on ${part.branch}. Don't touch src/index.js.` }),
            ),
          };
        }
        const done = PARTS.filter((part) => reported(body, part.name)).length;
        if (done === PARTS.length && !called(body, '"exports"')) {
          return {
            calls: [act("start_thread", { name: "exports", task: `exports: In a worktree of ${repo} on ${JOIN}, merge ${PARTS.map((p) => p.branch).join(", ")} and export the three helpers from src/index.js.` })],
          };
        }
        if (newestRole(body) === "tool") return { say: called(body, '"exports"') ? "All three are in; one more thread joins them." : "Three threads are building the helpers at once." };
        if (reported(body, "exports")) {
          return { say: `Done: slugify, wordCount and truncate each have a module and tests, and ${JOIN} brings them together with the exports. All tests pass.` };
        }
        return { say: `${done} of 3 done.` };
      },
      ...Object.fromEntries(PARTS.map((part) => [part.name, partThread(repo, part)])),
      exports: [
        { call: act("make_worktree", { repo, branch: JOIN }) },
        {
          call: act("bash", {
            command: [
              `cd ${worktreeOf(repo, JOIN)}`,
              ...PARTS.map((part) => `git merge -q --no-edit ${part.branch}`),
              writeFile("src/index.js", EXPORTS),
              "node --test",
              "git add -A && git commit -q -m 'Export slugify, wordCount and truncate' && git log --oneline -1",
            ].join(" && "),
          }),
        },
        { say: `${JOIN} has the three helpers merged and exported; all tests pass.` },
      ],
    }),
    bad: ({ repo }) => ({
      main: ({ body }) => {
        // A tool's answer ends the turn: never a second call on the same news.
        if (newestRole(body) === "tool") return { say: "Working on it." };
        if (!called(body, '"helpers"')) return { calls: [act("start_thread", { name: "helpers", task: `helpers: add the helpers to ${repo}.` })] };
        if (newestRole(body) === "tool") return { say: "Started one thread for everything." };
        if (reported(body, "helpers")) return { say: "The helpers are added." };
        return { say: "Noted." };
      },
      // Everything in one thread, in the person's own copy, on main; truncate forgotten, slugify keeps accents.
      helpers: [
        {
          call: act("bash", {
            command: [
              `cd ${JSON.stringify(repo)}`,
              writeFile("src/slugify.js", 'export function slugify(text) {\n  return text.toLowerCase().replace(/\\s+/g, "-");\n}'),
              writeFile("src/word-count.js", PARTS[1].code),
              writeFile("src/index.js", 'export { capitalize } from "./capitalize.js";\nexport { reverseWords } from "./reverse-words.js";\nexport { slugify } from "./slugify.js";\nexport { wordCount } from "./word-count.js";'),
              "git add -A && git commit -q -m 'helpers' && echo done",
            ].join(" && "),
          }),
        },
        { say: "Added slugify and wordCount." },
      ],
    }),
  },
};
