// Side A: Pi Roam with pi-roam-projects, in Chromium, as a person uses it.
//
// Real runs use the Pi the person signed in to (/tmp/roam/a, port 47100): the
// page is entered with a fresh owner link of `pi-roam login --link`, which is
// handed to the browser and never printed or kept. Nothing of that Pi's folder
// is read. Scripted runs use a Pi of their own with the scripted model.
import { spawnSync } from "node:child_process";
import { join } from "node:path";
import { PATHS } from "./env.mjs";
import { readChat, readPanel } from "./page-read.mjs";
import { preparePi, startServer } from "./pi-roam.mjs";

export const WIDTH = 1280;
export const HEIGHT = 820;

/** The person's signed-in Pi for real runs. */
export const REAL_A = {
  dir: process.env.REAL_A_DIR ?? "/tmp/roam/a",
  port: Number(process.env.REAL_A_PORT ?? 47100),
  home: process.env.REAL_A_HOME ?? "/tmp/roam/home",
  model: process.env.REAL_A_MODEL ?? "Claude Opus 5.6",
  /** What is typed in the picker's search: it must leave exactly one model. */
  search: process.env.REAL_A_SEARCH ?? "Opus 5.6",
  thinking: process.env.REAL_A_THINKING ?? "high",
};

const MAIN = "[data-coding-session]:not([data-projects-thread-view] [data-coding-session])";

/** A fresh owner link: the browser gets it, nobody else sees it. */
function ownerLinkOf(dir, env) {
  const result = spawnSync(PATHS.node, [PATHS.piRoam, "login", "--link", "--dir", dir], { env, encoding: "utf8", timeout: 60_000 });
  const link = `${result.stdout ?? ""}${result.stderr ?? ""}`.match(/https?:\/\/\S+/)?.[0];
  if (result.status !== 0 || link === undefined) throw new Error(`side A: no owner link (pi-roam login exited ${result.status})`);
  return link;
}

/** The environment `pi-roam` commands of the real Pi run with: its own HOME, no person's. */
const realEnv = () => ({ PATH: `${PATHS.nodeBin}:/usr/bin:/bin`, HOME: REAL_A.home, LANG: "C.UTF-8" });

/** Whether the real Pi answers on its port. */
export async function realUp() {
  try {
    const answer = await fetch(`http://127.0.0.1:${REAL_A.port}/`, { signal: AbortSignal.timeout(3000) });
    return answer.status > 0;
  } catch {
    return false;
  }
}

/**
 * Opens side A. `run` = { dir, out, scripted: { url } | null, port }.
 * Answers the driver the runner uses.
 */
export async function openA(run) {
  let server;
  let base;
  let link;
  if (run.scripted) {
    // `run.path`: folders put first on PATH for every agent (R6: the toolchains).
    const { pi, env } = preparePi(run.dir, { modelUrl: run.scripted.url, bin: run.path ? `${join(run.dir, "bin")}:${run.path}` : join(run.dir, "bin") });
    server = await startServer(pi, env, run.port, { log: join(run.out, "host-a.log") });
    base = `http://127.0.0.1:${run.port}`;
    link = ownerLinkOf(pi, env);
  } else {
    if (!(await realUp())) throw new Error(`side A: no Pi Roam on port ${REAL_A.port}; start it first (see the README)`);
    base = `http://127.0.0.1:${REAL_A.port}`;
    link = ownerLinkOf(REAL_A.dir, realEnv());
  }
  const { chromium } = await import(PATHS.playwright);
  const browser = await chromium.launch({ executablePath: PATHS.chromium });
  const context = await browser.newContext({ viewport: { width: WIDTH, height: HEIGHT }, colorScheme: "light" });
  const page = await context.newPage();
  page.setDefaultTimeout(60_000);
  await page.goto(link);
  link = null;
  await page.waitForLoadState("networkidle");
  let path;

  const toMain = async () => {
    if (!page.url().startsWith(`${base}${path}`)) await page.goto(`${base}${path}?app=pi.coding.app`);
    const back = page.locator('[data-projects-thread-view] [aria-label="Back to threads"]');
    if (await back.count()) await back.first().click();
    if (!(await page.locator("[data-projects-panel]").count())) {
      const tab = page.locator('[role="tab"]', { hasText: "Project" });
      if (await tab.count()) await tab.first().click();
    }
    await page.locator("[data-projects-panel]").first().waitFor();
    for (const folded of await page.locator('[data-projects-group] > h3 > button[aria-expanded="false"]').all()) await folded.click().catch(() => {});
  };
  const mainComposer = () => page.locator(`${MAIN} [contenteditable="true"]`).first();
  const typeInto = async (field, text) => {
    await field.click();
    await page.keyboard.press("ControlOrMeta+a");
    await page.keyboard.press("Backspace");
    await page.evaluate((words) => document.execCommand("insertText", false, words), text);
    await page.keyboard.press("Enter");
  };
  /** The model and thinking level a conversation's composer shows. */
  const shownModel = async (scope) =>
    page.evaluate((one) => {
      const root = document.querySelector(one);
      const text = (selector) => (root?.querySelector(selector)?.textContent ?? "").trim() || null;
      return { model: text("[data-providers-model-trigger] [data-providers-name]"), thinking: text("[data-providers-thinking]") };
    }, scope);
  /** What a composer's figures say: context tokens and cost, as the page shows them. */
  const figures = async (scope) =>
    page.evaluate((one) => {
      const root = document.querySelector(one);
      const labels = [...(root?.querySelectorAll("[data-composer-figures] [aria-label]") ?? [])].map((e) => e.getAttribute("aria-label"));
      const context = labels.find((l) => l.startsWith("Context:"));
      const cost = labels.find((l) => l.startsWith("Cost of this session:"));
      const tokens = context?.match(/Context: ([\d,]+) of/)?.[1];
      return { contextTokens: tokens ? Number(tokens.replace(/,/g, "")) : null, cost: cost?.replace("Cost of this session: ", "") ?? null };
    }, scope);

  const driver = {
    side: "a",
    host: run.scripted ? "Pi Roam (own, scripted model)" : `Pi Roam at ${REAL_A.dir}`,
    /** Makes the project on `folder`, as a person does: New project, its name, where it works. */
    async createProject(name, folder) {
      await page.goto(`${base}/?app=pi.coding.app`);
      await page.click("[data-projects-new]");
      await page.fill('input[aria-label="Project name"]', name);
      await page.click("[data-sessions-location]");
      const search = page.locator('[data-command-menu] input[role="combobox"]');
      await search.waitFor();
      await search.fill(folder);
      await page.locator("[data-command-row]").filter({ hasText: `Use ${folder}` }).first().waitFor();
      await page.keyboard.press("Enter");
      await page.waitForFunction(() => !document.querySelector("[data-command-menu]"), undefined, { polling: 100 });
      await page.click('[data-sheet-frame] button[type="submit"]');
      await page.waitForSelector("[data-projects-panel]");
      await page.waitForFunction(() => /\/w\/[^/]+\/[^/?]+/.test(location.pathname), undefined, { polling: 100 });
      path = new URL(page.url()).pathname.split("/").slice(0, 4).join("/");
    },
    /** Picks the model by its name, and the thinking level, in the composer's picker. */
    async chooseModel(name, thinking, search = name) {
      await toMain();
      const before = await shownModel(MAIN);
      if (before.model !== name) {
        await page.click(`${MAIN} [data-providers-model-trigger]`);
        await page.locator("[data-providers-search]").fill(search);
        await page.locator("[data-providers-model]").first().waitFor({ timeout: 15_000 }).catch(() => {
          throw new Error(`side A: the picker offers nothing for "${search}" (is a provider signed in?)`);
        });
        await page.waitForTimeout(500);
        const rows = page.locator("[data-providers-model]");
        const names = (await rows.allTextContents()).map((t) => t.trim());
        if (names.length !== 1 || !names[0].includes(name)) throw new Error(`side A: "${search}" should leave one model, ${name}; it leaves: ${names.join(" | ")}`);
        await rows.first().click();
      }
      if (thinking) {
        const trigger = page.locator(`${MAIN} [data-providers-thinking]`).first();
        if (await trigger.count()) {
          await trigger.click();
          await page.locator(`[data-providers-level="${thinking}"]`).first().click();
        } else if (!run.scripted) {
          throw new Error(`side A: ${name} offers no thinking level`);
        }
      }
      await page.waitForTimeout(500);
      return { before, after: await shownModel(MAIN) };
    },
    /** Whether the picker offers `name`: a provider is signed in that has it. Reads only what the page lists. */
    async offers(name, search = name) {
      await page.goto(`${base}/?app=pi.coding.app`);
      await page.locator("[data-providers-model-trigger]").first().waitFor({ timeout: 30_000 });
      await page.locator("[data-providers-model-trigger]").first().click();
      await page.locator("[data-providers-search]").fill(search);
      await page.locator("[data-providers-model]").first().waitFor({ timeout: 10_000 }).catch(() => {});
      await page.waitForTimeout(500);
      const names = (await page.locator("[data-providers-model]").allTextContents()).map((t) => t.trim());
      await page.keyboard.press("Escape");
      return { matches: names, one: names.length === 1 && names[0].includes(name) };
    },
    /** The model and effort a thread's own view shows. */
    async threadModel(name) {
      await toMain();
      const button = page.locator("[data-projects-thread]").filter({ hasText: name }).first();
      if (!(await button.count())) return null;
      await button.click();
      await page.waitForSelector("[data-projects-thread-view]");
      await page.waitForTimeout(600);
      const shown = await shownModel("[data-projects-thread-view]");
      await toMain();
      return shown;
    },
    async tell(text) {
      await toMain();
      await typeInto(mainComposer(), text);
    },
    /** What is going on now: whether the orchestrator works, each thread's group, questions open. */
    async state() {
      await toMain();
      const panel = await page.evaluate(readPanel);
      const busy = (await page.locator(`${MAIN} [data-composer-stop]`).count()) > 0;
      const asked = await page.evaluate((main) => {
        const root = document.querySelector(main);
        return [...(root?.querySelectorAll('[data-transcript-entry="pi.things.request"]') ?? [])]
          .filter((e) => e.querySelector("form button[type=submit]") && /Waiting for an answer/.test(e.textContent))
          .map((e) => (e.querySelector("h3")?.textContent ?? "").trim());
      }, MAIN);
      const threads = (panel?.groups ?? []).flatMap((g) => g.threads.map((t) => ({ name: t.name, group: g.group, question: t.question })));
      return {
        orchestratorBusy: busy,
        threads,
        questions: [...asked.map((q) => ({ from: "orchestrator", text: q })), ...threads.filter((t) => t.question).map((t) => ({ from: t.name, text: t.question }))],
      };
    },
    /**
     * Answers a question with `words`. The card takes words where it has a field; a card of choices only has none, so
     * the words go to that conversation as the person's message, and the card is declined so it doesn't stay open.
     */
    async answer(question, words) {
      await toMain();
      if (question.from === "orchestrator") {
        const card = page.locator(`${MAIN} [data-transcript-entry="pi.things.request"]`).filter({ hasText: question.text }).last();
        const field = card.locator('textarea, input[type="text"], [contenteditable="true"]');
        if (await field.count()) {
          await field.first().fill(words);
          await card.locator("button[type=submit]").first().click();
          return "in the card";
        }
        await card.getByRole("button", { name: "Decline" }).first().click().catch(() => {});
        await typeInto(mainComposer(), words);
        return "declined the card of choices, said in the chat";
      }
      const row = page.locator("[data-projects-row-of]", { has: page.locator("[data-projects-thread]", { hasText: question.from }) });
      const ask = row.locator("[data-projects-ask]").first();
      const field = ask.locator('textarea, input[type="text"], [contenteditable="true"]');
      if (await field.count()) {
        await field.first().fill(words);
        await ask.locator("button[type=submit]").first().click();
        return "in the card";
      }
      await ask.getByRole("button", { name: "Decline" }).first().click().catch(() => {});
      await page.locator("[data-projects-thread]").filter({ hasText: question.from }).first().click();
      await typeInto(page.locator('[data-projects-thread-view] [contenteditable="true"]').first(), words);
      await toMain();
      return "declined the card of choices, said in the thread";
    },
    /**
     * The card of `question` in the page: the orchestrator's in its chat, a thread's under its row in the panel. Answers
     * the locator and where it is.
     */
    cardOf(question) {
      if (question.from === "orchestrator") return page.locator(`${MAIN} [data-transcript-entry="pi.things.request"]`).filter({ hasText: question.text }).last();
      const row = page.locator("[data-projects-row-of]", { has: page.locator("[data-projects-thread]", { hasText: question.from }) });
      return row.locator("[data-projects-ask]").filter({ hasText: question.text }).first();
    },
    /** The choices a question's card offers, as the page shows them. */
    async optionsOf(question) {
      await toMain();
      const card = driver.cardOf(question);
      if (!(await card.count())) return [];
      return card.locator("[data-coding-answer]").evaluateAll((all) => all.map((e) => e.getAttribute("data-coding-answer")));
    },
    /** Whether the card of `question` still waits for an answer. */
    async cardShown(question) {
      await toMain();
      const card = driver.cardOf(question);
      if (!(await card.count())) return false;
      if (question.from === "orchestrator") return /Waiting for an answer/.test(await card.innerText().catch(() => "")) && (await card.locator("button[type=submit]").count()) > 0;
      return (await card.locator("button[type=submit]").count()) > 0;
    },
    /**
     * Answers a question as a person does, by clicks in the page (R6), in the card where it is asked. `how`:
     * `{ kind: "option", index }`, `{ kind: "words", words }`, `{ kind: "decline" }`, `{ kind: "submit-empty" }`.
     * `shot(stage)` takes a picture before, after choosing, after submitting. Never falls back to the chat: what can't be
     * clicked is answered `{ clicked: false, notClicked }`.
     */
    async choose(question, how, { shot = async () => {} } = {}) {
      await toMain();
      const card = driver.cardOf(question);
      const where = question.from === "orchestrator" ? "chat" : "panel";
      if (!(await card.count())) return { clicked: false, where, notClicked: "the page shows no card for this question" };
      await card.scrollIntoViewIfNeeded().catch(() => {});
      const more = card.locator("[data-projects-ask-more]");
      if ((await more.count()) && (await more.getAttribute("aria-expanded")) === "false") await more.click();
      await shot("before");
      const submit = card.locator("button[type=submit]").first();
      const disabled = async () => (await submit.count()) > 0 && ((await submit.isDisabled().catch(() => false)) || (await submit.getAttribute("data-disabled")) !== null);
      const submitBefore = { disabled: await disabled() };
      if (how.kind === "submit-empty") {
        // A person's click on a button that is off: the click lands, and nothing may happen.
        await submit.click({ force: true, timeout: 5000 }).catch(() => {});
        await page.waitForTimeout(500);
        await shot("submitted");
        return { clicked: true, where, selector: "button[type=submit]", submit: submitBefore };
      }
      let selector;
      if (how.kind === "option") {
        const options = await card.locator("[data-coding-answer]").evaluateAll((all) => all.map((e) => e.getAttribute("data-coding-answer")));
        const text = options[how.index];
        if (text === undefined) return { clicked: false, where, notClicked: `the card offers no option ${how.index + 1} (${options.length} offered)` };
        selector = `[data-coding-answer] #${how.index + 1} ("${text.split("\n")[0]}")`;
        await card.locator("[data-coding-answer]").nth(how.index).click();
      } else if (how.kind === "words") {
        const field = card.locator('textarea, input[type="text"], [contenteditable="true"]');
        if (!(await field.count())) return { clicked: false, where, notClicked: "side A's card of choices has no field for the person's own words" };
        selector = "the card's field";
        await field.first().click();
        await field.first().fill(how.words);
      }
      const picked = how.kind === "option" ? await card.locator("[data-coding-answer]").nth(how.index).getAttribute("aria-checked") : null;
      await shot("chosen");
      const submitAfter = { disabled: await disabled() };
      if (how.kind === "decline") {
        selector = "Decline";
        await card.getByRole("button", { name: "Decline" }).first().click();
      } else await submit.click();
      await page.waitForTimeout(1500);
      await shot("submitted");
      return { clicked: true, where, selector, picked: picked === null ? null : { checked: picked }, submitBefore, submitAfter, cardAfter: (await card.innerText().catch(() => "")).slice(0, 600) };
    },
    /**
     * What the agent was given for an answered question, as the page shows it: the card, once answered, says
     * "<name> answered: <words>" or "Declined". A thread's card is read in the thread's own view. Null while it doesn't.
     */
    async delivered(question) {
      await toMain();
      let text = "";
      if (question.from === "orchestrator") text = await driver.cardOf(question).innerText().catch(() => "");
      else {
        const button = page.locator("[data-projects-thread]").filter({ hasText: question.from }).first();
        if (await button.count()) {
          await button.click();
          await page.waitForSelector("[data-projects-thread-view]");
          await page.waitForTimeout(600);
          const card = page.locator('[data-projects-thread-view] [data-transcript-entry="pi.things.request"]').filter({ hasText: question.text }).last();
          text = (await card.count()) ? await card.innerText().catch(() => "") : "";
          await toMain();
        }
      }
      const answered = text.match(/answered:\s*([\s\S]+?)\s*$/);
      if (answered) return { kind: "answer", words: answered[1].trim(), raw: text, from: "the page: the card, once answered" };
      if (/\bDeclined\b/.test(text)) return { kind: "declined", words: null, raw: text, from: "the page: the card, once declined" };
      return null;
    },
    /** The orchestrator's conversation as the page shows it: the person's words and the agent's answers, in order. */
    async conversation() {
      await toMain();
      const messages = await page.evaluate(async (main) => {
        const root = document.querySelector(main);
        const scroller = root?.querySelector("[data-transcript-scroller]");
        const seen = new Map();
        const pause = (ms) => new Promise((done) => setTimeout(done, ms));
        const keep = () => {
          for (const e of root.querySelectorAll("[data-transcript-user], [data-transcript-answer], [data-projects-report]")) {
            // A message that isn't the person's own (a thread's report as it arrives) carries its sender's name.
            const label = e.getAttribute("aria-label");
            const role = e.hasAttribute("data-transcript-user") ? (label === "You" || label === null ? "person" : `message (${label})`) : e.hasAttribute("data-projects-report") ? "report line" : "agent";
            const text = (e.querySelector("[data-transcript-markdown]") ?? e).innerText.replace(/\n{3,}/g, "\n\n").trim();
            const top = Math.round(e.getBoundingClientRect().top + (scroller?.scrollTop ?? 0));
            const key = `${role}|${text}`;
            if (!seen.has(key)) seen.set(key, { role, text, top });
          }
        };
        if (!scroller) keep();
        else {
          for (let n = 0, h = -1; n < 20 && scroller.scrollHeight !== h; n++) {
            h = scroller.scrollHeight;
            scroller.scrollTop = 0;
            await pause(400);
          }
          for (let n = 0; n < 400; n++) {
            keep();
            if (scroller.scrollTop + scroller.clientHeight >= scroller.scrollHeight - 2) break;
            scroller.scrollTop += Math.max(100, Math.floor(scroller.clientHeight / 2));
            await pause(150);
          }
          keep();
        }
        return [...seen.values()].toSorted((a, b) => a.top - b.top).map(({ role, text }) => ({ role, text }));
      }, MAIN);
      return messages;
    },
    /** Thread lines of the conversation: work handed to threads and their reports. */
    async lines() {
      await toMain();
      return page.evaluate(readChat);
    },
    /** Each thread's report texts, model and figures, read in its own view. */
    async threadsDetail(names) {
      const out = [];
      for (const name of names) {
        await toMain();
        const button = page.locator("[data-projects-thread]").filter({ hasText: name }).first();
        if (!(await button.count())) continue;
        await button.click();
        await page.waitForSelector("[data-projects-thread-view]");
        await page.waitForTimeout(600);
        const scope = "[data-projects-thread-view]";
        const text = await page.evaluate((one) => {
          const answers = [...(document.querySelector(one)?.querySelectorAll("[data-transcript-answer]") ?? [])];
          return answers.map((e) => (e.querySelector("[data-transcript-markdown]") ?? e).innerText.trim());
        }, scope);
        out.push({ name, answers: text, ...(await shownModel(scope)), ...(await figures(scope)) });
      }
      await toMain();
      return out;
    },
    /** What the host shows of the orchestrator's model and usage. */
    async mainDetail() {
      await toMain();
      return { ...(await shownModel(MAIN)), ...(await figures(MAIN)) };
    },
    /** The hard stop: the orchestrator's Stop, then each working thread's. Answers what still works after. */
    async hardStop() {
      await toMain();
      const stop = page.locator(`${MAIN} [data-composer-stop]`);
      if (await stop.count()) await stop.first().click().catch(() => {});
      for (let round = 0; round < 3; round++) {
        const now = await driver.state();
        const working = now.threads.filter((t) => t.group === "working");
        for (const thread of working) {
          const row = page.locator("[data-projects-row-of]", { has: page.locator("[data-projects-thread]", { hasText: thread.name }) });
          const quick = row.locator("[data-projects-stop]");
          if (await quick.count()) await quick.first().click().catch(() => {});
          else {
            await page.locator("[data-projects-thread]").filter({ hasText: thread.name }).first().click();
            await page.locator("[data-projects-thread-view]").getByRole("button", { name: /^Stop/ }).first().click().catch(() => {});
            await toMain();
          }
        }
        if (working.length === 0 && !now.orchestratorBusy) break;
        await page.waitForTimeout(3000);
      }
      const after = await driver.state();
      return { stillWorking: after.threads.filter((t) => t.group === "working").map((t) => t.name), orchestratorBusy: after.orchestratorBusy };
    },
    async screenshot(file) {
      await page.screenshot({ path: file });
    },
    async close() {
      await browser.close().catch(() => {});
      await server?.stop();
    },
  };
  return driver;
}
