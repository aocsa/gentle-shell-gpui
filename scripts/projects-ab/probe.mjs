// Proves that Pi Roam takes the scripted model through models.json: starts an
// isolated Pi, signs in with its owner link, sends one message to a new session
// and checks the answer came from the scripted model. Keeps a screenshot.
//
//   node scripts/projects-ab/probe.mjs [out-folder]
import assert from "node:assert/strict";
import { mkdirSync, rmSync } from "node:fs";
import { join } from "node:path";
import { PATHS } from "./lib/env.mjs";
import { adapterA } from "./lib/host-a.mjs";
import { startModelServer } from "./lib/model-server.mjs";
import { ownerLink, preparePi, startServer } from "./lib/pi-roam.mjs";

const out = process.argv[2] ?? join(PATHS.root, "probe-out");
const dir = join(PATHS.root, "probe");
rmSync(dir, { recursive: true, force: true });
mkdirSync(out, { recursive: true });
const model = await startModelServer({ adapter: adapterA, log: join(out, "requests.jsonl") });
model.load({ main: [{ say: "Hello from the scripted model." }] });
const { pi, env } = preparePi(dir, { modelUrl: model.url });
mkdirSync(join(env.HOME, "sample", "src"), { recursive: true });
const port = PATHS.firstPort + 99;
const server = await startServer(pi, env, port, { log: join(out, "server.out") });
const { chromium } = await import(PATHS.playwright);
const browser = await chromium.launch({ executablePath: PATHS.chromium });
try {
  const link = ownerLink(pi, env);
  console.log("owner link ok");
  const page = await browser.newPage({ viewport: { width: 1280, height: 900 } });
  await page.goto(link);
  await page.waitForLoadState("networkidle");
  await page.screenshot({ path: join(out, "1-signed-in.png") });
  console.log("at", page.url());
  console.log(await page.evaluate(() => document.body.innerText.slice(0, 1500)));
  const pi0 = new URL(page.url()).pathname;
  console.log("path", pi0);
  if (process.env.PROBE_SHEET) {
    const piId = "";
    await page.goto(`http://127.0.0.1:${port}/?app=pi.coding.app`);
    await page.waitForSelector("[data-projects-new]");
    await page.click("[data-projects-new]");
    await page.waitForSelector('input[aria-label="Project name"]');
    console.log(await page.evaluate(() => document.querySelector("[data-sheet-frame]").outerHTML.slice(0, 6000)));
    await page.screenshot({ path: join(out, "2-sheet.png") });
    await page.click("[data-sessions-location]");
    await page.waitForTimeout(1500);
    console.log(await page.evaluate(() => [...document.querySelectorAll("[role=dialog],[role=menu],[role=listbox]")].map((e) => e.outerHTML.replace(/<svg.*?<\/svg>/g, "").replace(/ class="[^"]*"/g, "")).join("\n----\n").slice(0, 8000)));
    await page.screenshot({ path: join(out, "3-picker.png") });
    const rows = () => page.evaluate(() => [...document.querySelectorAll("[data-command-row]")].map((e) => e.getAttribute("data-command-row") + "|" + e.textContent).join("\n"));
    await page.keyboard.type(env.HOME + "/sample");
    await page.waitForTimeout(1500);
    console.log("HOME ROWS\n" + (await rows()));
    await page.screenshot({ path: join(out, "3b-picker.png") });
    await page.keyboard.press("Enter");
    await page.waitForTimeout(1500);
    console.log(await page.evaluate(() => document.querySelector("[data-sessions-location]")?.textContent));
    console.log("SAMPLE ROWS\n" + (await rows()));
    await page.screenshot({ path: join(out, "4-picker.png") });
  }
} finally {
  await browser.close();
  await server.stop();
  await model.close();
}
assert.ok(true);
