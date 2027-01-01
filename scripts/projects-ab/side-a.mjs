// Side A: the original. A real, isolated Pi Roam server with pi-roam-projects,
// driven as a person drives it, in Chromium. Every driver method is what
// `side-b.mjs` must offer too (see DRIVER in `driver.mjs`).
import { join } from "node:path";
// The page is as large as side B's window (lib/app-window.mjs), so the pictures compare directly.
import { HEIGHT, WIDTH } from "./lib/app-window.mjs";
import { PATHS } from "./lib/env.mjs";
import { adapterA, entriesOfMessageA, markOf, TOOL_NAMES_A } from "./lib/host-a.mjs";
import { readChat, readContext, readPanel } from "./lib/page-read.mjs";
import { ownerLink, preparePi, serverLog, startServer } from "./lib/pi-roam.mjs";

export const adapter = adapterA;
export const entriesOfMessage = entriesOfMessageA;
export const TOOL_NAMES = TOOL_NAMES_A;
/** The news marks this side's prompts gave, for the `news-mark` rule. */
export const marksOf = (records) => [...new Set(records.map((record) => markOf(record.body)).filter(Boolean))];
/** Where the original puts worktrees: `~/.pi-projects`. */
export const worktreeRoot = (home) => `${home}/.pi-projects`;

const COMPOSER = '[data-coding-session] [contenteditable="true"]';
const THREAD_COMPOSER = '[data-projects-thread-view] [contenteditable="true"]';

/**
 * Opens side A for one case. `run` = { dir, out, model, bin, port, env? }.
 * Answers the driver.
 */
export async function open(run) {
  const { pi, env } = preparePi(run.dir, { modelUrl: run.model.url, bin: run.bin, extraEnv: run.extraEnv });
  const log = join(run.out, "server-a.log");
  let server = await startServer(pi, env, run.port, { log });
  const { chromium } = await import(PATHS.playwright);
  const browser = await chromium.launch({ executablePath: PATHS.chromium });
  const context = await browser.newContext({ viewport: { width: WIDTH, height: HEIGHT }, colorScheme: "light" });
  // A clock the case can move (B6): the page's own, which says how long a thread was quiet.
  if (run.clock) await context.clock.install();
  const errors = [];
  const newPage = async () => {
    const one = await context.newPage();
    one.on("pageerror", (error) => errors.push(String(error)));
    one.setDefaultTimeout(60_000);
    return one;
  };
  // The window can be closed and opened again (G14): every step reads `page` anew.
  let page = await newPage();
  const base = `http://127.0.0.1:${run.port}`;
  await page.goto(ownerLink(pi, env));
  await page.waitForLoadState("networkidle");
  /** The session address of each project by name, and the one shown now. */
  const sessions = new Map();
  let current;

  const wait = (fn, arg, what, timeout = 60_000) =>
    page.waitForFunction(fn, arg, { timeout, polling: 100 }).catch((error) => {
      throw new Error(`side A: ${what}: ${error.message.split("\n")[0]}`);
    });
  const type = async (selector, text) => {
    await page.click(selector);
    // insertText keeps long and many-line text as one paste.
    await page.evaluate((words) => document.execCommand("insertText", false, words), text);
  };
  const toProject = async (name) => {
    const path = name === undefined ? current : sessions.get(name);
    if (path === undefined) throw new Error(`side A: no project ${name}`);
    if (!page.url().startsWith(`${base}${path}?`) && page.url() !== `${base}${path}`) {
      await page.goto(`${base}${path}?app=pi.coding.app`);
    }
    current = path;
    const shown = "[data-projects-panel], [data-projects-thread-view]";
    if (await page.locator(shown).count()) return;
    // The panel is a tab beside the session's other side parts.
    const tab = page.locator('[role="tab"]', { hasText: "Project" });
    await tab.first().waitFor({ timeout: 15_000 }).catch(() => {});
    if (await tab.count()) await tab.first().click();
    await page.locator(shown).first().waitFor();
  };
  const toThreads = async () => {
    await toProject();
    const back = page.locator('[data-projects-thread-view] [aria-label="Back to threads"]');
    if (await back.count()) await back.first().click();
    await page.waitForSelector("[data-projects-panel]");
    const tab = page.locator('[data-projects-tab="threads"]');
    if ((await tab.count()) && (await tab.getAttribute("aria-selected")) !== "true") await tab.click();
    // Resolved threads start folded: every group is read unfolded.
    for (const folded of await page.locator('[data-projects-group] > h3 > button[aria-expanded="false"]').all()) await folded.click().catch(() => {});
  };
  const row = (name) => page.locator("[data-projects-row-of]", { has: page.locator(`[data-projects-thread]`, { hasText: name }) });
  const openThread = async (name) => {
    await toThreads();
    const button = page.locator("[data-projects-thread]").filter({ hasText: name }).first();
    await button.click();
    await page.waitForSelector("[data-projects-thread-view]");
  };
  /** Clicks what `selector` finds at `index`, also while it shows only on hover. */
  const clickAt = async (selector, index = 0) => {
    await page.locator(selector).nth(index).waitFor({ state: "attached" });
    await page.evaluate(([one, at]) => document.querySelectorAll(one)[at].click(), [selector, index]);
  };
  /** Opens the menu of the first session the tree shows (a listed project's row there is hidden). */
  const visibleItemMenu = async () => {
    await wait(() => [...document.querySelectorAll("[data-coding-places] [data-coding-item]")].some((e) => e.checkVisibility()), undefined, "a session in the tree");
    await page.evaluate(() =>
      [...document.querySelectorAll("[data-coding-places] [data-coding-item]")].find((e) => e.checkVisibility()).querySelector("[data-coding-more]").click(),
    );
  };
  /** Presses the last visible button or link whose words start with `text`. */
  const press = async (text) => {
    await wait(
      (words) => [...document.querySelectorAll("button, a, [role=menuitem]")].some((e) => e.checkVisibility() && e.textContent.trim().startsWith(words) && !e.disabled),
      text,
      `a button ${text}`,
    );
    await page.evaluate((words) => {
      [...document.querySelectorAll("button, a, [role=menuitem]")].findLast((e) => e.checkVisibility() && e.textContent.trim().startsWith(words)).click();
    }, text);
  };
  const toTab = async (tab) => {
    await toThreads();
    await page.click(`[data-projects-tab="${tab}"]`);
  };

  const driver = {
    side: "a",
    get page() {
      return page;
    },
    errors,
    log: () => serverLog(pi),
    async createProject(name, { folder } = {}) {
      await page.goto(`${base}/?app=pi.coding.app`);
      await page.click("[data-projects-new]");
      await page.fill('input[aria-label="Project name"]', name);
      if (folder !== undefined) {
        await page.click("[data-sessions-location]");
        const search = page.locator('[data-command-menu] input[role="combobox"]');
        await search.waitFor();
        await search.fill(folder);
        await page.locator("[data-command-row]").filter({ hasText: `Use ${folder}` }).first().waitFor();
        await page.keyboard.press("Enter");
        await wait(() => !document.querySelector("[data-command-menu]"), undefined, "the folder to be chosen");
      }
      await page.click('[data-sheet-frame] button[type="submit"]');
      await page.waitForSelector("[data-projects-panel]");
      await wait(() => /\/w\/[^/]+\/[^/?]+/.test(location.pathname), undefined, "the project's address");
      const path = new URL(page.url()).pathname.split("/").slice(0, 4).join("/");
      sessions.set(name, path);
      current = path;
      return { name };
    },
    /** Tries to make the current project's session a project again, as a person would. */
    async makeProjectAgain() {
      await toProject();
      await clickAt("[data-projects-row] [data-coding-more]");
      await press("Settings");
      await press("New here");
      await wait(() => document.querySelector("[data-sheet-frame]")?.textContent.includes("Configuration"), undefined, "the New here sheet");
      await press("Configuration");
      await press("Project with threads");
      await page.waitForTimeout(800);
      const sheet = await page.evaluate(() => {
        const frame = document.querySelector("[data-sheet-frame]");
        const make = [...(frame?.querySelectorAll("button") ?? [])].find((e) => e.textContent.trim() === "Make");
        return { text: frame?.textContent ?? "", disabled: make?.disabled ?? null };
      });
      await page.keyboard.press("Escape");
      const reason = sheet.text.match(/This session is a project already\.?/)?.[0] ?? null;
      return { refused: reason !== null && sheet.disabled !== false, offered: true, reason };
    },
    /** What the project's empty chat offers to begin with. */
    async starters() {
      await toProject();
      await page.waitForSelector("[data-projects-starters] button").catch(() => {});
      return page.$$eval("[data-projects-starters] button", (all) => all.map((e) => e.textContent.trim()));
    },
    /** The person writes to the orchestrator. */
    async tell(text, { project } = {}) {
      await toProject(project);
      const main = page.locator(COMPOSER).filter({ hasNot: page.locator("[data-projects-thread-view]") }).first();
      await main.click();
      await page.keyboard.press("ControlOrMeta+a");
      await page.keyboard.press("Backspace");
      await page.evaluate((words) => document.execCommand("insertText", false, words), text);
      await page.keyboard.press("Enter");
    },
    /** The person asks for a compaction of the orchestrator's conversation, as Pi's `/compact`. */
    async compact({ thread } = {}) {
      if (thread !== undefined) await openThread(thread);
      else await toProject();
      const main =
        thread !== undefined
          ? page.locator(THREAD_COMPOSER).first()
          : page.locator(COMPOSER).filter({ hasNot: page.locator("[data-projects-thread-view]") }).first();
      await main.click();
      await page.keyboard.press("ControlOrMeta+a");
      await page.keyboard.press("Backspace");
      await page.evaluate(() => document.execCommand("insertText", false, "/compact"));
      // The first Enter takes the command from the list, the second runs it.
      for (let n = 0; n < 2 && ((await main.textContent()) ?? "").trim() !== ""; n++) {
        await page.keyboard.press("Enter");
        await page.waitForTimeout(400);
      }
    },
    /** The person writes in a thread. */
    async write(thread, text) {
      await openThread(thread);
      await type(THREAD_COMPOSER, text);
      await page.keyboard.press("Enter");
      await wait(
        () => (document.querySelector('[data-projects-thread-view] [contenteditable="true"]')?.textContent ?? "") === "",
        undefined,
        "the message to go",
      );
    },
    /**
     * Answers a thread's question with `choice`, in the panel or in the thread.
     * `expand: false` answers without asking first to see all of a long question.
     */
    async answer(thread, choice, { where = "panel", expand = true, question } = {}) {
      const asks = () => {
        const all = row(thread).locator("[data-projects-ask]");
        return (question === undefined ? all : all.filter({ hasText: question })).first();
      };
      const scope =
        where === "panel"
          ? (await toThreads(), asks())
          : (await openThread(thread), page.locator("[data-projects-thread-view] form:has([data-coding-answer])").last());
      await scope.waitFor();
      const more = scope.locator("[data-projects-ask-more]");
      if (expand && (await more.count()) && (await more.getAttribute("aria-expanded")) === "false") await more.click();
      await scope.locator(`[data-coding-answer="${choice}"]`).first().click();
      await scope.locator('button[type="submit"]').first().click();
    },
    /** Whether the panel asks to read a question whole before an answer goes. */
    async askedToReadFirst(thread) {
      await toThreads();
      return (await row(thread).locator('[role="status"]').count()) > 0;
    },
    async decline(thread, { where = "panel" } = {}) {
      const scope =
        where === "panel"
          ? (await toThreads(), row(thread).locator("[data-projects-ask]").first())
          : (await openThread(thread), page.locator("[data-projects-thread-view] form:has([data-coding-answer])").last());
      await scope.getByRole("button", { name: "Decline" }).first().click();
    },
    /** Shows the rest of a thread's questions. */
    async moreQuestions(thread) {
      await toThreads();
      await row(thread).locator("[data-projects-asks-more]").click();
    },
    /** The person's Stop of a thread, in the thread. */
    async stop(thread) {
      await toThreads();
      const quick = row(thread).locator("[data-projects-stop]");
      if (await quick.count()) {
        await quick.first().click();
        return;
      }
      await openThread(thread);
      await page.locator("[data-projects-thread-view]").getByRole("button", { name: /^Stop/ }).first().click();
    },
    /** Out of any thread's view, back to the panel's list: no thread is open (so none reads as seen). */
    async leaveThread() {
      await toThreads();
    },
    async resolve(thread) {
      await openThread(thread);
      await page.click("[data-projects-resolve]");
      await wait(() => document.querySelector("[data-projects-resolve]")?.textContent === "Reopen", undefined, "resolved");
    },
    async reopen(thread) {
      await toThreads();
      const group = page.locator('[data-projects-group="resolved"]');
      const folded = group.locator("button[aria-expanded=false]");
      if (await folded.count()) await folded.first().click();
      await openThread(thread);
      await page.click("[data-projects-resolve]");
      await wait(() => document.querySelector("[data-projects-resolve]")?.textContent === "Resolve", undefined, "reopened");
    },
    /** Names the search shows, by group. */
    async search(query) {
      await toThreads();
      const field = page.locator('[data-projects-panel] input[type="search"], [data-projects-panel] input[placeholder*="earch"]').first();
      await field.fill(query);
      await page.waitForTimeout(300);
      const found = await page.evaluate(readPanel);
      await field.fill("");
      return found;
    },
    async setInstructions(text) {
      await toTab("context");
      await page.fill('[data-projects-text="instructions"]', text);
      await page.locator('[data-projects-text="instructions"]').blur();
    },
    /** Adds a line at the end of the shared memory, as a person types it. */
    async addMemoryLine(line) {
      await toTab("context");
      const field = page.locator('[data-projects-text="memory"]');
      await field.click();
      await page.keyboard.press("ControlOrMeta+End");
      await page.evaluate((words) => document.execCommand("insertText", false, words), `\n${line}`);
      await field.blur();
    },
    async setMemory(text) {
      await toTab("context");
      await page.fill('[data-projects-text="memory"]', text);
      await page.locator('[data-projects-text="memory"]').blur();
    },
    async context() {
      await toTab("context");
      await page.waitForSelector('[data-projects-text="instructions"]');
      return page.evaluate(readContext);
    },
    async pin(name, pinned = true) {
      await toTab("context");
      const label = `${pinned ? "Pin" : "Unpin"} ${name}`;
      await page.locator(`[data-projects-pin][aria-label="${label}"]`).first().click();
    },
    async removeFile(name) {
      await toTab("context");
      await page.locator(`[aria-label="Remove ${name} from the project"]`).first().click();
    },
    async tick(machine, on = true) {
      await toTab("machines");
      const place = page.locator(`[data-projects-place="${machine}"]`);
      const box = place.locator('[role="checkbox"]').first();
      if ((await box.getAttribute("aria-disabled")) === "true") return false;
      // Pressed until it shows the tick: a press while the tab still loads is lost.
      for (let n = 0; n < 20 && ((await box.getAttribute("aria-checked")) === "true") !== on; n++) {
        await place.locator("label").first().click();
        await page.waitForTimeout(500);
      }
      if (((await box.getAttribute("aria-checked")) === "true") !== on) throw new Error(`side A: ${machine} never ${on ? "ticked" : "unticked"}`);
      return true;
    },
    /**
     * Adds an SSH host to Pi as a person does, in Pi's settings: its address, Pi's own key (which `trust`
     * adds to the machine's authorized keys), a test, and Make. `machine` = { name, port, user, trust(publicKey) }.
     */
    async addMachine(machine) {
      await toProject();
      const pi = current.split("/")[2];
      await page.goto(`${base}/w/${pi}/-/~settings?app=pi.coding.app`);
      await press("New here");
      await press("SSH host");
      const sheet = page.locator("[data-sheet-frame]");
      await sheet.locator("[data-ssh-host]").fill("127.0.0.1");
      await sheet.locator("[data-ssh-port]").fill(String(machine.port));
      await sheet.locator("[data-ssh-user]").fill(machine.user);
      await sheet.locator('[data-ssh-method="managed"]').click();
      const key = (await sheet.locator("[data-ssh-install-command]").textContent()).match(/ssh-ed25519 \S+/)?.[0];
      if (!key) throw new Error("side A: Pi showed no key of its own");
      machine.trust(key);
      await sheet.locator("[data-things-make-name-open]").click();
      await page.keyboard.press("ControlOrMeta+a");
      await page.keyboard.type(machine.name);
      await page.keyboard.press("Enter");
      await sheet.locator("[data-ssh-test-run]").click();
      // The host's key is shown to be trusted, then the test passes and Make is free.
      const start = Date.now();
      for (;;) {
        const trust = sheet.getByRole("button", { name: /^Trust/ });
        if (await trust.count()) await trust.first().click();
        if (await sheet.locator("[data-things-make-go]:not([disabled])").count()) break;
        if (Date.now() - start > 60_000) throw new Error(`side A: the SSH test never passed: ${(await sheet.innerText()).slice(0, 800)}`);
        await page.waitForTimeout(300);
      }
      await sheet.locator("[data-things-make-go]").click();
      await wait(() => document.querySelector("[data-sheet-frame]") === null, undefined, "the SSH host to be made");
      await page.goto(`${base}${current}?app=pi.coding.app`);
      await toProject();
    },
    /** Turns "Follow up on pull requests" on or off, behind the gear. */
    async setFollow(on) {
      await toThreads();
      await page.click("[data-projects-gear]");
      const tick = page.locator("[data-projects-reacts]");
      await tick.waitFor();
      const box = tick.locator('[role="checkbox"]').first();
      if (((await box.getAttribute("aria-checked")) === "true") !== on) await tick.locator("label").first().click();
      await wait((want) => document.querySelector('[data-projects-reacts] [role="checkbox"]')?.getAttribute("aria-checked") === String(want), on, "the tick");
      await page.click('[data-projects-tab="threads"]');
    },
    async machines() {
      await toTab("machines");
      return page.$$eval("[data-projects-place]", (all) =>
        all.map((e) => ({
          name: e.getAttribute("data-projects-place"),
          ticked: e.querySelector('[role="checkbox"]')?.getAttribute("aria-checked") === "true",
          locked: e.querySelector('[role="checkbox"]')?.getAttribute("aria-disabled") === "true",
          note: (e.querySelector("[data-projects-last]")?.textContent ?? "").trim() || null,
        })),
      );
    },
    /** Adds a custom view; answers whether one more is there. */
    async addView() {
      await toThreads();
      const before = await page.locator('[data-projects-tab="view"]').count();
      await page.click("[data-projects-add-tab]");
      const add = page.locator("[data-projects-add-view]");
      await add.first().waitFor({ timeout: 5_000 }).catch(() => {});
      if (!(await add.count()) || (await add.isDisabled())) {
        await page.keyboard.press("Escape");
        return false;
      }
      await add.click();
      await page.waitForTimeout(600);
      return (await page.locator('[data-projects-tab="view"]').count()) > before;
    },
    /** Shows an artifact in the open custom view. */
    async pickArtifact(name) {
      await page.click("[data-projects-view-pick]");
      await page.click(`[data-projects-pick="${name}"]`);
      await wait((words) => document.querySelector('[data-projects-view="shown"]') !== null && [...document.querySelectorAll('[data-projects-tab="view"]')].some((e) => e.textContent.includes(words)), name, "the artifact shown");
    },
    async renameView(name, to) {
      await toProject();
      await page.locator('[data-projects-tab="view"]', { hasText: name }).first().click();
      await page.click("[data-projects-view-options]");
      await page.click('[data-projects-view-act="rename"]');
      await page.waitForSelector("[data-projects-rename-view] input");
      await page.evaluate((words) => {
        const field = document.querySelector("[data-projects-rename-view] input");
        field.focus();
        field.select();
        document.execCommand("insertText", false, words);
      }, to);
      await page.keyboard.press("Enter");
      await wait(() => document.querySelector("[data-projects-rename-view]") === null, undefined, "the rename sheet to close");
    },
    async removeView(name) {
      await toProject();
      await page.locator('[data-projects-tab="view"]', { hasText: name }).first().click();
      await page.click("[data-projects-view-options]");
      await page.click('[data-projects-view-act="remove"]');
      await wait((words) => ![...document.querySelectorAll('[data-projects-tab="view"]')].some((e) => e.textContent.includes(words)), name, "the view to go");
    },
    /** A plain chat, no project, with a first message. */
    async newChat(text) {
      await page.goto(`${base}/?app=pi.coding.app`);
      const composer = page.locator('[contenteditable="true"]').first();
      await composer.click();
      await page.evaluate((words) => document.execCommand("insertText", false, words), text);
      await page.keyboard.press("Enter");
      await wait(() => /\/w\/[^/]+\/[^/?]+/.test(location.pathname), undefined, "the chat's address");
      current = new URL(page.url()).pathname.split("/").slice(0, 4).join("/");
    },
    /** Renames the current plain chat, from its menu in the tree. */
    async renameChat(name) {
      await visibleItemMenu();
      await press("Rename");
      const field = page.locator("input[data-coding-rename]");
      await field.waitFor();
      await field.fill(name);
      await field.press("Enter");
      await wait((words) => [...document.querySelectorAll("[data-coding-places] [data-coding-item]")].some((e) => e.textContent.includes(words)), name, "the new name");
    },
    /** Makes the current plain chat a project, from its settings. */
    async adoptChat() {
      const before = await page.locator("[data-projects-row]").count();
      await visibleItemMenu();
      await press("Settings");
      await press("New here");
      await wait(() => document.querySelector("[data-sheet-frame]")?.textContent.includes("Configuration"), undefined, "the New here sheet");
      await press("Configuration");
      await press("Project with threads");
      await press("Make");
      await wait((n) => document.querySelectorAll("[data-projects-row]").length > n, before, "the chat listed as a project");
      await page.keyboard.press("Escape");
    },
    /** The Projects section's rows, top first. */
    async projects() {
      await page.waitForTimeout(500);
      return page.$$eval("[data-projects-row]", (rows) => rows.map((row) => (row.querySelector("[data-coding-row-name]")?.textContent ?? row.textContent).trim()));
    },
    /** Remove from Projects, on the row at `index`. */
    async unlist(index = 0) {
      const before = await page.locator("[data-projects-row]").count();
      await clickAt("[data-projects-row] [data-coding-more]", index);
      await press("Remove from Projects");
      await wait((n) => document.querySelectorAll("[data-projects-row]").length < n, before, "the row to go");
    },
    /** Add to Projects, on the first session of the tree. */
    async relist() {
      const before = await page.locator("[data-projects-row]").count();
      await visibleItemMenu();
      await press("Add to Projects");
      await wait((n) => document.querySelectorAll("[data-projects-row]").length > n, before, "the row back");
    },
    /** The text of the current session's conversation. */
    async mainText() {
      await page.goto(`${base}${current}?app=pi.coding.app`);
      await page.waitForSelector("[data-coding-session]");
      await page.waitForTimeout(800);
      return page.$eval("[data-coding-session]", (element) => element.textContent);
    },
    async views() {
      await toProject();
      return page.$$eval('[data-projects-tab="view"]', (all) => all.map((e) => e.textContent.trim()));
    },
    /** Makes the project named `name` the current one. */
    async use(name) {
      await toProject(name);
    },
    /** Closes the window; the server and its agents go on. */
    async closeWindow() {
      await page.close();
    },
    /** Opens the window again, at the current project. */
    async openWindow() {
      page = await newPage();
      await page.goto(`${base}${current}?app=pi.coding.app`);
      await toProject();
    },
    /** Opens a thread in the panel, as a person reads it. */
    openThread,
    /** Lets `minutes` pass on the clock the panel reads. */
    async later(minutes) {
      await page.clock.fastForward(minutes * 60_000);
      await page.waitForTimeout(500);
    },
    /** A thread's card, from its line in the conversation: its steps and how each stands. */
    async card(thread) {
      await toProject();
      const line = page.locator(`[data-projects-line="${thread}"]`).first();
      await line.hover();
      await page.locator("[data-projects-thread-card]").first().waitFor();
      const card = await page.$eval("[data-projects-thread-card]", (element) => ({
        text: element.textContent.replace(/\s+/g, " ").trim(),
        steps: [...element.querySelectorAll("[data-projects-step]")].map((step) => ({
          stand: step.getAttribute("data-projects-step"),
          text: step.textContent.trim(),
        })),
      }));
      await page.mouse.move(2, 2);
      return card;
    },
    /** Waits until the panel satisfies `test` (a function of the panel as read). */
    async until(test, what, timeout = 120_000) {
      await toThreads();
      const start = Date.now();
      for (;;) {
        for (const folded of await page.locator('[data-projects-group] > h3 > button[aria-expanded="false"]').all()) await folded.click().catch(() => {});
        const now = await page.evaluate(readPanel);
        if (now !== null && test(now)) return now;
        if (Date.now() - start > timeout) throw new Error(`side A: never ${what}: ${JSON.stringify(now)}`);
        await page.waitForTimeout(200);
      }
    },
    async panel() {
      await toThreads();
      await page.waitForTimeout(400);
      return page.evaluate(readPanel);
    },
    async chat() {
      await toProject();
      return page.evaluate(readChat);
    },
    /** The person picks the orchestrator's model, and its effort, in the composer's pickers. */
    async setModel(label, effort) {
      await toProject();
      await page.click("[data-providers-model-trigger]");
      await page.locator("[data-providers-model]", { hasText: label }).last().click();
      if (effort !== undefined) {
        await page.locator("[data-providers-thinking]").first().click();
        await page.locator("[role=option]", { hasText: new RegExp(`^${effort}`) }).first().click();
        await wait((words) => document.querySelector("[data-providers-thinking]")?.textContent.trim().startsWith(words), effort, `effort ${effort}`);
      }
    },
    /** A thread's own conversation, in its view, everything a person sees there; then back to the list. */
    async threadChat(name) {
      await openThread(name);
      // The view as a person sees it first, top of the conversation: the evidence for what is read there.
      await page.screenshot({ path: join(run.out, `thread-${name}.png`) });
      const items = await page.evaluate(readChat, name);
      await toThreads();
      return items;
    },
    async screenshot(path) {
      await page.screenshot({ path });
    },
    /** Runs `fn` in the page as it is now, for diagnosis (a probe), never for a case's reading. */
    debugEvaluate: (fn, arg) => page.evaluate(fn, arg),
    /** Stops the server (`kill`: outright, SIGKILL) and starts it again on the same data. */
    async restart({ kill = false } = {}) {
      await server.stop(kill ? "SIGKILL" : "SIGTERM");
      server = await startServer(pi, env, run.port, { log });
      await page.goto(`${base}${current ?? "/"}?app=pi.coding.app`);
      await page.waitForLoadState("networkidle").catch(() => {});
    },
    async close() {
      await browser.close().catch(() => {});
      await server.stop();
    },
  };
  return driver;
}
