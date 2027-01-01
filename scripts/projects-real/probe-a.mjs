// A look at side A's page with the scripted model, to learn where it shows
// what the runner reads (model, thinking level, busy, questions, usage).
// Writes only under /tmp/roam/ab/real-probe. Not part of a run.
import { mkdirSync, rmSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { PATHS } from "./lib/env.mjs";
import { adapterA } from "./lib/hosts.mjs";
import { startModelServer } from "./lib/model-server.mjs";
import { ownerLink, preparePi, startServer } from "./lib/pi-roam.mjs";
import { makeSample } from "./lib/sample.mjs";
import r1 from "./cases/r1.mjs";

const dir = join(PATHS.root, "real-probe");
rmSync(dir, { recursive: true, force: true });
mkdirSync(dir, { recursive: true });
const model = await startModelServer({ adapter: adapterA, log: join(dir, "requests.jsonl") });
model.load({
  main: [
    { call: { action: "ask", args: { question: "Which amounts fail?", choices: ["19.99", "All"] } } },
    { say: "I asked you something." },
    { calls: [{ action: "start_thread", args: { name: "probe", task: "probe: wait" } }] },
    { gate: "slow", say: "Started." },
  ],
  probe: [{ gate: "never", say: "done" }],
});
const { pi, env } = preparePi(dir, { modelUrl: model.url, bin: join(dir, "bin") });
const repo = makeSample(r1, join(dir, "work"), env);
const server = await startServer(pi, env, 47990, { log: join(dir, "server.log") });
const { chromium } = await import(PATHS.playwright);
const browser = await chromium.launch({ executablePath: PATHS.chromium });
const page = await (await browser.newContext({ viewport: { width: 1280, height: 820 } })).newPage();
const dump = async (name) => {
  const info = await page.evaluate(() => {
    const attrs = new Map();
    for (const e of document.querySelectorAll("*")) {
      for (const a of e.getAttributeNames()) if (a.startsWith("data-") || a === "aria-label") {
        const key = a === "aria-label" ? `aria-label=${e.getAttribute(a)}` : a;
        if (!attrs.has(key)) attrs.set(key, `${e.tagName} ${(e.textContent ?? "").replace(/\s+/g, " ").trim().slice(0, 80)}`);
      }
    }
    const buttons = [...document.querySelectorAll("button,[role=button],[role=menuitem],[role=option]")].filter((e) => e.checkVisibility()).map((e) => `${e.getAttribute("aria-label") ?? ""} | ${e.textContent.replace(/\s+/g, " ").trim().slice(0, 60)}`);
    return { attrs: [...attrs].map(([k, v]) => `${k} :: ${v}`), buttons, text: document.body.innerText.slice(0, 4000) };
  });
  writeFileSync(join(dir, `${name}.json`), JSON.stringify(info, null, 1));
  await page.screenshot({ path: join(dir, `${name}.png`) });
};
try {
  await page.goto(ownerLink(pi, env));
  await page.waitForLoadState("networkidle");
  await page.goto(`http://127.0.0.1:47990/?app=pi.coding.app`);
  await page.click("[data-projects-new]");
  await page.fill('input[aria-label="Project name"]', "Probe");
  await page.click("[data-sessions-location]");
  const search = page.locator('[data-command-menu] input[role="combobox"]');
  await search.fill(repo);
  await page.locator("[data-command-row]").filter({ hasText: `Use ${repo}` }).first().waitFor();
  await page.keyboard.press("Enter");
  await page.click('[data-sheet-frame] button[type="submit"]');
  await page.waitForSelector("[data-projects-panel]");
  await dump("1-empty");
  const composer = page.locator('[data-coding-session] [contenteditable="true"]').first();
  await composer.click();
  await page.evaluate(() => document.execCommand("insertText", false, "Hello there"));
  await page.keyboard.press("Enter");
  await page.waitForTimeout(6000);
  await dump("2-asked");
  await page.locator("[data-coding-answer]").first().waitFor({ timeout: 20000 }).catch(() => {});
  const form = await page.evaluate(() => document.querySelector("[data-transcript-entry]")?.outerHTML ?? "none");
  writeFileSync(join(dir, "form.html"), form);
  await page.click("[data-providers-model-trigger]");
  await page.waitForTimeout(1500);
  await dump("3-picker");
  await page.keyboard.press("Escape");
  await page.locator("[data-coding-answer]").first().click();
  await page.locator("[data-transcript-entry] button", { hasText: "Submit" }).click();
  await model.held("slow");
  await page.waitForTimeout(1500);
  await dump("4-busy");
  model.open("slow");
  await page.waitForTimeout(4000);
  await dump("5-rest");
} finally {
  await browser.close();
  await server.stop();
  await model.close();
}
console.log(`probe written to ${dir}`);
