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
import { existsSync, readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import { promisify } from "node:util";
import { click, HEIGHT, startApp, until, virtualScreen } from "./lib/app-window.mjs";
import { PATHS } from "./lib/env.mjs";
import { below, panelNode, questionsOf, readChatB, readContextB, readMachinesB, readPanelB, readSidebar, treeOf } from "./lib/window-read.mjs";
import { screenshotDisplay } from "./lib/xwd-png.mjs";

const run_ = promisify(execFile);
const TREE = fileURLToPath(new URL("./lib/atspi-tree.py", import.meta.url));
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
  await pause(1200);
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
  const folder = join(env.HOME, "sample");
  const launch = () => startApp(appEnv, { display: screen.display, dataDir: join(run.dir, "app"), socket: join(run.dir, `driver-${Date.now()}.sock`), folder });
  let app = await launch();
  await until(app, "id:welcome-skip", "the welcome", 60_000)
    .then(() => click(app, "id:welcome-skip"))
    .catch(() => {});
  await until(app, "id:command-center-entry", "the workspace", 60_000);

  let used = false;
  /** A method that reached for the protocol for the person: the case isn't compared. */
  const viaProtocol = () => {
    used = true;
  };
  const tree = async () => {
    const { stdout } = await run_("python3", ["-W", "ignore", TREE, "gentle-shell-gpui"], { env: a11y.vars, maxBuffer: 64 * 1024 * 1024, timeout: 60_000 });
    return treeOf(stdout.trim().split("\n").filter(Boolean).map((line) => JSON.parse(line)));
  };
  const press = async (node) => {
    if (!shown(node)) throw new Error(`side B window: ${node?.role} "${node?.name}" isn't drawn`);
    // Below or above the window: the list under it is scrolled with the wheel, as a person does, until it is in sight.
    const off = (n) => n.box[1] + n.box[3] / 2 > HEIGHT - 20 || n.box[1] < 40;
    for (let n = 0; n < 20 && off(node); n++) {
      const x = Math.min(Math.max(node.box[0] + 20, 5), 1430);
      await app.send(`scroll ${x} ${Math.round(HEIGHT / 2)} 0 ${node.box[1] < 40 ? 250 : -250}`);
      await pause(300);
      const again = (await tree()).filter((c) => c.role === node.role && c.name === node.name && shown(c));
      if (again.length === 0) break;
      node = again.toSorted((a, b) => Math.abs(a.box[0] - node.box[0]) - Math.abs(b.box[0] - node.box[0]))[0];
    }
    if (off(node)) throw new Error(`side B window: "${node.name}" stays outside the window at y ${node.box[1]}`);
    const reply = await app.send(`click ${center(node)}`);
    if (!reply.ok) throw new Error(`side B window: pressing "${node.name}": ${reply.error}`);
    await pause(250);
  };
  /** The first drawn node `test` accepts, waited for. */
  const find = async (test, what, ms = 30_000, scope) => {
    const start = Date.now();
    for (;;) {
      const nodes = await tree();
      const pool = scope ? scope(nodes) : nodes;
      const found = pool.find((n) => shown(n) && test(n));
      if (found) return { node: found, nodes };
      if (Date.now() - start > ms) throw new Error(`side B window: never found ${what}`);
      await pause(300);
    }
  };
  const inPanel = (nodes) => {
    const panel = panelNode(nodes);
    return panel ? below(panel) : [];
  };
  const outsidePanel = (nodes) => {
    const panel = panelNode(nodes);
    return nodes.filter((n) => !panel || (n.box && n.box[0] + n.box[2] <= panel.box[0] + 2));
  };
  const named = (role, name) => (n) => n.role === role && (typeof name === "string" ? n.name === name : name.test(n.name));
  const type = async (node, text, { clear = true } = {}) => {
    // A text field takes focus from the driver's own press on it, by its label where that is unique.
    const byLabel = await app.send(`click label:${JSON.stringify(node.name)}`);
    if (!byLabel.ok) await press(node);
    await pause(150);
    if (clear) {
      await app.send("key ctrl-a");
      await app.send("key backspace");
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
  };
  /** The panel draws only the tabs that fit whole; "Earlier tabs" and "More tabs" reach the rest. */
  const tab = async (name) => {
    // A view named after a document is our Markdown file's name, with its extension (a row of "Differences on purpose").
    const wanted = (n) => n.role === "page tab" && new RegExp(`^${name.replace(/[.*+?^${}()|[\]\\]/g, "\\$&")}(\\.md|\\.html)?(,|$)`).test(n.name) && shown(n);
    for (const way of ["Earlier tabs", "More tabs"]) {
      for (let n = 0; n < 8; n++) {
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
    const names = [];
    for (let n = 0; n < 8; n++) {
      const back = inPanel(await tree()).find((c) => c.role === "push button" && c.name === "Earlier tabs" && shown(c) && c.states?.sensitive !== false);
      if (!back) break;
      await press(back);
    }
    for (let n = 0; n < 12; n++) {
      const inside = inPanel(await tree());
      for (const t of inside.filter((c) => c.role === "page tab" && shown(c))) if (!names.includes(t.name)) names.push(t.name);
      const more = inside.find((c) => c.role === "push button" && c.name === "More tabs" && shown(c) && c.states?.sensitive !== false);
      if (!more) break;
      await press(more);
    }
    return names;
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
  /** Shows the current project's orchestrator: its row in the sidebar's Projects section. */
  const toOrchestrator = async (name = currentName) => {
    const row = readSidebar(await tree()).find((r) => r.project === name);
    if (!row) throw new Error(`side B window: no row of project ${name} in the sidebar`);
    await press(row.node);
    await pause(300);
  };
  const panel = async () => {
    await toThreads();
    await pause(300);
    return readPanelB(await tree(), { machines: machinesKnown });
  };

  const driver = {
    ...protocol,
    through: "window",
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
        // Until the session's agent is up the picker says "still loading; try again in a moment": tried again.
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
      await pause(400);
    },
    async compact({ thread } = {}) {
      if (thread !== undefined) await driver.openThread(thread);
      else await toOrchestrator();
      const { node } = await find(named("entry", "Message to the agent"), "the orchestrator's composer", 30_000, outsidePanel);
      await type(node, "/compact");
      await app.send("key enter");
      await pause(500);
      const after = outsidePanel(await tree()).find((n) => n.role === "entry" && n.name === "Message to the agent");
      if (after?.value?.trim()) await app.send("key enter");
    },
    async openThread(name) {
      const open = await inRow(name, named("push button", `Open thread ${name}`), "the open button");
      await press(open);
      await pause(500);
    },
    async write(name, text) {
      // A thread opens as a tab of its own beside the orchestrator's; its composer is the main one then.
      await driver.openThread(name);
      const { node } = await find(named("entry", "Message to the agent"), `${name}'s composer`, 15_000, outsidePanel);
      await type(node, text);
      await app.send("key enter");
      await pause(400);
    },
    async answer(name, choice, { where = "panel", expand = true, question } = {}) {
      if (where !== "panel") {
        await driver.openThread(name);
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
      // As on side A, whose Stop is in the thread (a quiet thread's row has one of its own): opened first, unless quiet.
      const { row } = await rowOf(name);
      if (!/quiet for/.test(row.name)) await driver.openThread(name);
      await press(await inRow(name, named("push button", /^Stop/), "Stop"));
    },
    // As on side A, where Resolve and Reopen are in the thread's own view: the thread is opened (read) first.
    async resolve(name) {
      await driver.openThread(name);
      await press(await inRow(name, named("push button", "Resolve"), "Resolve"));
    },
    async reopen(name) {
      await driver.openThread(name);
      await press(await inRow(name, named("push button", "Reopen"), "Reopen"));
    },
    async search(query) {
      await toThreads();
      const { node } = await find(named("entry", "Search threads"), "the search field", 10_000, inPanel);
      await type(node, query);
      await pause(500);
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
      await pause(300);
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
      await pause(300);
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
      await pause(400);
      return (await allTabs()).length > before;
    },
    async views() {
      // A view that shows a Markdown file is named as the file; the original names it as the document (a row of
      // "Differences on purpose"): the extension alone is left out.
      return (await allTabs()).filter((n) => !/^(Threads|Context|Machines)(,|$)/.test(n)).map((n) => n.replace(/\.(md|html)$/, ""));
    },
    async pickArtifact(name) {
      await viewAction("Pin artifact");
      const { node: pick } = await find((n) => n.role === "push button" && n.name.includes(name), `the artifact ${name}`, 10_000).catch(() => {
        throw notBuilt("picking an artifact for a custom view");
      });
      await press(pick);
    },
    async renameView(name, to) {
      await tab(name);
      await viewAction("Rename");
      const { node } = await find((n) => n.role === "entry", "the view's name", 10_000);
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
      if (!here) throw notBuilt("the session's tab in the sidebar");
      await app.send(`click ${center(here)} right`);
      await pause(600);
      const offered = (await tree()).some((n) => n.name === "Make it a project");
      await app.send("key escape");
      return { refused: !offered, reason: offered ? null : "the session's menu offers no Make it a project" };
    },
    async newChat() {
      throw notBuilt("starting a plain chat and reading it back in the window");
    },
    async adoptChat() {
      throw notBuilt("making a chat a project in the window");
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
    async relist() {
      throw notBuilt("Add to Projects from a session's menu in the window");
    },
    async mainText() {
      throw notBuilt("reading the conversation's words in the window");
    },
    async later(minutes) {
      if (!run.clock) throw notBuilt("a movable clock: the case didn't ask for one");
      const now = Number(readFileSync(clockFile, "utf8")) || 0;
      writeFileSync(clockFile, `${now + minutes * 60}\n`);
      // The panel reads the time about every ten seconds while a thread works.
      await pause(11_000);
    },
    async until(test, what, timeout = 120_000) {
      const start = Date.now();
      for (;;) {
        const now = await panel();
        if (now && test(now)) return now;
        if (Date.now() - start > timeout) throw new Error(`side B window: never ${what}: ${JSON.stringify(now)?.slice(0, 1500)}`);
        await pause(300);
      }
    },
    panel,
    async chat() {
      // The thread lines are the orchestrator's conversation's: it is shown first, from its top. The window is tall
      // enough that a case's conversation fits; lines that don't are read as far as it shows.
      await toOrchestrator();
      const composer = outsidePanel(await tree()).find((n) => n.role === "entry" && n.name === "Message to the agent");
      const x = composer ? composer.box[0] + 40 : 600;
      for (let n = 0; n < 10; n++) await app.send(`scroll ${x} 400 0 1000`);
      await pause(400);
      return readChatB(await tree());
    },
    async screenshot(path) {
      screenshotDisplay(screen.display, path);
    },
    /** The accessibility tree as read now, for a failed case's evidence. */
    debugTree: () => tree(),
    debugDriver: (line) => app.send(line),
    /** Presses the first drawn node named `name` (role optional), for diagnosis. */
    debugPress: async (name, role) => press((await find((n) => n.name === name && (!role || n.role === role), name, 10_000)).node),
    async restart(options) {
      await protocol.restart(options);
    },
    async closeWindow() {
      await app.stop();
    },
    async openWindow() {
      app = await launch();
      await until(app, "id:command-center-entry", "the workspace", 60_000);
      const row = readSidebar(await tree())[0];
      if (row) await press(row.node);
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
    await pause(400);
    const { node } = await find(named(role, label), label, 5_000, inPanel).catch(() => {
      throw notBuilt(`"${label}" on a file's row in the Context tab`);
    });
    await press(node);
    await pause(300);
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
    await pause(400);
  }
  return driver;
}
