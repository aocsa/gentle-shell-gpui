// Side B: ours, gentle-shell-server with the real `gentle-shell` as agent.
//
// Two layers. The host layer (here) runs the server, the scripted model and
// the stand-ins, and reads what the agents received. The person's actions go
// through the window layer when the app has the part (`window-b.mjs`, `AB_B_WINDOW=1`),
// else through the protocol client, which only stands in for a first look:
// every result it gives is marked `through: "protocol"` and is not compared.
import { join } from "node:path";
import { DRIVER } from "./driver.mjs";
import { connect, prepareB, reap, serverLogB, startServerB } from "./lib/gss.mjs";
import { adapterB, entriesOfMessageB, lookupB, TOOL_NAMES_B } from "./lib/host-b.mjs";
import { markOf } from "./lib/host-a.mjs";
import { panelOfView, questionsOf } from "./lib/view-b.mjs";

export const NOT_BUILT = (part) => new Error(`not built: ${part}`);

export const adapter = adapterB;
export const entriesOfMessage = entriesOfMessageB;
export const TOOL_NAMES = TOOL_NAMES_B;
/** Our worktree root, `WORKTREES_FOLDER` in crates/core/src/projects/mod.rs. */
export const worktreeRoot = (home) => `${home}/.gentle-shell-projects`;
export const marksOf = (records) => [...new Set(records.map((record) => markOf(record.body)).filter(Boolean))];
/** What the conversation files say of each message, for `entriesOfMessage`. */
export const traceContext = ({ home }) => lookupB(home);

/** Opens side B for one case; `run` as side A's. */
export async function open(run) {
  // Through the window (AB_B_WINDOW=1): the app keeps its server in its own data folder, and the harness runs it there.
  const windowed = process.env.AB_B_WINDOW === "1";
  const extraEnv = windowed ? { ...run.extraEnv, GENTLE_SHELL_SERVER_DIR: join(run.dir, "app", "server") } : run.extraEnv;
  const { env, state } = prepareB(run.dir, { modelUrl: run.model.url, bin: run.bin, extraEnv });
  const log = join(run.out, "server-b.log");
  let server = await startServerB(env, { log });
  let client = await connect(env);
  /** Projects by name: { id, session }; the current one. */
  const projects = new Map();
  let current;
  const attached = new Set();
  const attach = async (session) => {
    if (attached.has(session)) return;
    const snapshot = client.next((m) => m.type === "snapshot" && m.session === session, 60_000, "a snapshot");
    client.send({ type: "attach", session });
    await snapshot;
    attached.add(session);
  };
  const projectOf = (name) => {
    const one = projects.get(name ?? current);
    if (one === undefined) throw new Error(`side B: no project ${name ?? current}`);
    return one;
  };
  const view = async (name) => (await client.ask({ type: "project_get", project: projectOf(name).id })).project;
  const threadOf = async (name) => {
    for (let n = 0; n < 100; n++) {
      const found = (await view()).threads.find((thread) => thread.name === name);
      if (found) return found;
      await new Promise((done) => setTimeout(done, 200));
    }
    throw new Error(`side B: no thread ${name}`);
  };
  const prompt = async (session, text) => {
    await attach(session);
    const answer = await client.command(session, { type: "prompt", message: text, streamingBehavior: "followUp" }, 60_000);
    if (answer.record?.success === false) throw new Error(`side B: the prompt was refused: ${answer.record.error}`);
  };
  /**
   * The permission mode a person picks in the session's mode picker, sent as the app sends it (desktop RPC
   * `set_permission_mode`, persisted as the default, as the picker does). Pi Roam's agents ask nobody before a
   * command; ours would ask before `git push`. Answers what the agent said.
   */
  const setMode = async (session, mode = "super-yolo") => {
    await attach(session);
    const requestId = `ab-mode-${session}`;
    const payload = JSON.stringify({ schema: "gentle-shell.desktop-rpc/v1", requestId, method: "set_permission_mode", params: { mode, persist: process.env.AB_B_PERSIST !== "0" } });
    const reply = client.next((m) => JSON.stringify(m).includes(requestId) && m.type !== "desktop", 30_000, "the mode's answer");
    client.send({ type: "desktop", session, id: requestId, payload });
    return reply;
  };
  const edit = (edit) => client.ask({ type: "project_edit", project: projectOf().id, edit });
  const thread = async (name, act) => client.ask({ type: "project_thread", project: projectOf().id, thread: (await threadOf(name)).session, do: act });
  const panel = async () => panelOfView(await view(), current);

  const modes = [];
  /** Other machines by name: { id, folder }. */
  const machines = new Map();
  const driver = {
    side: "b",
    /** What the mode picker's requests were answered (for the report). */
    modes,
    through: "protocol",
    log: () => serverLogB(state),
    async createProject(name, { folder } = {}) {
      const made = await client.ask({ type: "project_create", name, ...(folder ? { folder } : {}) }, 60_000);
      projects.set(name, { id: made.project, session: made.session });
      current = name;
      await attach(made.session);
      if (process.env.AB_B_MODE !== "normal") modes.push(await setMode(made.session));
      return { name };
    },
    async use(name) {
      projectOf(name);
      current = name;
    },
    async starters() {
      throw NOT_BUILT("the ways to begin an empty project (window)");
    },
    async makeProjectAgain() {
      try {
        await client.ask({ type: "project_adopt", session: projectOf().session });
        return { refused: false, offered: true, reason: null };
      } catch (error) {
        return { refused: true, offered: true, reason: error.message.replace(/^side B refused project_adopt: /, "") };
      }
    },
    tell: (text, { project } = {}) => prompt(projectOf(project).session, text),
    async compact({ thread: name } = {}) {
      const session = name === undefined ? projectOf().session : (await threadOf(name)).session;
      await attach(session);
      await client.command(session, { type: "compact" }, 120_000);
    },
    write: async (name, text) => prompt((await threadOf(name)).session, text),
    async openThread(name) {
      await attach((await threadOf(name)).session);
    },
    async answer(name, choice, { question } = {}) {
      const one = await threadOf(name);
      const asked = questionsOf(one).find((q) => question === undefined || q.text.includes(question));
      if (!asked) throw new Error(`side B: ${name} asks nothing`);
      await client.ask({ type: "project_answer", project: projectOf().id, thread: one.session, dialog: asked.dialog, value: choice });
    },
    async decline(name) {
      const one = await threadOf(name);
      const [asked] = questionsOf(one);
      if (!asked) throw new Error(`side B: ${name} asks nothing`);
      await client.ask({ type: "project_answer", project: projectOf().id, thread: one.session, dialog: asked.dialog, cancelled: true });
    },
    async askedToReadFirst() {
      throw NOT_BUILT("a long question cut until shown whole (window)");
    },
    async moreQuestions() {
      throw NOT_BUILT("more questions on request (window)");
    },
    stop: (name) => thread(name, "stop"),
    resolve: (name) => thread(name, "resolve"),
    reopen: (name) => thread(name, "reopen"),
    async search(query) {
      const now = await panel();
      const words = query.toLowerCase();
      return {
        ...now,
        groups: now.groups.map((g) => ({ ...g, threads: g.threads.filter((t) => `${t.name} ${t.line}`.toLowerCase().includes(words)) })),
      };
    },
    // What the person's field takes: side A's stops at 4,000 (UTF-16 units, as a browser's maxlength counts).
    setInstructions: (text) => edit({ do: "instructions", text: text.slice(0, 4000) }),
    async setMemory(text) {
      await edit({ do: "memory", memory: text, was: (await view()).record.memory });
    },
    async addMemoryLine(line) {
      const was = (await view()).record.memory;
      await edit({ do: "memory", memory: `${was}${was === "" ? "" : "\n"}${line}`, was });
    },
    async context() {
      const { record } = await view();
      const name = (item) => (item.path ?? item.file?.path ?? item.artifact?.name ?? JSON.stringify(item)).split("/").at(-1);
      return {
        instructions: record.instructions,
        memory: record.memory,
        pinned: record.pins.map((pin) => ({ kind: pin.kind ?? "file", name: name(pin) })),
        files: record.files.map((file) => ({ kind: "file", name: name(file) })),
      };
    },
    async pin(name, pinned = true) {
      const { record } = await view();
      const file = record.files.find((f) => (f.path ?? "").endsWith(`/${name}`)) ?? record.pins.map((p) => p.file ?? p).find((f) => (f.path ?? "").endsWith(`/${name}`));
      if (!file) throw new Error(`side B: no file ${name}`);
      await edit({ do: "pin", pin: { kind: "file", file }, pinned });
    },
    async removeFile(name) {
      const file = (await view()).record.files.find((f) => (f.path ?? "").endsWith(`/${name}`));
      if (!file) throw new Error(`side B: no file ${name}`);
      await edit({ do: "remove_file", file });
    },
    async machines() {
      const now = await view();
      // No places means only the project's own machine, ticked and the last: as the Machines tab shows it.
      if (now.places.length === 0) return [{ name: "This machine", ticked: true, locked: true, note: null }];
      return now.places.map((place) => ({ name: place.name, ticked: true, locked: now.places.length === 1, note: null }));
    },
    /** Another machine as the app knows it: its SSH address. The Machines tab ticks it (`tick`). */
    async addMachine(machine) {
      machines.set(machine.name, machine);
    },
    async tick(name, on = true) {
      const now = await view();
      const own = now.places.find((place) => place.machine === "local");
      // The project's own machine: "This device" on side A, its place here.
      const machine = machines.get(name) ?? (name === "This device" || name === own?.name ? { id: "local", folder: own?.folder ?? now.folder } : undefined);
      if (machine === undefined) throw NOT_BUILT(`ticking ${name}, a machine the protocol layer wasn't given`);
      const place = on ? { machine: machine.id, name, folder: machine.folder, vms: false } : null;
      try {
        await edit({ do: "place", machine: machine.id, place });
      } catch (error) {
        // The last tick can't go: the engine refuses it, as the original's box can't be unticked.
        if (!on) return false;
        throw error;
      }
      return true;
    },
    setFollow: (on) => edit({ do: "reacts", on }),
    async addView() {
      const before = (await view()).views.length;
      try {
        await edit({ do: "add_view" });
      } catch {
        return false;
      }
      return (await view()).views.length > before;
    },
    async views() {
      return (await view()).views.map((v) => v.name);
    },
    async pickArtifact() {
      throw NOT_BUILT("picking an artifact for a custom view");
    },
    async renameView(name, to) {
      const found = (await view()).views.find((v) => v.name === name);
      await edit({ do: "view", view: found.id, name: to });
    },
    async removeView(name) {
      const found = (await view()).views.find((v) => v.name === name);
      await edit({ do: "remove_view", view: found.id });
    },
    async newChat() {
      throw NOT_BUILT("a plain chat to adopt (window)");
    },
    async adoptChat() {
      throw NOT_BUILT("adopting a chat (window)");
    },
    async setModel() {
      throw NOT_BUILT("picking a model (window)");
    },
    async threadChat() {
      throw NOT_BUILT("a thread's conversation (window)");
    },
    async renameChat() {
      throw NOT_BUILT("renaming a chat (window)");
    },
    /** The listed projects with their ids: for the window layer's own bookkeeping. */
    async projectsWithIds() {
      return (await client.ask({ type: "project_list" })).projects;
    },
    async projects() {
      const listed = await client.ask({ type: "project_list" });
      return listed.projects.toSorted((a, b) => b.lastActivity - a.lastActivity).map((p) => p.name);
    },
    async unlist() {
      throw NOT_BUILT("taking a project off the list (window)");
    },
    async relist() {
      throw NOT_BUILT("putting a project back on the list (window)");
    },
    async mainText() {
      throw NOT_BUILT("the conversation as the window shows it");
    },
    async later() {
      throw NOT_BUILT("a clock the case can move on side B");
    },
    async card(name) {
      const one = await threadOf(name);
      const steps = one.steps?.steps ?? [];
      const done = one.steps?.done ?? 0;
      return { text: one.line ?? "", steps: steps.map((text, at) => ({ text, stand: at < done ? "done" : at === done ? "now" : "next" })) };
    },
    async until(test, what, timeout = 120_000) {
      const start = Date.now();
      for (;;) {
        const now = await panel();
        if (test(now)) return now;
        if (Date.now() - start > timeout) throw new Error(`side B: never ${what}: ${JSON.stringify(now)}`);
        await new Promise((done) => setTimeout(done, 200));
      }
    },
    panel,
    /** The thread lines the window would draw, read from the orchestrator's conversation (first look only). */
    async chat() {
      const records = run.model.requests().filter((r) => r.conv === "main");
      const last = records.at(-1);
      if (last === undefined) return [];
      const lookup = lookupB(env.HOME);
      const lines = [];
      for (const message of last.body.messages) {
        if (message.role === "assistant") {
          const names = (message.tool_calls ?? [])
            .map((c) => [c.function.name, JSON.parse(c.function.arguments || "{}")])
            .filter(([tool]) => tool === "project_start_thread" || tool === "project_message_thread")
            .map(([tool, args]) => (tool === "project_start_thread" ? args.name : args.to));
          if (names.length === 1) lines.push({ kind: "handed", names });
          else if (names.length > 1) lines.push({ kind: "handed", count: names.length, first: names[0] });
        }
        if (message.role === "user") {
          const text = (Array.isArray(message.content) ? message.content.map((p) => p.text ?? "").join("") : message.content) ?? "";
          const delivery = lookup.deliveries.get(text);
          if (delivery?.kind === "report") lines.push({ kind: "report", names: [delivery.from], outcome: delivery.outcome ?? "answered" });
        }
      }
      return lines;
    },
    async screenshot() {
      // No window in the protocol layer.
    },
    async restart({ kill = false } = {}) {
      client.close();
      await server.stop(kill ? "SIGKILL" : "SIGTERM");
      server = await startServerB(env, { log });
      client = await connect(env);
      attached.clear();
      if (current !== undefined) await attach(projectOf().session);
    },
    async closeWindow() {
      throw NOT_BUILT("closing the window (window)");
    },
    async openWindow() {
      throw NOT_BUILT("opening the window (window)");
    },
    async close() {
      client.close();
      await server.stop();
      reap(state);
    },
  };
  for (const name of Object.keys(DRIVER)) if (!(name in driver)) throw new Error(`side B lacks ${name}`);
  if (!windowed) return driver;
  const { throughWindow } = await import("./window-b.mjs");
  return throughWindow(driver, { run, env, state, view, threadOf, projects, current: () => current, setCurrent: (name) => (current = name) });
}
