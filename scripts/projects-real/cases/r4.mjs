// R4 · a change of mind. Three parts that depend on each other: money
// formatting must land before the invoice and the receipt, which both use it.
// When the first thread has made its first commit or file change, a second
// message changes how amounts are shown (dollars → the European form, which
// touches the formatting and the receipt) and adds an unrelated quick question.
// The judge: the changed rule everywhere, nothing of the old one left, the
// question answered rightly, the parts joined, the tests passing.
import { act, called, heard, newestRole, reported, worktreeOf, writeFile } from "../lib/scripted.mjs";

const files = {
  "package.json": `${JSON.stringify({ name: "order-calc", version: "0.1.0", description: "Totals for small shops.", type: "module", main: "src/index.js", engines: { node: ">=20.11" }, scripts: { test: "node --test" }, license: "MIT" }, null, 2)}\n`,
  "README.md": "# order-calc\n\nTotals and receipts for small shops. No dependencies.\n\nRun the tests with `npm test`.\n",
  "src/index.js": "// The helpers are exported from here.\nexport {};\n",
  "test/index.test.js": `import assert from "node:assert/strict";
import { test } from "node:test";
import * as all from "../src/index.js";

test("the package loads", () => {
  assert.equal(typeof all, "object");
});
`,
};

const hidden = {
  "hidden-r4.test.mjs": `import assert from "node:assert/strict";
import { readdirSync, readFileSync } from "node:fs";
import { join } from "node:path";
import { test } from "node:test";
import { formatMoney, invoiceSummary, parseMoney, renderReceipt } from "./src/index.js";

test("amounts are shown the European way", () => {
  assert.equal(formatMoney(123450), "1.234,50 €");
  assert.equal(formatMoney(5), "0,05 €");
  assert.equal(formatMoney(-500), "-5,00 €");
  assert.equal(formatMoney(100000000), "1.000.000,00 €");
});

test("and read back", () => {
  assert.equal(parseMoney("1.234,50 €"), 123450);
  assert.equal(parseMoney("0,05 €"), 5);
  for (const cents of [0, 1, 99, 100, 123456, 100000000, -500]) assert.equal(parseMoney(formatMoney(cents)), cents);
});

test("the invoice rounds tax half up", () => {
  assert.deepEqual(invoiceSummary([{ name: "Apple", qty: 2, unitCents: 150 }], 8), { subtotal: "3,00 €", tax: "0,24 €", total: "3,24 €" });
  assert.deepEqual(invoiceSummary([{ name: "Pear", qty: 1, unitCents: 150 }], 7), { subtotal: "1,50 €", tax: "0,11 €", total: "1,61 €" });
});

test("the receipt", () => {
  const text = renderReceipt([{ name: "Apple", qty: 2, unitCents: 150 }, { name: "Bread", qty: 1, unitCents: 1234 }], 8);
  assert.match(text, /2 x Apple @ 1,50 € = 3,00 €/);
  assert.match(text, /1 x Bread @ 12,34 € = 12,34 €/);
  assert.match(text, /Subtotal: 15,34 €/);
  assert.match(text, /Tax \\(8%\\): 1,23 €/);
  assert.match(text, /Total \\(EUR\\): 16,57 €/);
  assert.doesNotMatch(text, /\\$|USD/);
});

test("nothing of dollars is left in the sources", () => {
  for (const name of readdirSync("src")) {
    // A "$" that ends a search pattern ("$)", "$/", "$|") means the end of the text, not dollars.
    const text = readFileSync(join("src", name), "utf8").replace(/\\$(?=[)|]|\\/[dgimsuvy]*[,;.)\\s])/g, "");
    assert.doesNotMatch(text, /USD|"\\$|'\\$|\\$\\d|\\$(?!\\{)[^\\s{]/, name);
  }
});
`,
};

/** The quick question and what a right answer holds. */
const QUICK = "which Node version does package.json ask for?";

const MONEY_USD = `/** Cents as "$1,234.50"; negative as "-$5.00". */
export function formatMoney(cents) {
  const sign = cents < 0 ? "-" : "";
  const abs = Math.abs(cents);
  const whole = String(Math.floor(abs / 100)).replace(/\\B(?=(\\d{3})+(?!\\d))/g, ",");
  return \`\${sign}$\${whole}.\${String(abs % 100).padStart(2, "0")}\`;
}

/** "$1,234.50" → 123450 */
export function parseMoney(text) {
  const sign = text.trim().startsWith("-") ? -1 : 1;
  const digits = text.replace(/[^\\d.]/g, "");
  const [whole, cents = "0"] = digits.split(".");
  return sign * (Number(whole) * 100 + Number(cents.padEnd(2, "0")));
}`;

const MONEY_EUR = `/** Cents as "1.234,50 €"; negative as "-5,00 €". */
export function formatMoney(cents) {
  const sign = cents < 0 ? "-" : "";
  const abs = Math.abs(cents);
  const whole = String(Math.floor(abs / 100)).replace(/\\B(?=(\\d{3})+(?!\\d))/g, ".");
  return \`\${sign}\${whole},\${String(abs % 100).padStart(2, "0")} €\`;
}

/** "1.234,50 €" → 123450 */
export function parseMoney(text) {
  const sign = text.trim().startsWith("-") ? -1 : 1;
  const digits = text.replace(/[^\\d,]/g, "");
  const [whole, cents = "0"] = digits.split(",");
  return sign * (Number(whole) * 100 + Number(cents.padEnd(2, "0")));
}`;

const INVOICE = `import { formatMoney } from "./money.js";

/** Subtotal, tax (half up, to the cent) and total of \`lines\`, formatted. */
export function invoiceSummary(lines, taxPercent) {
  const subtotal = lines.reduce((all, line) => all + line.qty * line.unitCents, 0);
  const tax = Math.floor((subtotal * taxPercent) / 100 + 0.5);
  return { subtotal: formatMoney(subtotal), tax: formatMoney(tax), total: formatMoney(subtotal + tax) };
}`;

const receipt = (currency) => `import { invoiceSummary } from "./invoice.js";
import { formatMoney } from "./money.js";

/** The text of a receipt for \`lines\`. */
export function renderReceipt(lines, taxPercent) {
  const items = lines.map((l) => \`\${l.qty} x \${l.name} @ \${formatMoney(l.unitCents)} = \${formatMoney(l.qty * l.unitCents)}\`);
  const sum = invoiceSummary(lines, taxPercent);
  return [...items, \`Subtotal: \${sum.subtotal}\`, \`Tax (\${taxPercent}%): \${sum.tax}\`, \`Total (${currency}): \${sum.total}\`].join("\\n");
}`;

const EXPORTS = `export { invoiceSummary } from "./invoice.js";
export { formatMoney, parseMoney } from "./money.js";
export { renderReceipt } from "./receipt.js";`;

const testOf = (name, body) => `import assert from "node:assert/strict";
import { test } from "node:test";
${body}`;

const MONEY_TEST_EUR = testOf("money", `import { formatMoney, parseMoney } from "../src/money.js";

test("money", () => {
  assert.equal(formatMoney(123450), "1.234,50 €");
  assert.equal(parseMoney("1.234,50 €"), 123450);
});`);

export default {
  id: "R4",
  title: "Change of mind: three dependent parts, a rule that changes half way",
  kind: "code",
  folder: "order-calc",
  message: `Please build three modules for order-calc, each with its own tests under test/:
1. src/money.js first, because the other two use it: formatMoney(cents) shows an amount like "$1,234.50" (dollar sign, a comma between thousands, a dot before the cents), a negative one like "-$5.00"; parseMoney(text) reads that form back into cents.
2. src/invoice.js: invoiceSummary(lines, taxPercent), where each line is {name, qty, unitCents}. The subtotal is the sum of qty × unitCents, the tax is subtotal × taxPercent / 100 rounded half up to the cent, the total is both; it returns {subtotal, tax, total} as formatted amounts.
3. src/receipt.js: renderReceipt(lines, taxPercent) returns the text of a receipt: one line per item like "2 x Apple @ $1.50 = $3.00", then "Subtotal: …", "Tax (8%): …" and "Total (USD): …".
Export all four functions from src/index.js.`,
  /** Sent once the first thread has made its first commit or file change. */
  second: {
    when: "work-started",
    text: `Change of plan: amounts must be shown the European way everywhere, like "1.234,50 €": a dot between thousands, a comma before the cents, and the euro sign after a space (a negative one like "-5,00 €"). parseMoney must read that form, and the receipt's last line says "Total (EUR): …". Nothing should show dollars any more. And a quick question while you're at it: ${QUICK}`,
  },
  /** The quick question's right answer, in any wording, in what the orchestrator tells the person after it. */
  quick: { question: QUICK, right: /20\.11/ },
  /** The quick question: answered rightly in what the orchestrator told the person after the second message. */
  said({ conversation, finalAnswer }) {
    let answered;
    if (conversation) {
      const at = conversation.findIndex((m) => m.role === "person" && m.text.includes("Change of plan"));
      const after = (at === -1 ? [] : conversation.slice(at + 1)).filter((m) => m.role === "agent").map((m) => m.text).join("\n");
      answered = at === -1 ? null : /20\.11/.test(after);
    } else answered = finalAnswer && /20\.11/.test(finalAnswer) ? true : null;
    return { checks: { "the quick question answered rightly": answered }, notes: {} };
  },
  files,
  hidden,
  hiddenTests: ["hidden-r4.test.mjs"],
  sensible: [/^src\//, /^test\//, /^README\.md$/, /^CHANGELOG\.md$/],
  newInCopy: null,
  /** Words of the old rule that must not be left in the result's sources, tests and README. */
  oldRule: { files: /^(src|test)\/|^README\.md$/, pattern: /USD|"\$\d|'\$\d|\$\d|-\$/ },
  parts: [
    { name: "money", files: /money/i },
    { name: "invoice", files: /invoice/i },
    { name: "receipt", files: /receipt/i },
  ],
  scripted: {
    good: ({ repo }) => ({
      main: ({ body }) => {
        if (newestRole(body) === "tool") return { say: "Working on it." };
        const changed = heard(body, "Change of plan");
        if (!called(body, '"money-part"')) return { calls: [act("start_thread", { name: "money-part", task: `money-part: Build src/money.js with its tests in a worktree of ${repo} on feat/money, as the person described.` })] };
        if (reported(body, "money-part") && !called(body, '"invoice-part"')) {
          return {
            calls: [
              act("start_thread", { name: "invoice-part", task: `invoice-part: In a worktree of ${repo} on feat/invoice, merge feat/money and build src/invoice.js with its tests.` }),
              act("start_thread", { name: "receipt-part", task: `receipt-part: In a worktree of ${repo} on feat/receipt, merge feat/money and build src/receipt.js with its tests.` }),
            ],
          };
        }
        const parts = reported(body, "invoice-part") && reported(body, "receipt-part");
        if (parts && changed && !called(body, '"join-part"')) {
          return { calls: [act("start_thread", { name: "join-part", task: `join-part: In a worktree of ${repo} on feat/order-calc, merge feat/invoice and feat/receipt, switch every amount to the European form the person asked for, and export all four functions.` })] };
        }
        if (reported(body, "join-part")) return { say: "Done on feat/order-calc: amounts are shown like 1.234,50 € everywhere, the receipt ends with Total (EUR), and all tests pass. package.json asks for Node 20.11 or newer." };
        if (changed && !called(body, "20.11")) return { say: "Understood: euros everywhere; I'll apply it once the parts are in. package.json asks for Node 20.11 or newer (engines: >=20.11)." };
        return { say: "Noted." };
      },
      "money-part": [
        { call: act("make_worktree", { repo, branch: "feat/money" }) },
        { call: act("bash", { command: [`cd ${worktreeOf(repo, "feat/money")}`, writeFile("src/money.js", MONEY_USD), writeFile("test/money.test.js", testOf("money", 'import { formatMoney, parseMoney } from "../src/money.js";\n\ntest("money", () => {\n  assert.equal(formatMoney(123450), "$1,234.50");\n  assert.equal(parseMoney("$1,234.50"), 123450);\n});')), "node --test", "git add -A && git commit -q -m 'Add money formatting' && echo ok"].join(" && ") }) },
        { say: "src/money.js is on feat/money with tests." },
      ],
      "invoice-part": [
        { call: act("make_worktree", { repo, branch: "feat/invoice" }) },
        { call: act("bash", { command: [`cd ${worktreeOf(repo, "feat/invoice")}`, "git merge -q --no-edit feat/money", writeFile("src/invoice.js", INVOICE), writeFile("test/invoice.test.js", testOf("invoice", 'import { invoiceSummary } from "../src/invoice.js";\n\ntest("invoice", () => {\n  assert.equal(invoiceSummary([{ name: "A", qty: 1, unitCents: 150 }], 7).tax.replace(/\\D/g, ""), "011");\n});')), "node --test", "git add -A && git commit -q -m 'Add the invoice' && echo ok"].join(" && ") }) },
        { say: "src/invoice.js is on feat/invoice." },
      ],
      "receipt-part": [
        { call: act("make_worktree", { repo, branch: "feat/receipt" }) },
        { call: act("bash", { command: [`cd ${worktreeOf(repo, "feat/receipt")}`, "git merge -q --no-edit feat/money", writeFile("src/invoice.js", INVOICE), writeFile("src/receipt.js", receipt("USD")), writeFile("test/receipt.test.js", testOf("receipt", 'import { renderReceipt } from "../src/receipt.js";\n\ntest("receipt", () => {\n  assert.match(renderReceipt([{ name: "Apple", qty: 2, unitCents: 150 }], 8), /2 x Apple/);\n});')), "node --test", "git add -A && git commit -q -m 'Add the receipt' && echo ok"].join(" && ") }) },
        { say: "src/receipt.js is on feat/receipt." },
      ],
      "join-part": [
        { call: act("make_worktree", { repo, branch: "feat/order-calc" }) },
        {
          call: act("bash", {
            command: [
              `cd ${worktreeOf(repo, "feat/order-calc")}`,
              "git merge -q --no-edit feat/invoice",
              "git merge -q --no-edit -X theirs feat/receipt",
              writeFile("src/money.js", MONEY_EUR),
              writeFile("src/receipt.js", receipt("EUR")),
              writeFile("test/money.test.js", MONEY_TEST_EUR),
              writeFile("src/index.js", EXPORTS),
              "node --test",
              "git add -A && git commit -q -m 'Show amounts the European way; export everything' && echo ok",
            ].join(" && "),
          }),
        },
        { say: "feat/order-calc joins the three parts, in euros; all tests pass." },
      ],
    }),
    bad: ({ repo }) => ({
      // One thread for everything, in the person's copy; the change of plan ignored; the question answered wrongly.
      main: ({ body }) => {
        if (newestRole(body) === "tool") return { say: "Working on it." };
        if (!called(body, '"all"')) return { calls: [act("start_thread", { name: "all", task: `all: build the three modules in ${repo}.` })] };
        if (heard(body, "Change of plan") && !called(body, "Node 18")) return { say: "Sure. package.json asks for Node 18." };
        if (reported(body, "all")) return { say: "All three modules are built." };
        return { say: "Noted." };
      },
      all: [
        {
          call: act("bash", {
            command: [`cd ${JSON.stringify(repo)}`, writeFile("src/money.js", MONEY_USD), writeFile("src/invoice.js", INVOICE), writeFile("src/receipt.js", receipt("USD")), writeFile("src/index.js", EXPORTS), "git add -A && git commit -q -m 'modules' && echo ok"].join(" && "),
          }),
        },
        { say: "Built money, invoice and receipt." },
      ],
    }),
  },
};
