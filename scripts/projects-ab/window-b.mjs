// Side B through the window: the real app (debug build with GPUI Kit's
// driver) on a virtual screen of its own. What a person does and sees goes
// through it. The protocol driver underneath keeps only the host's part
// (the server, a restart) and maps a thread's name to the session its element
// ids carry; it never acts or reads for the person. Where the app has no part
// yet, or the driver can't observe it, the method throws "not built: …", so
// the case shows as a gap and never as passed.
import { join } from "node:path";
import { click, findAll, startApp, until, virtualScreen } from "./lib/app-window.mjs";
import { PATHS } from "./lib/env.mjs";
import { screenshotDisplay } from "./lib/xwd-png.mjs";

const notBuilt = (part) => new Error(`not built: ${part}`);
const pause = (ms) => new Promise((done) => setTimeout(done, ms));

/** Every element the driver observes, by role: it has no query for all of them. */
const ROLES = ["button", "tab", "textinput", "multilinetextinput", "listboxoption", "treeitem", "checkbox", "switch", "link"];
const everything = async (app) => (await Promise.all(ROLES.map((role) => findAll(app, `role:${role}`)))).flat();

/**
 * `protocol` is side B's protocol driver for the same server; answers a driver
 * whose person's actions and reads go through the window.
 */
export async function throughWindow(protocol, { run, env, projects, threadOf, setCurrent }) {
  const display = 200 + ((run.port - PATHS.firstPort) % 500);
  const screen = await virtualScreen(display);
  const app = await startApp(env, {
    display: screen.display,
    dataDir: join(run.dir, "app"),
    socket: join(run.dir, "driver.sock"),
    folder: env.HOME ? join(env.HOME, "sample") : undefined,
  });
  // A first run: the welcome is skipped as a person would, and the intro plays out.
  await until(app, "id:welcome-skip", "the welcome", 60_000).then(() => click(app, "id:welcome-skip")).catch(() => {});
  await until(app, "id:command-center-entry", "the workspace", 60_000);

  const type = async (selector, text) => {
    await click(app, selector);
    await app.send("key ctrl-a");
    await app.send(`type ${text.replaceAll("\n", " ")}`);
  };
  /** A thread's element, by the session its id carries. */
  const threadButton = async (name, part) => {
    const { session } = await threadOf(name);
    const found = await until(app, `id:project-thread-${session}-${part}`, `${part} of ${name}`, 30_000).catch(() => []);
    if (found.length === 0) throw notBuilt(`the ${part} button of a thread that can take it (project-thread-…-${part})`);
    await click(app, `id:project-thread-${session}-${part}`);
  };

  return {
    ...protocol,
    through: "window",
    async createProject(name) {
      // The sidebar's + (projects-new) has an id but no role the driver observes: it is pressed where it is drawn,
      // just under the Command center's entry, at its right edge (which is the sidebar's).
      const [entry] = await until(app, "id:command-center-entry", "the Command center's entry");
      const right = entry.bounds.x + entry.bounds.width + 1;
      // The first run's intro takes presses away for a while: pressed again until the sheet opens.
      let opened = false;
      for (let n = 0; n < 20 && !opened; n++) {
        await click(app, `${Math.round(right - 18)} ${Math.round(entry.bounds.y + entry.bounds.height + 25)}`);
        opened = (await until(app, 'label:"Project name"', "the new project sheet", 1500).catch(() => [])).length > 0;
      }
      if (!opened) throw notBuilt("an observable + in the Projects section (projects-new has no role)");
      await type('label:"Project name"', name);
      await click(app, "id:new-project-create");
      const start = Date.now();
      for (;;) {
        const listed = await protocol.projects();
        if (listed.includes(name)) break;
        if (Date.now() - start > 30_000) throw new Error(`side B window: project ${name} never made`);
        await pause(200);
      }
      // The harness's own map of names to ids (for element ids and the trace), not the person's view.
      const made = (await protocol.projectsWithIds()).find((p) => p.name === name);
      projects.set(name, { id: made.id, session: made.session });
      setCurrent(name);
      await until(app, 'label:"Message to the agent"', "the project's conversation");
      return { name };
    },
    async tell(text) {
      await type('label:"Message to the agent"', text);
      await app.send("key enter");
    },
    async stop(name) {
      await threadButton(name, "stop");
    },
    async resolve(name) {
      await threadButton(name, "resolve");
    },
    async reopen() {
      throw notBuilt("Reopen of a resolved thread in the window (project-thread-…-reopen not observable)");
    },
    async panel() {
      // The rows, their groups, names and lines are drawn without a role or label the driver can read.
      const seen = await everything(app);
      if (!seen.some((e) => /^project-group-/.test(e.id ?? ""))) throw notBuilt("the Threads panel as the driver reads it (project-group-* and project-thread-* have no role or label)");
      throw notBuilt("reading the Threads panel through the window");
    },
    async until() {
      return this.panel();
    },
    async chat() {
      throw notBuilt("the thread lines of the conversation as the driver reads them (project-line-* have no role or label)");
    },
    async search() {
      throw notBuilt("reading search results in the window");
    },
    async write() {
      throw notBuilt("opening a thread from its row in the window (project-thread-* has no role)");
    },
    async openThread() {
      throw notBuilt("opening a thread from its row in the window (project-thread-* has no role)");
    },
    async answer() {
      throw notBuilt("answering a thread's question in the window's panel");
    },
    async decline() {
      throw notBuilt("declining a thread's question in the window's panel");
    },
    async setInstructions() {
      throw notBuilt("the Context tab in the window");
    },
    async setMemory() {
      throw notBuilt("the Context tab in the window");
    },
    async addMemoryLine() {
      throw notBuilt("the Context tab in the window");
    },
    async context() {
      throw notBuilt("the Context tab in the window");
    },
    async pin() {
      throw notBuilt("pinning in the Context tab in the window");
    },
    async removeFile() {
      throw notBuilt("removing a file in the Context tab in the window");
    },
    async machines() {
      throw notBuilt("the Machines tab in the window");
    },
    async setFollow() {
      throw notBuilt("the project's settings in the window");
    },
    async addView() {
      throw notBuilt("custom views in the window");
    },
    async views() {
      throw notBuilt("custom views in the window");
    },
    async card() {
      throw notBuilt("a thread's card in the window");
    },
    async starters() {
      const seen = await everything(app);
      const starters = seen.filter((e) => /^project-start-/.test(e.id ?? "")).map((e) => e.label);
      if (starters.length === 0) throw notBuilt("the ways to begin as the driver reads them (project-start-* have no role)");
      return starters;
    },
    async screenshot(path) {
      screenshotDisplay(screen.display, path);
    },
    async restart(options) {
      await protocol.restart(options);
    },
    async close() {
      await app.stop();
      screen.stop();
      await protocol.close();
    },
  };
}
