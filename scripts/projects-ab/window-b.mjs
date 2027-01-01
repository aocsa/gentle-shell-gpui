// Side B through the window: the real app (a debug build with GPUI Kit's
// driver) on a virtual screen of its own. A person's actions go through the
// window: presses land where the control is drawn, typing and keys go to
// what has focus. What the person sees is read as a screen reader hears it:
// the app's accessibility tree over AT-SPI, on a D-Bus of the run's own
// (lib/atspi-tree.py, lib/window-read.mjs). The protocol driver underneath
// keeps only the host's part: the server and its restart. A method that needs
// the protocol for what a person does or sees marks the run `protocol`, and
// such a case is never compared. Where the window has no way, it throws
// "not built: …".
import { execFile, execFileSync, spawn } from "node:child_process";
import { existsSync, mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import { promisify } from "node:util";
import { click, HEIGHT, startApp, until, virtualScreen, WIDTH } from "./lib/app-window.mjs";
import { PATHS } from "./lib/env.mjs";
import { below, panelNode, questionsOf, readChatB, readContextB, readMachinesB, readPanelB, readSidebar, treeOf } from "./lib/window-read.mjs";
import { screenshotDisplay } from "./lib/xwd-png.mjs";

const run_ = promisify(execFile);
const TREE = fileURLToPath(new URL("./lib/atspi-tree.py", import.meta.url));
const CLIP = fileURLToPath(new URL("./lib/clip.py", import.meta.url));
/** Words longer than this are pasted instead of typed. */
const PASTE_ABOVE = 200;
const SHIM = fileURLToPath(new URL("./lib/clock-shim.c", import.meta.url));
const notBuilt = (part) => new Error(`not built: ${part}`);
const pause = (ms) => new Promise((done) => setTimeout(done, ms));
const center = (node) => `${Math.round(node.box[0] + node.box[2] / 2)} ${Math.round(node.box[1] + node.box[3] / 2)}`;
const shown = (node) => node?.box && node.box[2] > 0 && node.box[3] > 0;

/** A private D-Bus with the accessibility bus on it, for one run's app. */
async function accessibilityBus(dir, display, env) {
  const address = `unix:path=${join(dir, "bus")}`;
  const bus = spawn("dbus-daemon", ["--session", `--address=${address}`, "--nofork", "--nopidfile"], { stdio: "ignore" });
  for (let n = 0; n < 50 && !existsSync(join(dir, "bus")); n++) await pause(100);
  const vars = { ...env, DISPLAY: display, DBUS_SESSION_BUS_ADDRESS: address, NO_AT_BRIDGE: "0" };
  const launcher = spawn("/usr/libexec/at-spi-bus-launcher", ["--launch-immediately", "--a11y=1"], { env: vars, stdio: "ignore" });
  // Until the accessibility bus answers on the run's D-Bus.
  for (let n = 0; n < 100; n++) {
    const up = await run_("dbus-send", ["--print-reply", `--bus=${address}`, "--dest=org.a11y.Bus", "/org/a11y/bus", "org.a11y.Bus.GetAddress"], { timeout: 2000 }).then(
      () => true,
      () => false,
    );
    if (up) break;
    await pause(100);
  }
  return { address, vars, stop: () => (launcher.kill(), bus.kill()) };
}

/**
 * `protocol` is side B's protocol driver for the same server; answers a driver
 * whose person's actions and reads go through the window.
 */
export async function throughWindow(protocol, { run, env, projects, threadOf, setCurrent }) {
  const slot = (run.port - PATHS.firstPort) % 500;
  // Displays of their own: AB_DISPLAY (600 by default) plus the case's slot, so two runs at once don't meet.
  const screen = await virtualScreen(Number(process.env.AB_DISPLAY ?? 600) + slot);
  const a11y = await accessibilityBus(run.dir, screen.display, env);
  // A wall clock the case can move (B6), in the app alone.
  const clockFile = join(run.dir, "clock");
  writeFileSync(clockFile, "0\n");
  let preload = {};
  if (run.clock) {
    const shim = join(run.dir, "clock-shim.so");
    execFileSync("cc", ["-shared", "-fPIC", "-O2", "-o", shim, SHIM, "-ldl"]);
    preload = { LD_PRELOAD: shim, AB_CLOCK_FILE: clockFile };
  }
  const appEnv = { ...env, DBUS_SESSION_BUS_ADDRESS: a11y.address, ...preload };
  // Two choices a person can make in Configuration › Theme, taken so the window redraws only when something changes:
  // a still backdrop, and no animation while agents work.
  const appData = join(run.dir, "app");
  mkdirSync(appData, { recursive: true });
  const appSettings = join(appData, "settings.json");
  const had = existsSync(appSettings) ? JSON.parse(readFileSync(appSettings, "utf8")) : {};
  writeFileSync(appSettings, `${JSON.stringify({ ...had, backdropMotion: "still", animateWhileWorking: false }, null, 2)}\n`);
  const folder = join(env.HOME, "sample");
  const launch = () => startApp(appEnv, { display: screen.display, dataDir: join(run.dir, "app"), socket: join(run.dir, `driver-${Date.now()}.sock`), folder });
  let app;
  try {
    app = await launch();
    await until(app, "id:welcome-skip", "the welcome", 60_000)
      .then(() => click(app, "id:welcome-skip"))
      .catch(() => {});
    await until(app, "id:command-center-entry", "the workspace", 60_000);
  } catch (error) {
    // A window that never came up leaves nothing behind: its display and buses go, for the next case in this slot.
    await app?.stop().catch(() => {});
    a11y.stop();
    screen.stop();
    throw error;
  }

  let used = false;
  /** A method that reached for the protocol for the person: the case isn't compared. */
  const viaProtocol = () => {
    used = true;
  };
  /**
   * The harness's own time, told apart: typing (and pasting), scrolling, waiting (for the window to draw or for what
   * a step needs) and reading the accessibility tree. Only the outermost of nested parts counts.
   */
  const costs = { typing: 0, scrolling: 0, waiting: 0, reading: 0 };
  let inCost = false;
  const cost = (kind, work) => async (...args) => {
    if (inCost) return work(...args);
    inCost = true;
    const start = Date.now();
    try {
      return await work(...args);
    } finally {
      costs[kind] += Date.now() - start;
      inCost = false;
    }
  };
  const tree = cost("reading", async () => {
    const { stdout } = await run_("python3", ["-W", "ignore", TREE, "gentle-shell-gpui"], { env: a11y.vars, maxBuffer: 64 * 1024 * 1024, timeout: 60_000 });
    return treeOf(stdout.trim().split("\n").filter(Boolean).map((line) => JSON.parse(line)));
  });
  /** Until the window has drawn what the last action changed (the driver's `frame`: two frames drawn). */
  const settle = cost("waiting", async () => {
    const reply = await app.send("frame 2");
    if (!reply.ok) await pause(200);
  });
  /** Until the words typed into `node` (a composer) went: it is empty again. */
  const sent = async (node) => {
    await settle();
    await find((n) => n.role === node.role && n.name === node.name && !(n.value ?? "").trim(), "the words to go", 10_000).catch(() => {});
  };
  const press = async (node) => {
    if (!shown(node)) throw new Error(`side B window: ${node?.role} "${node?.name}" isn't drawn`);
    // Below or above the window: the list under it is scrolled with the wheel, as a person does, until it is in sight.
    const off = (n) => n.box[1] + n.box[3] / 2 > HEIGHT - 20 || n.box[1] < 40;
    let was = [];
    if (off(node)) {
      // The node as the tree has it now, with its ancestors, to know it again once scrolled.
      was = await tree();
      node = was.find((c) => c.role === node.role && c.name === node.name && c.box.join() === node.box.join()) ?? node;
    }
    for (let n = 0; n < 20 && off(node); n++) {
      const x = Math.min(Math.max(node.box[0] + 20, 5), WIDTH - 10);
      await app.send(`scroll ${x} ${Math.round(HEIGHT / 2)} 0 ${node.box[1] < 40 ? 250 : -250}`);
      await settle();
      // The same node after the scroll: same role and name, under the same named ancestors (a row's Resolve, not
      // another row's), and the same place among its like.
      const nodes = await tree();
      const lineage = (one, all) => {
        const byIx = new Map(all.map((c) => [c.ix, c]));
        const names = [];
        for (let at = byIx.get(one.parent); at; at = byIx.get(at.parent)) if (at.name) names.push(`${at.role}:${at.name}`);
        return names.join("/");
      };
      const like = (all) => all.filter((c) => c.role === node.role && c.name === node.name && lineage(c, all) === wanted);
      const wanted = lineage(node, was);
      const place = like(was).indexOf(node);
      const again = like(nodes).filter(shown);
      if (again.length === 0) break;
      node = again[Math.min(Math.max(place, 0), again.length - 1)];
      was = nodes;
    }
    if (off(node)) throw new Error(`side B window: "${node.name}" stays outside the window at y ${node.box[1]}`);
    const reply = await app.send(`click ${center(node)}`);
    if (!reply.ok) throw new Error(`side B window: pressing "${node.name}": ${reply.error}`);
    await settle();
  };
  /** The first drawn node `test` accepts, waited for. */
  const find = cost("waiting", async (test, what, ms = 30_000, scope) => {
    const start = Date.now();
    for (;;) {
      const nodes = await tree();
      const pool = scope ? scope(nodes) : nodes;
      const found = pool.find((n) => shown(n) && test(n));
      if (found) return { node: found, nodes };
      if (Date.now() - start > ms) throw new Error(`side B window: never found ${what}`);
      await pause(300);
    }
  });
  const inPanel = (nodes) => {
    const panel = panelNode(nodes);
    return panel ? below(panel) : [];
  };
  const outsidePanel = (nodes) => {
    const panel = panelNode(nodes);
    return nodes.filter((n) => !panel || (n.box && n.box[0] + n.box[2] <= panel.box[0] + 2));
  };
  const named = (role, name) => (n) => n.role === role && (typeof name === "string" ? n.name === name : name.test(n.name));
  /** Puts `text` on the display's clipboard and pastes it into the field in focus; checks the field took it whole. */
  const paste = cost("typing", async (node, text) => {
    const holder = spawn("python3", ["-W", "ignore", CLIP], { env: { ...a11y.vars, GDK_BACKEND: "x11" }, stdio: ["pipe", "pipe", "pipe"] });
    try {
      await new Promise((done, fail) => {
        let said = "";
        const timer = setTimeout(() => fail(new Error(`side B window: the clipboard never took the text: ${said}`)), 15_000);
        holder.stdout.on("data", (part) => {
          if (String(part).includes("ready")) {
            clearTimeout(timer);
            done();
          }
        });
        holder.stderr.on("data", (part) => (said += part));
        holder.on("exit", (code) => {
          clearTimeout(timer);
          fail(new Error(`side B window: the clipboard holder ended (${code}): ${said}`));
        });
        holder.stdin.end(text);
      });
      const before = (await tree()).find((n) => n.role === node.role && n.name === node.name && shown(n))?.value ?? "";
      await app.send("key ctrl-v");
      // Until the field holds the words; a field that reads its words back must hold exactly them.
      const start = Date.now();
      let lastLength = -1;
      for (;;) {
        const now = (await tree()).find((n) => n.role === node.role && n.name === node.name && shown(n));
        const value = now?.value ?? null;
        if (value === null) break;
        if (value === before + text) break;
        // A long paste stands in the composer as a chip ("[Pasted text #1] "), and goes whole with the message.
        if (/\[Pasted text #\d+\]/.test(value) && !/\[Pasted text #\d+\]/.test(before)) break;
        // A field with a limit (Instructions 4000, Memory 12000) keeps what fits: the start of the words, no longer
        // growing. What it did with the rest is the case's to check.
        if (value.length > before.length && (before + text).startsWith(value) && value.length === lastLength) break;
        lastLength = value.length;
        if (Date.now() - start > 15_000) {
          throw new Error(`side B window: the paste into "${node.name}" doesn't hold the text: ${value.length} characters, want ${(before + text).length}`);
        }
        await settle();
      }
    } finally {
      holder.kill();
    }
  });
  const type = cost("typing", async (node, text, { clear = true } = {}) => {
    // A text field takes focus from the driver's own press on it, by its label where that is unique.
    const byLabel = await app.send(`click label:${JSON.stringify(node.name)}`);
    if (!byLabel.ok) await press(node);
    await settle();
    if (clear) {
      await app.send("key ctrl-a");
      await app.send("key backspace");
    }
    // Long words are pasted, as a person pastes them: the clipboard of the run's own display, then ctrl-v. Typing them
    // key by key takes minutes (a frame a key), where side A inserts them at once.
    if (String(text).length > PASTE_ABOVE) {
      await paste(node, String(text));
      return;
    }
    const lines = String(text).split("\n");
    for (const [at, line] of lines.entries()) {
      if (at > 0) await app.send("key shift-enter");
      // The driver's type takes one line at a time, in pieces it can send; it drops a piece's leading spaces, so each
      // piece starts where the text doesn't have one.
      let rest = line;
      while (rest.length > 0) {
        let cut = Math.min(rest.length, 2000);
        while (cut < rest.length && rest[cut] === " ") cut += 1;
        if (rest.startsWith(" ")) {
          const spaces = rest.match(/^ +/)[0].length;
          for (let n = 0; n < spaces; n++) await app.send("key space");
          rest = rest.slice(spaces);
          continue;
        }
        await app.send(`type ${rest.slice(0, cut)}`);
        rest = rest.slice(cut);
      }
    }
  });
  /** The panel draws only the tabs that fit whole; "Earlier tabs" and "More tabs" reach the rest. */
  const tab = async (name) => {
    // A view named after a document is our Markdown file's name, with its extension (a row of "Differences on purpose").
    const wanted = (n) => n.role === "page tab" && new RegExp(`^${name.replace(/[.*+?^${}()|[\]\\]/g, "\\$&")}(\\.md|\\.html)?(,|$)`).test(n.name) && shown(n);
    for (const way of ["Earlier tabs", "More tabs"]) {
      for (let n = 0; n < 30; n++) {
        const inside = inPanel(await tree());
        const found = inside.find(wanted);
        if (found) return press(found);
        const step = inside.find((c) => c.role === "push button" && c.name === way && shown(c) && c.states?.sensitive !== false);
        if (!step) break;
        await press(step);
      }
    }
    throw new Error(`side B window: no tab ${name} in the panel`);
  };
  /** Every tab of the panel, reached with "Earlier tabs" and "More tabs". */
  const allTabs = async () => {
    for (let n = 0; n < 20; n++) {
      const back = inPanel(await tree()).find((c) => c.role === "push button" && c.name === "Earlier tabs" && shown(c) && c.states?.sensitive !== false);
      if (!back) break;
      await press(back);
    }
    // Views may share a name ("Custom view"), so tabs are counted by place: "More tabs" moves the strip on by one tab,
    // and the tab it brings in is the last one drawn.
    const strip = (nodes) => inPanel(nodes).filter((c) => c.role === "page tab" && shown(c));
    // Until "More tabs" goes (or can't be pressed): the last tab is in sight then.
    const names = strip(await tree()).map((t) => t.name);
    for (let n = 0; n < 30; n++) {
      const more = inPanel(await tree()).find((c) => c.role === "push button" && c.name === "More tabs" && shown(c) && c.states?.sensitive !== false);
      if (!more) return names;
      await press(more);
      names.push(strip(await tree()).at(-1).name);
    }
    throw new Error(`the app's: "More tabs" never reaches the last tab (${names.length} presses)`);
  };
  /** A custom view's action, from its menu ("View actions") where it has one. */
  const viewAction = async (label) => {
    const inside = inPanel(await tree());
    const direct = inside.find((c) => c.role === "push button" && c.name === label && shown(c));
    if (direct) return press(direct);
    const menu = inside.find((c) => c.role === "push button" && c.name === "View actions" && shown(c));
    if (!menu) throw notBuilt(`"${label}" of a custom view`);
    await press(menu);
    await press((await find((c) => (c.role === "menu item" || c.role === "push button") && c.name === label, label, 10_000)).node);
  };
  /** Back to the Threads tab, out of a thread's view. */
  const toThreads = async () => {
    const nodes = await tree();
    const back = inPanel(nodes).find((n) => n.role === "push button" && /^Back/.test(n.name) && shown(n));
    if (back) await press(back);
    await tab("Threads");
    // Folded groups (Resolved starts folded) are opened to be read: a heading with a count and no rows under it.
    for (const section of inPanel(await tree()).filter((n) => n.role === "panel" && / · [1-9]\d*$/.test(n.name))) {
      if (below(section).some((c) => c.role === "list item")) continue;
      const heading = section.children.find((c) => c.role === "push button" && shown(c));
      if (heading) await press(heading);
    }
  };
  const rowOf = async (name) => {
    await toThreads();
    const { node, nodes } = await find(
      (n) => n.role === "list item" && below(n).some((c) => c.role === "push button" && c.name === `Open thread ${name}`),
      `the row of ${name}`,
      30_000,
      inPanel,
    );
    return { row: node, nodes };
  };
  const inRow = async (name, test, what) => {
    const { row } = await rowOf(name);
    const found = below(row).find((n) => shown(n) && test(n));
    if (!found) throw notBuilt(`${what} of a thread in the window`);
    return found;
  };
  const machinesKnown = [];
  const addedByHost = new Set();
  let currentName;
  /** A thread's view was opened and nothing has shown the orchestrator since (see `awayFromOrchestrator`). */
  let threadShown = false;
  /** The tab of the chat made a project in F4, by its name then. */
  let adopted = null;
  /** When the server was last started again, by the host. */
  let restartedAt = 0;
  /** Shows the current project's orchestrator: its row in the sidebar's Projects section. */
  const toOrchestrator = async (name = currentName) => {
    // After a restart the app lists its projects again once it hears from the server: waited for.
    let row;
    for (let start = Date.now(); !row; await pause(500)) {
      row = readSidebar(await tree()).find((r) => r.project === name);
      if (!row && Date.now() - start > 30_000) throw new Error(`side B window: no row of project ${name} in the sidebar`);
    }
    await press(row.node);
    await settle();
    threadShown = false;
  };
  /**
   * Whether something other than the current project's orchestrator is shown. Builds that list a project's sessions
   * as tabs in the sidebar say so by the selected tab's name; later builds list none (the project's row in PROJECTS
   * shows as chosen for its orchestrator and its threads alike), so there the driver goes by what it opened itself: a
   * thread's view, opened from its row.
   */
  const awayFromOrchestrator = async () => {
    if (currentName === undefined) return false;
    const selected = (await tree()).find((n) => n.role === "page tab" && n.states?.selected && n.box[0] < 300);
    return selected ? selected.name !== currentName : threadShown;
  };
  /**
   * Out of a thread's view, as side A is whenever it goes back to its list (`toThreads`): the orchestrator's tab shown,
   * so nothing a thread does next counts as seen.
   */
  const leave = async () => {
    if (await awayFromOrchestrator()) await toOrchestrator();
  };
  const readConversation = async () => {
      // The thread lines are the orchestrator's conversation's, which draws only the part in sight: it is scrolled
      // through from its top, less than half its height at a time, and each screen joined to what came before where
      // they overlap (the messages around the lines tell one screen from another).
      const composer = outsidePanel(await tree()).find((n) => n.role === "entry" && n.name === "Message to the agent");
      const x = composer ? composer.box[0] + 40 : 600;
      // Between the conversation's title and the composer's own row of buttons (review, permission mode).
      const nodes0 = outsidePanel(await tree());
      const toolbar = nodes0.filter((n) => /^(Review (on|off)|Permission mode: )/.test(n.name) && shown(n)).map((n) => n.box[1]);
      const top = 40;
      const bottom = Math.min((composer?.box[1] ?? HEIGHT - 150) - 10, ...toolbar.map((y) => y - 4));
      // What is in sight, top to bottom, with where each begins: a message taller than the view (a long paste) is in
      // sight on several screens, and joins them.
      let screen = async () => {
        await settle();
        return outsidePanel(await tree())
          .filter((n) => shown(n) && n.box[0] >= 275 && n.box[1] < bottom && n.box[1] + n.box[3] > top)
          // Tooltips the pointer raises while scrolling are no part of the conversation.
          .filter((n) => !["panel", "filler", "tool tip"].includes(n.role) && ((n.name ?? "").trim() || (n.value ?? "").trim()))
          // The button that jumps to the latest output floats over the conversation.
          .filter((n) => n.name !== "Latest output")
          // Each turn's heading (a toggle that sticks over the conversation while its turn scrolls by): not part of it;
          // the person's message it names is read as the message.
          .filter((n) => n.role !== "toggle button")
          .toSorted((p, q) => p.box[1] - q.box[1] || p.box[0] - q.box[0])
          .map((n) => ({ said: `${n.role}|${n.name}|${n.value ?? ""}`, node: { role: n.role, name: n.name, value: n.value ?? "", box: n.box }, y: n.box[1] }));
      };
      const signature = (items) => items.map((item) => `${item.said}@${item.y}`).join("\n");
      // What stays put while the conversation scrolls (a title over it) is no part of it: found on the way up.
      const sticky = new Set();
      for (let n = 0, last = null; n < 30; n++) {
        const was = await screen();
        await app.send(`scroll ${x} 400 0 3000`);
        const now = await screen();
        // Only what is one of a kind on both screens tells: "Copy answer" and "Noted." repeat.
        const once = (items) => items.filter((item) => items.filter((one) => one.said === item.said).length === 1);
        const [w, o] = [once(was), once(now)];
        const pairs = o.map((item) => [w.find((one) => one.said === item.said), item]).filter(([one]) => one);
        if (pairs.some(([one, item]) => one.y !== item.y)) for (const [one, item] of pairs) if (one.y === item.y) sticky.add(`${item.said}@${item.y}`);
        if (signature(now) === last) break;
        last = signature(now);
      }
      const unstuck = screen;
      screen = async () => (await unstuck()).filter((item) => !sticky.has(`${item.said}@${item.y}`));
      const all = await screen();
      let prev = all;
      let before = signature(all);
      let joinsUnsure = 0;
      // How far one scroll moves the conversation, as learnt where a screen could be joined one way only.
      let step;
      for (let n = 0; n < 300; n++) {
        await app.send(`scroll ${x} 400 0 -${Math.max(80, Math.floor((bottom - top) / 3))}`);
        const after = await screen();
        if (signature(after) === before) break;
        before = signature(after);
        // Every way the new screen's first items can end what came before, each with how far it says the view moved
        // (the same for all the items it pairs, or it isn't a way). Messages that repeat ("Noted.") allow several.
        const ways = [];
        for (let k = Math.min(prev.length, after.length); k > 0; k--) {
          const pairs = after.slice(0, k).map((item, at) => [prev[prev.length - k + at], item]);
          if (!pairs.every(([was, is]) => was.said === is.said)) continue;
          const moved = pairs.map(([was, is]) => was.y - is.y);
          if (Math.max(...moved) - Math.min(...moved) > 8) continue;
          ways.push({ k, moved: moved[0] });
        }
        // A screen that shares nothing with the one before (a jump past a tall block): taken whole, and said.
        if (ways.length === 0 && prev.length > 0 && after.length > 0) joinsUnsure += 1;
        let way = ways[0];
        if (ways.length > 1 && step !== undefined) way = ways.toSorted((p, q) => Math.abs(p.moved - step) - Math.abs(q.moved - step))[0];
        if (ways.length === 1) step = way.moved;
        all.push(...after.slice(way?.k ?? 0));
        prev = after;
      }
      // What each is, as a person sees it: a message is the person's when "Copy message" follows it, the agent's
      // when "Copy answer" does.
      const items = [];
      for (const [at, { node }] of all.entries()) {
        const [line] = readChatB([node]);
        if (line) items.push(line);
        else if (node.role === "push button" && /^Copy (message|answer)$/.test(node.name)) continue;
        else if (node.role === "radio button" || (node.role === "entry" && node.name === "Or write your own answer") || /^(Submit|Decline|Show more)$/.test(node.name)) {
          // A question to the person: its card, one item however many parts it has.
          if (items.at(-1)?.kind !== "question") items.push({ kind: "question" });
        }
        else if (node.role === "document frame") {
          const next = all.slice(at + 1).find((item) => item.node.role === "push button" && /^Copy (message|answer)$/.test(item.node.name));
          items.push({ kind: next?.node.name === "Copy message" ? "person" : "agent", text: node.value.replace(/\s+/g, " ").trim() });
        } else if (node.role === "push button") items.push({ kind: "activity", name: node.name });
        else items.push({ kind: "other", text: (node.name || node.value).replace(/\s+/g, " ").trim() });
      }
      if (joinsUnsure > 0) items.push({ kind: "unsure", text: `${joinsUnsure} screens of the conversation joined without a message in common` });
      return items;
  };
  /** A thread's own tab, opened from its row and left shown. */
  const openTab = async (name) => {
    const open = await inRow(name, named("push button", `Open thread ${name}`), "the open button");
    await press(open);
    await settle();
    threadShown = true;
  };
  const panel = async () => {
    // Side A reads its panel from the list, which closes a thread's view there; here a thread's view is its tab, so
    // the orchestrator's tab is shown instead (no thread is open while the panel is read, on either side).
    if (await awayFromOrchestrator()) await toOrchestrator();
    await toThreads();
    await settle();
    return readPanelB(await tree(), { machines: machinesKnown });
  };

  const driver = {
    ...protocol,
    through: "window",
    /** The harness's own time in this run, by kind, in ms. */
    get costs() {
      return { ...costs };
    },
    /** The window itself, for a look from outside a case (a probe): its tree, a press, a driver command. */
    window: { tree: () => tree(), press: (node) => press(node), send: (command) => app.send(command) },
    get usedProtocol() {
      return used;
    },
    async createProject(name) {
      const { node } = await find(named("push button", "New project"), "the sidebar's New project");
      // The first run's intro takes presses away for a while: pressed again until the sheet opens.
      let opened = false;
      for (let n = 0; n < 30 && !opened; n++) {
        await press(node);
        opened = (await until(app, 'label:"Project name"', "the new project sheet", 1500).catch(() => [])).length > 0;
      }
      if (!opened) throw new Error("side B window: the new project sheet never opened");
      await click(app, 'label:"Project name"');
      await app.send(`type ${name}`);
      await click(app, "id:new-project-create");
      // The harness's map of names to ids, for its trace and the host's part; the person sees the row.
      await find((n) => n.role === "push button" && (n.name === name || n.name === `${name} · Needs you`), `the row of project ${name}`);
      const made = (await protocol.projectsWithIds()).find((p) => p.name === name);
      projects.set(name, { id: made.id, session: made.session });
      setCurrent(name);
      currentName = name;
      await find(named("entry", "Message to the agent"), "the project's conversation", 30_000, outsidePanel);
      // Pi Roam's agents ask nobody before a command: the person picks the mode that doesn't ask, in the picker.
      if (process.env.AB_B_MODE !== "normal") {
        // Until the session's agent is up the picker says "still loading; try again in a moment" in a banner that stays:
        // the person waits until the model button stops saying "waiting for the agent". Tried again only if still refused.
        await find(
          (n) => n.role === "push button" && n.name === "Choose model",
          "the session's agent to be up",
          60_000,
          (nodes) => (outsidePanel(nodes).some((n) => /waiting for the agent/.test(n.name)) ? [] : outsidePanel(nodes)),
        ).catch(() => {});
        let picked = false;
        for (let n = 0; n < 20 && !picked; n++) {
          const { node: picker } = await find(named("push button", /^Permission mode: /), "the mode picker", 15_000, outsidePanel);
          if (picker.name === "Permission mode: Super YOLO") break;
          await press(picker);
          await press((await find(named("list item", "Super YOLO"), "Super YOLO in the picker", 10_000)).node);
          picked = (await find(named("push button", "Permission mode: Super YOLO"), "the mode picked", 3_000, outsidePanel).catch(() => null)) !== null;
          if (!picked) await pause(1500);
        }
        if (!picked && !outsidePanel(await tree()).some((n) => n.name === "Permission mode: Super YOLO")) {
          throw new Error("side B window: the mode picker never took Super YOLO");
        }
      }
      return { name };
    },
    async use(name) {
      await toOrchestrator(name);
      setCurrent(name);
      currentName = name;
      await find(named("landmark", "Project"), "the Project panel");
    },
    async starters() {
      const { nodes } = await find(named("push button", /^(Pick up recent work|Add a repo|Make a plan|Use my tools)$/), "the ways to begin", 15_000, outsidePanel).catch(() => ({ nodes: [] }));
      return outsidePanel(nodes).filter((n) => n.role === "push button" && /^(Pick up recent work|Add a repo|Make a plan|Use my tools)$/.test(n.name)).map((n) => n.name);
    },
    async tell(text, { project } = {}) {
      if (project !== undefined) await driver.use(project);
      else await toOrchestrator();
      const { node } = await find(named("entry", "Message to the agent"), "the orchestrator's composer", 30_000, outsidePanel);
      await type(node, text);
      await app.send("key enter");
      await sent(node);
    },
    async compact({ thread } = {}) {
      if (thread !== undefined) await openTab(thread);
      else await toOrchestrator();
      const { node } = await find(named("entry", "Message to the agent"), "the orchestrator's composer", 30_000, outsidePanel);
      await type(node, "/compact");
      await app.send("key enter");
      await pause(500);
      const after = outsidePanel(await tree()).find((n) => n.role === "entry" && n.name === "Message to the agent");
      if (after?.value?.trim()) await app.send("key enter");
    },
    /**
     * The person opens a thread and reads it (it counts as seen). It stays open, as side A's view does, until the
     * panel is read next (side A's list closes the view then; `panel` leaves the tab).
     */
    async openThread(name) {
      await openTab(name);
    },
    async write(name, text) {
      // A thread opens as a tab of its own beside the orchestrator's; its composer is the main one then.
      await openTab(name);
      const { node } = await find(named("entry", "Message to the agent"), `${name}'s composer`, 15_000, outsidePanel);
      await type(node, text);
      await app.send("key enter");
      await sent(node);
    },
    async answer(name, choice, { where = "panel", expand = true, question } = {}) {
      if (where !== "panel") {
        await openTab(name);
        const { node: radio } = await find(named("radio button", choice), `a card of ${name}'s question`, 15_000, outsidePanel).catch(() => {
          throw notBuilt("answering a question from its card in the thread");
        });
        await press(radio);
        await press((await find(named("push button", "Submit"), "the card's Submit", 10_000, outsidePanel)).node);
        return;
      }
      const { row } = await rowOf(name);
      const asks = questionsOf(row).filter((q) => question === undefined || q.text.includes(question));
      if (asks.length === 0) throw new Error(`side B window: ${name} asks nothing${question ? ` like ${question}` : ""}`);
      const { panel: box } = asks[0];
      const more = below(box).find((n) => n.role === "push button" && n.name === "Show more" && shown(n));
      if (expand && more) await press(more);
      const fresh = questionsOf((await rowOf(name)).row).find((q) => q.text === asks[0].text) ?? asks[0];
      const radio = below(fresh.panel).find((n) => n.role === "radio button" && n.name === choice && shown(n));
      if (!radio) throw new Error(`side B window: no choice ${choice}`);
      await press(radio);
      await press(below(fresh.panel).find((n) => n.role === "push button" && n.name === "Submit" && shown(n)));
      // Just after a restart the app may not hear the server yet ("This computer's gentle-shell-server isn't
      // connected."), and the answer stays in its form: the person presses Submit again once it is.
      for (let n = 0; n < 15 && Date.now() - restartedAt < 90_000; n++) {
        await pause(2000);
        const still = questionsOf((await rowOf(name)).row).find((q) => q.text === fresh.text);
        const submit = still && below(still.panel).find((c) => c.role === "push button" && c.name === "Submit" && shown(c) && c.states?.sensitive !== false);
        if (!submit) break;
        await press(submit);
      }
    },
    async askedToReadFirst(name) {
      const { row } = await rowOf(name);
      // The app says it in a status line (projects.ask.read_first) that carries its words as text, not as a name.
      return below(row).some((n) => /There is more to read/.test(n.name) || ["status bar", "status", "notification"].includes(n.role));
    },
    async decline(name) {
      const { row } = await rowOf(name);
      const [first] = questionsOf(row);
      if (!first) throw new Error(`side B window: ${name} asks nothing`);
      await press(below(first.panel).find((n) => n.role === "push button" && n.name === "Decline" && shown(n)));
    },
    async moreQuestions(name) {
      await press(await inRow(name, named("push button", /^Show (1|\d+) more questions?$/), "more questions on request"));
    },
    async stop(name) {
      // As on side A: the row's own Stop where it has one (a quiet thread, one that asks while it runs), else in the thread.
      // Side A's row has a Stop of its own only while the thread is quiet; otherwise its Stop is in the thread, which is
      // opened (read) first. So here: a quiet thread's row Stop at once; any other thread opened first, then its Stop.
      const { row } = await rowOf(name);
      const quick = below(row).find((n) => shown(n) && n.role === "push button" && /^Stop/.test(n.name));
      if (quick && /quiet for/.test(row.name)) return press(quick);
      await openTab(name);
      const again = below((await rowOf(name)).row).find((n) => shown(n) && n.role === "push button" && /^Stop/.test(n.name));
      if (again) await press(again);
      else {
        const { node } = await find(named("push button", /^Stop/), `Stop in ${name}'s view`, 10_000, outsidePanel).catch(() => {
          throw notBuilt("Stop of a thread in the window");
        });
        await press(node);
      }
    },
    /** Out of any thread's view: the orchestrator's tab, and the panel's list. No thread is open then. */
    async leaveThread() {
      await toOrchestrator();
      await toThreads();
    },
    // As on side A, where Resolve and Reopen are in the thread's own view: the thread is opened (read) first.
    async resolve(name) {
      await openTab(name);
      await press(await inRow(name, named("push button", "Resolve"), "Resolve"));
    },
    async reopen(name) {
      await openTab(name);
      await press(await inRow(name, named("push button", "Reopen"), "Reopen"));
    },
    async search(query) {
      await toThreads();
      const { node } = await find(named("entry", "Search threads"), "the search field", 10_000, inPanel);
      await type(node, query);
      await settle();
      const found = readPanelB(await tree(), { machines: machinesKnown });
      await type(node, "");
      return found;
    },
    async setInstructions(text) {
      await tab("Context");
      const { node, nodes } = await find((n) => n.role === "panel" && n.name.startsWith("Instructions, "), "the instructions", 10_000, inPanel);
      await type(below(node).find((c) => c.role === "entry"), text);
      await saveNear(nodes, node, text);
    },
    async setMemory(text) {
      await tab("Context");
      const { node, nodes } = await find((n) => n.role === "panel" && n.name.startsWith("Memory, "), "the memory", 10_000, inPanel);
      await type(below(node).find((c) => c.role === "entry"), text);
      await saveNear(nodes, node, text);
    },
    async addMemoryLine(line) {
      await tab("Context");
      const { node, nodes } = await find((n) => n.role === "panel" && n.name.startsWith("Memory, "), "the memory", 10_000, inPanel);
      const entry = below(node).find((c) => c.role === "entry");
      await press(entry);
      await app.send("key ctrl-end");
      await app.send("key shift-enter");
      await app.send(`type ${line}`);
      await saveNear(nodes, node);
    },
    async context() {
      await tab("Context");
      await settle();
      return readContextB(await tree());
    },
    async pin(name, pinned = true) {
      await fileButton(name, pinned ? `Pin ${name}` : `Unpin ${name}`, "toggle button");
    },
    async removeFile(name) {
      await fileButton(name, `Remove ${name} from the project`);
    },
    async machines() {
      await tab("Machines");
      await settle();
      const all = readMachinesB(await tree());
      for (const m of all) if (!machinesKnown.includes(m.name)) machinesKnown.push(m.name);
      return all;
    },
    async tick(name, on = true) {
      await tab("Machines");
      const own = name === "This device" ? "This machine" : name;
      const found = await find(named("check box", own), `the tick of ${own}`, 10_000, inPanel).catch(() => null);
      if (found === null && addedByHost.has(name)) {
        // A machine the app doesn't list (it was given to the server, not added in the app): ticked through the protocol.
        viaProtocol();
        return protocol.tick(name, on);
      }
      if (found === null) throw new Error(`side B window: never found the tick of ${own}`);
      const { node } = found;
      if (node.states?.sensitive === false) return false;
      if ((node.states?.checked === true) !== on) await press(node);
      return true;
    },
    async addMachine(machine) {
      // Adding an SSH machine is the app's Machines feature, not the Project panel's: the host's part here.
      viaProtocol();
      machinesKnown.push(machine.name);
      addedByHost.add(machine.name);
      return protocol.addMachine(machine);
    },
    async setFollow(on) {
      const { node: gear } = await find(named("toggle button", "Settings"), "the gear", 10_000, inPanel);
      await press(gear);
      const { node } = await find(named("check box", "Follow up on pull requests"), "Follow up on pull requests", 10_000, inPanel);
      if ((node.states?.checked === true) !== on) await press(node);
      await press(gear);
    },
    async addView() {
      const before = (await allTabs()).length;
      const { node } = await find(named("push button", "Add a custom view"), "Add a custom view", 10_000, inPanel);
      if (node.states?.sensitive === false) return false;
      await press(node);
      await settle();
      return (await allTabs()).length > before;
    },
    async views() {
      // A view that shows a Markdown file is named as the file; the original names it as the document (a row of
      // "Differences on purpose"): the extension alone is left out.
      return (await allTabs()).filter((n) => !/^(Threads|Context|Machines)(,|$)/.test(n)).map((n) => n.replace(/\.(md|html)$/, ""));
    },
    async pickArtifact(name) {
      await viewAction("Pin artifact");
      // The panel's list of the project's artifacts, each a button named as it (our Markdown file: with its extension).
      const { node: pick } = await find((n) => n.role === "push button" && (n.name === name || n.name === `${name}.md` || n.name === `${name}.html`), `the artifact ${name}`, 10_000, inPanel).catch(() => {
        throw notBuilt("picking an artifact for a custom view");
      });
      await press(pick);
    },
    async renameView(name, to) {
      await tab(name);
      await viewAction("Rename");
      // The view's name is edited in place, in the panel: the field that holds its name.
      const { node } = await find((n) => n.role === "entry" && n.name !== "Search threads", "the view's name", 10_000, inPanel);
      await type(node, to);
      await app.send("key enter");
    },
    async removeView(name) {
      await tab(name);
      await viewAction("Remove view");
    },
    async card(name) {
      await toOrchestrator();
      const nodes = await tree();
      const line = outsidePanel(nodes).find(
        (n) => n.role === "push button" && (n.name === `Sent to a thread: ${name}. Open it` || (/^Sent to \d+ threads: /.test(n.name) && n.name.split(": ")[1].split(". ")[0].split(", ").includes(name))),
      );
      if (!line) throw notBuilt("a thread's line in the conversation");
      if (line.name !== `Sent to a thread: ${name}. Open it`) {
        throw new Error(`the app's: ${name} has no line of its own in the conversation ("${line.name}"), and a card of several threads shows no steps`);
      }
      // The card comes after 350 ms on the line, or when the line has the focus.
      await app.send(`move ${center(line)}`);
      let card = [];
      for (let n = 0; n < 8 && card.length === 0; n++) {
        await pause(400);
        card = (await tree()).filter((c) => /^(Done|Now|To come): /.test(c.name));
      }
      if (card.length === 0) throw notBuilt("a thread's card, as the driver reads it");
      const stand = { Done: "done", Now: "now", "To come": "next" };
      return { text: "", steps: card.map((n) => ({ stand: stand[n.name.split(": ")[0]], text: n.name.split(": ").slice(1).join(": ") })) };
    },
    async makeProjectAgain() {
      // A project's own tab offers no "Make it a project": the refusal is that it isn't there.
      const nodes = await tree();
      const here = nodes.find((n) => n.role === "page tab" && shown(n) && n.box[0] < 300);
      if (here) {
        await app.send(`click ${center(here)} right`);
        await settle();
      } else {
        // Later builds list no tab of a project's sessions: the project's own menu is its row's in PROJECTS.
        const row = readSidebar(nodes).find((one) => one.project === currentName);
        if (!row) throw notBuilt("the session's tab or the project's row in the sidebar");
        const options = nodes.find((n) => n.role === "push button" && n.name === "Project options" && shown(n) && Math.abs(n.box[1] + n.box[3] / 2 - (row.node.box[1] + row.node.box[3] / 2)) < 12);
        if (options) await press(options);
        else await app.send(`click ${center(row.node)} right`);
        await settle();
      }
      const after = await tree();
      const offered = after.some((n) => n.name === "Make it a project");
      // What the menu offered, as evidence that it opened at all.
      const items = after.filter((n) => n.role === "menu item" && shown(n)).map((n) => n.name);
      await app.send("key escape");
      if (items.length === 0) throw new Error("side B window: the session's menu never opened");
      // Not offered counts as refused (the original offers it and says why not).
      return { refused: !offered, offered, reason: offered ? null : `the session's menu (${items.join(", ")}) offers no Make it a project` };
    },
    /** A plain chat: the sidebar's Agent button of the workspace, then the person's words. */
    async newChat(text) {
      await press((await find(named("push button", "Agent"), "the sidebar's Agent button")).node);
      // The new chat takes the selected tab (the workspace's empty one, or a new one): no project's panel in sight.
      await find(named("push button", "Make it a project"), "the new chat", 30_000, inPanel);
      const { node } = await find(named("entry", "Message to the agent"), "the chat's composer", 30_000, outsidePanel);
      await type(node, text);
      await app.send("key enter");
      await sent(node);
    },
    /** Renames the chat in sight, from its tab's menu. */
    async renameChat(name) {
      const chat = (await tree()).find((n) => n.role === "page tab" && n.states?.selected && n.box[0] < 300);
      if (!chat) throw new Error("side B window: no chat's tab in sight");
      await app.send(`click ${center(chat)} right`);
      await press((await find(named("menu item", "Rename"), "Rename in the tab's menu", 10_000)).node);
      await settle();
      await app.send("key ctrl-a");
      await app.send(`type ${name}`);
      await app.send("key enter");
      await find(named("page tab", name), `the chat's tab named ${name}`, 10_000);
    },
    /** Makes the chat in sight a project: "Make it a project" (its tab's menu, or the panel's button), once it can. */
    async adoptChat() {
      const before = readSidebar(await tree()).length;
      const chatTab = (nodes) => nodes.find((n) => n.role === "page tab" && n.states?.selected && n.box[0] < 300);
      const start = Date.now();
      while (readSidebar(await tree()).length <= before) {
        if (Date.now() - start > 60_000) throw new Error("side B window: the chat never became a project");
        const tabNode = chatTab(await tree());
        if (tabNode) {
          await app.send(`click ${center(tabNode)} right`);
          await settle();
        }
        const item = (await tree()).find((n) => n.role === "menu item" && n.name === "Make it a project" && shown(n));
        if (item) await press(item);
        else {
          if (tabNode) await app.send("key escape");
          const button = inPanel(await tree()).find((n) => n.role === "push button" && n.name === "Make it a project" && shown(n));
          if (!button) throw notBuilt("Make it a project for a plain chat");
          await press(button);
        }
        // A chat that is still in a turn is refused for now ("that session is running a turn"): tried again, as a person would.
        await pause(1500);
      }
      adopted = chatTab(await tree())?.name ?? null;
    },
    async projects() {
      return readSidebar(await tree()).map((r) => r.project);
    },
    async unlist(index = 0) {
      const rows = readSidebar(await tree());
      const row = rows[index];
      const options = (await tree()).find((n) => n.role === "push button" && n.name === "Project options" && shown(n) && Math.abs(n.box[1] + n.box[3] / 2 - (row.node.box[1] + row.node.box[3] / 2)) < 12);
      if (!options) throw notBuilt("a project row's options");
      await press(options);
      await press((await find((n) => n.name === "Remove from Projects", "Remove from Projects", 10_000)).node);
    },
    /** Add to Projects, from the menu of the tab that was taken off the list. */
    async relist() {
      const before = readSidebar(await tree()).length;
      const listed = readSidebar(await tree()).map((r) => r.project);
      const tabs = (await tree()).filter((n) => n.role === "page tab" && n.box[0] < 300 && shown(n));
      const off = tabs.find((n) => !listed.includes(n.name));
      if (!off) throw new Error("side B window: no tab of a session off the list");
      await app.send(`click ${center(off)} right`);
      await press((await find(named("menu item", "Add to Projects"), "Add to Projects in the tab's menu", 10_000)).node);
      await find(() => true, "the row back", 15_000, (nodes) => (readSidebar(nodes).length > before ? nodes : []));
    },
    /** The words of the chat made a project: its messages as a screen reader reads them. */
    async mainText() {
      const tabs = (await tree()).filter((n) => n.role === "page tab" && n.box[0] < 300 && shown(n));
      const it = tabs.find((n) => n.name === adopted);
      if (it) await press(it);
      await settle();
      return outsidePanel(await tree())
        .filter((n) => n.role === "document frame" && shown(n))
        .map((n) => n.value ?? n.name)
        .join("\n");
    },
    async later(minutes) {
      if (!run.clock) throw notBuilt("a movable clock: the case didn't ask for one");
      const now = Number(readFileSync(clockFile, "utf8")) || 0;
      writeFileSync(clockFile, `${now + minutes * 60}\n`);
      // The panel reads the time about every ten seconds while a thread works.
      await pause(11_000);
    },
    until: cost("waiting", async (test, what, timeout = 120_000) => {
      const start = Date.now();
      for (;;) {
        const now = await panel();
        if (now && test(now)) return now;
        // The work never got there: the side's, not the harness's.
        if (Date.now() - start > timeout) throw new Error(`timed out: never ${what}: ${JSON.stringify(now)?.slice(0, 1500)}`);
        await pause(300);
      }
    }),
    panel,
    chat: cost("scrolling", async () => {
      await toOrchestrator();
      return readConversation();
    }),
    /** The person picks the orchestrator's model, and its effort, in the composer's pickers. */
    async setModel(label, effort) {
      await toOrchestrator();
      await press((await find(named("push button", "Choose model"), "the model picker", 15_000, outsidePanel)).node);
      await press((await find(named("list item", label), `${label} in the picker`, 10_000)).node);
      if (effort !== undefined) {
        await press((await find((n) => n.role === "push button" && /^Effort: /.test(n.description ?? ""), "the effort picker", 10_000, outsidePanel)).node);
        await press((await find(named("list item", effort), `effort ${effort}`, 10_000)).node);
        await find((n) => n.role === "push button" && (n.description ?? "").startsWith(`Effort: ${effort}.`), `effort ${effort} taken`, 10_000, outsidePanel);
      }
    },
    /** A thread's own conversation, in its tab, everything a person sees there; then back, as side A's view closes. */
    threadChat: cost("scrolling", async (name) => {
      await openTab(name);
      // The tab as a person sees it first: the evidence for what is read there.
      screenshotDisplay(screen.display, join(run.out, `thread-${name}.png`));
      // And as a screen reader hears it then: what the reading below can see there.
      const heard = await tree();
      writeFileSync(join(run.out, `thread-${name}-tree.txt`), heard.filter((n) => n.name || n.value).map((n) => `${"  ".repeat(Math.min(n.depth ?? 0, 20))}${n.role} ${JSON.stringify(n.name)} ${JSON.stringify(n.box)}${n.value ? ` =${JSON.stringify(n.value)}` : ""}`).join("\n"));
      const items = await readConversation();
      await leave();
      return items;
    }),
    /** A picture of the window, at its one size (1280 × 820, side A's page as well). */
    async screenshot(path) {
      await settle();
      screenshotDisplay(screen.display, path);
    },
    /** The accessibility tree as read now, for a failed case's evidence. */
    debugTree: () => tree(),
    debugDriver: (line) => app.send(line),
    /** Presses the first drawn node named `name` (role optional), for diagnosis. */
    debugPress: async (name, role) => press((await find((n) => n.name === name && (!role || n.role === role), name, 10_000)).node),
    async restart(options) {
      await protocol.restart(options);
      restartedAt = Date.now();
    },
    async closeWindow() {
      await app.stop();
    },
    async openWindow() {
      app = await launch();
      await until(app, "id:command-center-entry", "the workspace", 60_000);
      const row = readSidebar(await tree())[0];
      if (row) await press(row.node);
      threadShown = false;
    },
    async close() {
      await app.stop();
      a11y.stop();
      screen.stop();
      await protocol.close();
    },
  };

  /** A file row's button in the Context tab, shown while the pointer is on its row. */
  async function fileButton(name, label, role = "push button") {
    await tab("Context");
    const { node: row } = await find((n) => n.role === "list item" && (n.name === name || n.name.startsWith(`${name}, `)), `the file ${name}`, 10_000, inPanel);
    await app.send(`move ${center(row)}`);
    await settle();
    const { node } = await find(named(role, label), label, 5_000, inPanel).catch(() => {
      throw notBuilt(`"${label}" on a file's row in the Context tab`);
    });
    await press(node);
    await settle();
  }

  /** The Save button that belongs to a field: the nearest above it. */
  async function saveNear(nodes, field, typed = "x") {
    // What was typed shows in the field's count ("Instructions, 31 / 4000"); a field that took nothing is the app's gap.
    const title = field.name.split(", ")[0];
    const now = inPanel(await tree()).find((n) => n.role === "panel" && n.name.startsWith(`${title}, `));
    if (typed !== "" && now && / 0 \/ /.test(now.name)) throw new Error(`side B window: the ${title} field took no typing: it still reads "${now.name}" with the focus in it (the app's)`);
    const saves = inPanel(nodes).filter((n) => n.role === "push button" && n.name === "Save" && shown(n) && n.box[1] <= field.box[1]);
    const save = saves.toSorted((a, b) => b.box[1] - a.box[1])[0];
    if (!save) throw notBuilt("a Save button by the field");
    await press(save);
    await settle();
  }
  return driver;
}
