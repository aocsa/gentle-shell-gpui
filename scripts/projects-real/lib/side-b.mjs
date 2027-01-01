// Side B: our app in a real window (on a virtual screen of the run's own), with
// the server the app starts for itself in its own data folder.
//
// Real runs give the app and its server the person's own HOME, so their
// programs load the person's Gentle Shell sign-in as any program of theirs
// does; this code never opens anything under ~/.gentle-shell, ~/.pi or an
// auth.json. The app's data folder (GENTLE_SHELL_GPUI_DATA_DIR) is the run's,
// so it has a server of its own and never meets the person's app or server.
// Scripted runs give both an isolated HOME with the scripted model.
//
// The person's acts go through the window (the new project, the message); the
// choice of model, thinking level and permission mode goes through the same
// requests the app's pickers send, on the app's own server; what the runner
// reads (who works, questions, reports, usage) comes from that server too.
import { execFile, spawn } from "node:child_process";
import { existsSync, mkdirSync, readdirSync, readFileSync, statSync, writeFileSync } from "node:fs";
import { createConnection } from "node:net";
import { dirname, join } from "node:path";
import { createInterface } from "node:readline";
import { fileURLToPath } from "node:url";
import { promisify } from "node:util";
import { receivedOf } from "./choices.mjs";
import { below, panelNode, treeOf } from "./window-read.mjs";
import { screenshotDisplay } from "./xwd-png.mjs";

const run_ = promisify(execFile);
const TREE = fileURLToPath(new URL("./atspi-tree.py", import.meta.url));
const CLIP = fileURLToPath(new URL("./clip.py", import.meta.url));
const XVFB = "/usr/bin/Xvfb";
export const WIDTH = 1280;
export const HEIGHT = 820;
const pause = (ms) => new Promise((done) => setTimeout(done, ms));
const shown = (node) => node?.box && node.box[2] > 0 && node.box[3] > 0;
const center = (node) => `${Math.round(node.box[0] + node.box[2] / 2)} ${Math.round(node.box[1] + node.box[3] / 2)}`;

/** Variables of the agent harness that runs this script: never handed to the person's programs. */
const NOT_THEIRS = /^(PI_|GENTLE_|CLAUDE|CODEX|OPENCODE|DISPLAY$|WAYLAND_|DBUS_|GPUI_|AB_|REAL_|XDG_RUNTIME_DIR$|TMUX|NODE_OPTIONS$|NODE_COMPILE_CACHE$)/;

/** The environment of the person's programs: theirs, without what the agent that runs this added. */
export function personEnv(extra = {}) {
  const out = {};
  for (const [name, value] of Object.entries(process.env)) if (!NOT_THEIRS.test(name)) out[name] = value;
  return { ...out, ...extra };
}

/** The newest build of ours: the target-* folder whose BUILT_FROM note is newest. */
export function newestBuild(root = "/tmp/roam/ab") {
  // A build named by hand (REAL_B_BUILD=/tmp/roam/ab/target-<commit>) wins: a folder's BUILT_FROM note can be stale.
  if (process.env.REAL_B_BUILD) {
    const dir = process.env.REAL_B_BUILD;
    const app = ["debug", "release"].map((kind) => join(dir, kind, "gentle-shell-gpui")).find(existsSync);
    if (!app || !existsSync(join(dirname(app), "gentle-shell-server"))) throw new Error(`${dir} has no app and server side by side`);
    const note = existsSync(join(dir, "BUILT_FROM")) ? readFileSync(join(dir, "BUILT_FROM"), "utf8").trim() : "no note";
    return { dir, app, note: `${dir} (binaries of ${new Date(statSync(app).mtimeMs).toISOString()}; its note says: ${note})`, at: statSync(app).mtimeMs };
  }
  const builds = readdirSync(root)
    .filter((name) => name.startsWith("target-") && existsSync(join(root, name, "BUILT_FROM")))
    .map((name) => {
      const dir = join(root, name);
      const app = ["debug", "release"].map((kind) => join(dir, kind, "gentle-shell-gpui")).find(existsSync);
      return { dir, app, note: readFileSync(join(dir, "BUILT_FROM"), "utf8").trim(), at: statSync(join(dir, "BUILT_FROM")).mtimeMs };
    })
    .toSorted((a, b) => b.at - a.at);
  if (builds.length === 0) throw new Error(`no build of ours under ${root}/target-*`);
  // The newest one, or none: an older build is never taken in its place.
  const [newest] = builds;
  if (!newest.app || !existsSync(join(dirname(newest.app), "gentle-shell-server"))) {
    throw new Error(`${newest.dir} (${newest.note}) has no app and server side by side yet`);
  }
  return newest;
}

/** A virtual screen of the run's own. */
async function virtualScreen(display) {
  if (existsSync(`/tmp/.X${display}-lock`) || existsSync(`/tmp/.X11-unix/X${display}`)) throw new Error(`the virtual display :${display} is taken`);
  const child = spawn(XVFB, [`:${display}`, "-screen", "0", `${WIDTH}x${HEIGHT}x24`, "-nolisten", "tcp"], { stdio: "ignore", detached: true });
  const socket = `/tmp/.X11-unix/X${display}`;
  for (let n = 0; n < 100 && !existsSync(socket); n++) await pause(100);
  if (!existsSync(socket)) throw new Error(`Xvfb :${display} did not start`);
  return { display: `:${display}`, stop: () => child.kill() };
}

/** A private D-Bus with the accessibility bus on it, for the run's app alone. */
async function accessibilityBus(dir, display, env) {
  const address = `unix:path=${join(dir, "bus")}`;
  const bus = spawn("dbus-daemon", ["--session", `--address=${address}`, "--nofork", "--nopidfile"], { stdio: "ignore" });
  for (let n = 0; n < 50 && !existsSync(join(dir, "bus")); n++) await pause(100);
  const vars = { ...env, DISPLAY: display, DBUS_SESSION_BUS_ADDRESS: address, NO_AT_BRIDGE: "0" };
  const launcher = spawn("/usr/libexec/at-spi-bus-launcher", ["--launch-immediately", "--a11y=1"], { env: vars, stdio: "ignore" });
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

/** Starts the app with GPUI Kit's driver on `socket`; answers `send(line)` → reply. */
async function startApp(app, env, { display, socket, folder, log }) {
  mkdirSync(dirname(socket), { recursive: true });
  const child = spawn(app, [folder], {
    env: { ...env, DISPLAY: display, GPUI_KIT_DRIVER: `socket:${socket}`, GPUI_KIT_DRIVER_SIZE: `${WIDTH}x${HEIGHT}`, LIBGL_ALWAYS_SOFTWARE: "1" },
    stdio: ["ignore", "pipe", "pipe"],
    detached: true,
  });
  const keep = (part) => writeFileSync(log, part, { flag: "a" });
  child.stdout.on("data", keep);
  child.stderr.on("data", keep);
  for (let n = 0; n < 600 && !existsSync(socket); n++) {
    if (child.exitCode !== null) throw new Error(`the app exited (${child.exitCode}); see ${log}`);
    await pause(100);
  }
  if (!existsSync(socket)) {
    try {
      process.kill(-child.pid, "SIGKILL");
    } catch {
      // gone
    }
    throw new Error(`the app's driver never listened (is it built with --features driver?); see ${log}`);
  }
  const connection = createConnection(socket);
  await new Promise((done, fail) => connection.once("connect", done).once("error", fail));
  const waiting = [];
  createInterface({ input: connection }).on("line", (line) => {
    let reply;
    try {
      reply = JSON.parse(line);
    } catch {
      reply = { ok: false, error: line };
    }
    waiting.shift()?.(reply);
  });
  let queue = Promise.resolve();
  const send = (line) => {
    const turn = queue.then(() => new Promise((done) => (waiting.push(done), connection.write(`${line}\n`))));
    queue = turn.catch(() => {});
    return turn;
  };
  return {
    send,
    pid: child.pid,
    stop: async () => {
      connection.destroy();
      try {
        process.kill(-child.pid, "SIGTERM");
      } catch {
        child.kill();
      }
      await pause(1000);
      try {
        process.kill(-child.pid, "SIGKILL");
      } catch {
        // gone
      }
    },
  };
}

/** A client on the app's server socket: JSON lines, as the app speaks them (docs/projects.md). */
async function connect(serverDir) {
  const path = join(serverDir, "server.sock");
  const socket = createConnection(path);
  await new Promise((done, fail) => socket.once("connect", done).once("error", fail));
  const listeners = new Set();
  createInterface({ input: socket }).on("line", (line) => {
    let message;
    try {
      message = JSON.parse(line);
    } catch {
      return;
    }
    for (const listener of [...listeners]) listener(message);
  });
  let n = 0;
  const client = {
    send: (message) => socket.write(`${JSON.stringify(message)}\n`),
    next: (test, ms = 30_000, what = "a message") =>
      new Promise((done, fail) => {
        const listener = (message) => {
          if (!test(message)) return;
          listeners.delete(listener);
          clearTimeout(timer);
          done(message);
        };
        const timer = setTimeout(() => (listeners.delete(listener), fail(new Error(`side B: no ${what} within ${ms} ms`))), ms);
        listeners.add(listener);
      }),
    ask: async (message, ms = 30_000) => {
      const id = `real-${++n}`;
      const reply = client.next((m) => m.id === id && m.type !== "response" && m.type !== "sessions", ms, `answer to ${message.type}`);
      client.send({ ...message, id });
      const answer = await reply;
      if (answer.type === "error") throw new Error(`side B refused ${message.type}: ${answer.message}`);
      return answer;
    },
    command: async (session, command, ms = 30_000) => {
      const id = `real-${++n}`;
      const reply = client.next((m) => m.type === "response" && m.id === id, ms, `response to ${command.type}`);
      client.send({ type: "request", session, id, command });
      return reply;
    },
    close: () => socket.destroy(),
  };
  client.send({ type: "hello", version: 1 });
  const hello = await client.next((m) => m.type === "hello" || m.type === "refused", 30_000, "hello");
  if (hello.type !== "hello") throw new Error(`side B refused the client: ${hello.reason}`);
  return client;
}

/** Ends every process of the server whose state folder is `serverDir`: it, and the agents it started. */
export function reap(serverDir) {
  const ended = [];
  for (const pid of readdirSync("/proc").filter((name) => /^\d+$/.test(name))) {
    let environ;
    try {
      environ = readFileSync(`/proc/${pid}/environ`, "latin1");
    } catch {
      continue;
    }
    if (!environ.split("\0").includes(`GENTLE_SHELL_SERVER_DIR=${serverDir}`) || Number(pid) === process.pid) continue;
    try {
      process.kill(Number(pid), "SIGKILL");
      ended.push(Number(pid));
    } catch {
      // gone
    }
  }
  return ended;
}

const partsText = (content) =>
  typeof content === "string" ? content : Array.isArray(content) ? content.map((p) => (typeof p === "string" ? p : (p?.text ?? ""))).join("") : "";

/**
 * Opens side B. `run` = { dir, out, folder, env, app, display }: `env` is the person's programs' environment
 * (real HOME, or the dry run's isolated one). Answers the driver the runner uses.
 */
export async function openB(run) {
  const data = join(run.dir, "app");
  mkdirSync(data, { recursive: true });
  // Two choices a person can make in Configuration › Theme, so the window redraws only when something changes.
  writeFileSync(join(data, "settings.json"), `${JSON.stringify({ backdropMotion: "still", animateWhileWorking: false }, null, 2)}\n`);
  const serverDir = join(data, "server");
  // What is started here is ended here when the opening fails half way: the screen, the bus, the app and its server.
  const started = [];
  const undo = async () => {
    for (const stop of started.reverse()) await Promise.resolve(stop()).catch(() => {});
    reap(serverDir);
  };
  let screen;
  let a11y;
  let app;
  let client;
  try {
    screen = await virtualScreen(run.display);
    started.push(() => screen.stop());
    a11y = await accessibilityBus(run.dir, screen.display, run.env);
    started.push(() => a11y.stop());
    const appEnv = { ...run.env, DBUS_SESSION_BUS_ADDRESS: a11y.address, GENTLE_SHELL_GPUI_DATA_DIR: data };
    app = await startApp(run.app, appEnv, { display: screen.display, socket: join(run.dir, "driver.sock"), folder: run.folder, log: join(run.out, "app.log") });
    started.push(() => app.stop());
  } catch (error) {
    await undo();
    throw error;
  }

  const tree = async () => {
    const { stdout } = await run_("python3", ["-W", "ignore", TREE, "gentle-shell-gpui"], { env: a11y.vars, maxBuffer: 64 * 1024 * 1024, timeout: 60_000 });
    return treeOf(stdout.trim().split("\n").filter(Boolean).map((line) => JSON.parse(line)));
  };
  const settle = async () => {
    const reply = await app.send("frame 2");
    if (!reply.ok) await pause(200);
  };
  const find = async (test, what, ms = 30_000) => {
    const start = Date.now();
    for (;;) {
      const found = (await tree()).find((n) => shown(n) && test(n));
      if (found) return found;
      if (Date.now() - start > ms) throw new Error(`side B window: never found ${what}`);
      await pause(300);
    }
  };
  const press = async (node) => {
    const reply = await app.send(`click ${center(node)}`);
    if (!reply.ok) throw new Error(`side B window: pressing "${node.name}": ${reply.error}`);
    await settle();
  };
  const named = (role, name) => (n) => n.role === role && (typeof name === "string" ? n.name === name : name.test(n.name));
  /** Pastes `text` into the field in focus, from the clipboard of the run's own display. */
  const paste = async (text) => {
    const holder = spawn("python3", ["-W", "ignore", CLIP], { env: { ...a11y.vars, GDK_BACKEND: "x11" }, stdio: ["pipe", "pipe", "pipe"] });
    try {
      await new Promise((done, fail) => {
        const timer = setTimeout(() => fail(new Error("side B window: the clipboard never took the text")), 15_000);
        holder.stdout.on("data", (part) => String(part).includes("ready") && (clearTimeout(timer), done()));
        holder.on("exit", (code) => (clearTimeout(timer), fail(new Error(`side B window: the clipboard holder ended (${code})`))));
        holder.stdin.end(text);
      });
      await app.send("key ctrl-v");
      await pause(800);
      await settle();
    } finally {
      holder.kill();
    }
  };

  // The welcome of a first run is skipped, as a person skips it; then the workspace.
  for (let n = 0; n < 300; n++) {
    const found = await app.send("find id:welcome-skip");
    if (found.ok && (found.elements ?? []).length > 0) {
      await app.send("click id:welcome-skip");
      break;
    }
    const ready = await app.send("find id:command-center-entry");
    if (ready.ok && (ready.elements ?? []).length > 0) break;
    await pause(200);
  }
  for (let n = 0; n < 300; n++) {
    const ready = await app.send("find id:command-center-entry");
    if (ready.ok && (ready.elements ?? []).length > 0) break;
    await pause(200);
  }
  for (let n = 0; n < 300 && !existsSync(join(serverDir, "server.sock")); n++) await pause(200);
  try {
    client = await connect(serverDir);
  } catch (error) {
    await undo();
    throw error;
  }

  let project;
  const attached = new Set();
  const attach = async (session) => {
    if (attached.has(session)) return;
    const snapshot = client.next((m) => m.type === "snapshot" && m.session === session, 60_000, "a snapshot");
    client.send({ type: "attach", session });
    await snapshot;
    attached.add(session);
  };
  const rpc = async (session, command, ms) => {
    await attach(session);
    const answer = await client.command(session, command, ms);
    return answer.record ?? answer;
  };
  const view = async () => (await client.ask({ type: "project_get", project: project.id })).project;
  const questionsOf = (thread) => thread.questions ?? (thread.question ? [thread.question] : []);

  const driver = {
    side: "b",
    host: `our app (${run.app})`,
    serverDir,
    /** Makes the project as a person does: New project in the sidebar, its name, Create; on the folder the app opened. */
    async createProject(name) {
      const button = await find(named("push button", "New project"), "the sidebar's New project", 60_000);
      let opened = false;
      for (let n = 0; n < 30 && !opened; n++) {
        await press(button);
        const field = await app.send('find label:"Project name"');
        opened = field.ok && (field.elements ?? []).length > 0;
        if (!opened) await pause(1000);
      }
      if (!opened) throw new Error("side B window: the new project sheet never opened");
      await app.send('click label:"Project name"');
      await app.send(`type ${name}`);
      await app.send("click id:new-project-create");
      await find((n) => n.role === "push button" && (n.name === name || n.name === `${name} · Needs you`), `the row of project ${name}`);
      const listed = await client.ask({ type: "project_list" });
      const made = listed.projects.find((p) => p.name === name);
      if (!made) throw new Error(`side B: the server lists no project ${name}`);
      project = { id: made.id, session: made.session, name };
      await find(named("entry", "Message to the agent"), "the project's conversation", 60_000);
      // Until the session's agent is up: the model button stops waiting for it.
      for (let n = 0; n < 120; n++) {
        const state = await rpc(project.session, { type: "get_state" }, 30_000).catch(() => null);
        if (state?.success !== false && state?.data) break;
        await pause(500);
      }
    },
    /**
     * The model and thinking level of the orchestrator's session, by the requests the app's pickers send
     * (`set_model`, `set_thinking_level`). Over RPC neither is kept as the person's default (Pi persists them only when
     * asked to, and its RPC never asks). Answers what the session had before and after.
     */
    async chooseModel(model, thinking) {
      const before = (await rpc(project.session, { type: "get_state" })).data ?? {};
      const [provider, ...rest] = model.split("/");
      const set = await rpc(project.session, { type: "set_model", provider, modelId: rest.join("/") });
      if (set.success === false) throw new Error(`side B: the model ${model} was refused: ${set.error}`);
      if (thinking) {
        const level = await rpc(project.session, { type: "set_thinking_level", level: thinking });
        if (level.success === false) throw new Error(`side B: thinking ${thinking} was refused: ${level.error}`);
      }
      const after = (await rpc(project.session, { type: "get_state" })).data ?? {};
      const pick = (s) => ({ model: s.model ? `${s.model.provider}/${s.model.id}` : null, thinking: s.thinkingLevel ?? null });
      return { before: pick(before), after: pick(after) };
    },
    /**
     * The permission mode that runs commands without asking, as the mode picker sends it (desktop RPC
     * `set_permission_mode`), for this session only: not kept as the person's default. Threads start in the mode
     * their orchestrator has.
     */
    async allowCommands() {
      await attach(project.session);
      const requestId = `real-mode-${project.session}`;
      const payload = JSON.stringify({ schema: "gentle-shell.desktop-rpc/v1", requestId, method: "set_permission_mode", params: { mode: "super-yolo", persist: false } });
      const reply = client.next((m) => JSON.stringify(m).includes(requestId) && m.type !== "desktop", 30_000, "the mode's answer");
      client.send({ type: "desktop", session: project.session, id: requestId, payload });
      return reply;
    },
    /** The person writes to the orchestrator, in the window: the composer, the words pasted, Enter. */
    async tell(text) {
      const composer = await find(named("entry", "Message to the agent"), "the orchestrator's composer", 30_000);
      await app.send('click label:"Message to the agent"');
      await settle();
      await app.send("key ctrl-a");
      await app.send("key backspace");
      if (!composer) throw new Error("side B window: no composer");
      await paste(text);
      await app.send("key enter");
      await settle();
    },
    async state() {
      const now = await view();
      const main = await rpc(project.session, { type: "get_state" }).catch(() => null);
      const threads = (now.threads ?? []).map((t) => ({
        name: t.name,
        session: t.session,
        group: t.archived ? "resolved" : questionsOf(t).length > 0 ? "needs" : t.run?.state === "failed" ? "failed" : t.run?.state === "busy" || t.lastActivity === 0 ? "working" : "idle",
        question: questionsOf(t)[0]?.text ?? null,
        asks: questionsOf(t),
      }));
      const own = (now.questions ?? []).map((q, at) => ({ from: "orchestrator", text: q.text, dialog: q.dialog, thread: project.session, options: q.options ?? [], method: q.method ?? null, at }));
      return {
        orchestratorBusy: main?.data?.isStreaming === true,
        threads,
        questions: [...own, ...threads.flatMap((t) => t.asks.map((q, at) => ({ from: t.name, text: q.text, dialog: q.dialog, thread: t.session, options: q.options ?? [], method: q.method ?? null, at })))],
      };
    },
    /**
     * Answers a question as a person does, by clicks in the window (R6): in the card above the chat's composer
     * (`where: "chat"`, ids `project-ask-<dialog>-…`) or under the thread's row in the panel (`where: "panel"`, ids
     * `project-thread-<session>-…`, crates/app/src/features/projects/asks.rs). `how`: `{ kind: "option", index }`,
     * `{ kind: "words", words }`, `{ kind: "decline" }`, or `{ kind: "submit-empty" }` (Submit before anything is
     * chosen). `shot(stage)` takes a picture before the click, after choosing and after submitting. Never falls back to
     * the server: what can't be clicked is answered `{ clicked: false, notClicked }`.
     */
    async choose(question, how, { where = "chat", shot = async () => {} } = {}) {
      // The card, found as a screen reader hears it: a group named by the question with a Submit under it; in the chat
      // left of the Project panel, in the panel under the row of the thread that asks.
      const cardNow = async () => {
        const nodes = await tree();
        const panel = panelNode(nodes);
        const inPanel = (n) => panel && n.box[0] >= panel.box[0] - 2;
        let pool;
        if (where === "chat") pool = nodes.filter((n) => shown(n) && !inPanel(n));
        else {
          const row = nodes.find((n) => n.role === "list item" && inPanel(n) && below(n).some((c) => c.role === "push button" && c.name === `Open thread ${question.from}`));
          pool = row ? below(row) : [];
        }
        const cards = pool.filter((n) => n.role === "panel" && n.name.startsWith(question.text.slice(0, 60)) && below(n).some((c) => c.role === "push button" && c.name === "Submit"));
        return cards[question.at ?? 0] ?? cards[0] ?? null;
      };
      const part = (card, test) => below(card).find((c) => shown(c) && test(c)) ?? null;
      const button = (card, name) => part(card, (c) => c.role === "push button" && c.name === name);
      // A part of the card drawn outside the window (a long question pushes its choices down) is scrolled into it, as a
      // person does: the wheel over the list that holds the card, until the part is inside, then the click.
      const inside = (n) => n.box[1] >= 44 && n.box[1] + n.box[3] <= HEIGHT - 8;
      let scrolled = 0;
      const reach = async (findPart) => {
        for (let n = 0; n < 30; n++) {
          const c = await cardNow();
          const node = c ? findPart(c) : null;
          if (!node) return { node: null, card: c };
          if (inside(node)) return { node, card: c };
          const x = Math.min(Math.max(node.box[0] + 20, 5), WIDTH - 10);
          // The wheel over the middle of the window, in the column of the card: inside the list that holds it (a point
          // near the card's top may be over the panel's header once the card's top has scrolled away).
          await app.send(`scroll ${x} ${Math.round(HEIGHT / 2)} 0 ${node.box[1] < 44 ? 200 : -200}`);
          await settle();
          scrolled++;
        }
        return { node: null, card: await cardNow(), outside: true, scrolled };
      };
      const pressPart = async (findPart, what) => {
        const { node, outside } = await reach(findPart);
        if (!node) return outside ? `${what} stays outside the window after scrolling` : `the card has no ${what}`;
        await press(node);
        return null;
      };
      let card = null;
      for (let n = 0; n < 60 && !card; n++) {
        card = await cardNow();
        if (!card) await pause(500);
      }
      if (!card) return { clicked: false, where, notClicked: `the window shows no card for the question ${where === "panel" ? `under the row of ${question.from}` : "in the chat"}` };
      if (button(card, "Show more")) {
        const why = await pressPart((c) => button(c, "Show more"), "its Show more");
        if (why) return { clicked: false, where, notClicked: why };
      }
      await shot("before");
      const submitState = (c) => {
        const s_ = c && button(c, "Submit");
        return s_ ? { shown: true, sensitive: s_.states?.sensitive ?? null, enabled: s_.states?.enabled ?? null } : { shown: false };
      };
      const submitBefore = submitState(await cardNow());
      const submit = (c) => button(c, "Submit");
      if (how.kind === "submit-empty") {
        const why = await pressPart(submit, "Submit");
        if (why) return { clicked: false, where, notClicked: why };
        await pause(500);
        await shot("submitted");
        return { clicked: true, where, selector: "Submit", submit: submitBefore, scrolled };
      }
      let selector;
      // An option by its words (a dialog's list may draw fewer radios than it has options), else by its place.
      const radio = (c) => {
        const radios = below(c).filter((x) => x.role === "radio button" && shown(x));
        return (how.text && radios.find((x) => x.name === how.text)) ?? radios[how.index] ?? null;
      };
      if (how.kind === "option") {
        const first = await cardNow();
        if (!first || !radio(first)) return { clicked: false, where, notClicked: `the card offers no option ${how.index + 1}` };
        selector = `radio button "${radio(first).name.split("\n")[0]}"`;
        const why = await pressPart(radio, selector);
        if (why) return { clicked: false, where, notClicked: why };
      } else if (how.kind === "words") {
        const field = (c) => part(c, (x) => x.role === "entry") ?? part(c, (x) => x.name === "Or write your own answer");
        selector = "the card's field for own words";
        const why = await pressPart(field, selector);
        if (why) return { clicked: false, where, notClicked: why };
        await paste(how.words);
      }
      card = (await cardNow()) ?? card;
      const picked = how.kind === "option" ? radio(card) : how.kind === "words" ? (part(card, (x) => x.role === "entry") ?? null) : null;
      await shot("chosen");
      const submitAfter = submitState(card);
      if (how.kind === "decline") {
        selector = "Decline";
        const why = await pressPart((c) => button(c, "Decline"), "Decline");
        if (why) return { clicked: false, where, notClicked: why };
      } else {
        const why = await pressPart(submit, "Submit");
        if (why) return { clicked: false, where, notClicked: `chosen, but ${why}`, scrolled };
      }
      await pause(1500);
      await shot("submitted");
      return { clicked: true, where, selector, picked: picked ? { name: picked.name, states: picked.states, value: picked.value ?? null } : null, submitBefore, submitAfter, scrolled };
    },
    /**
     * What a person sees of a thread's question in the thread's own tab: the tab opened from the row, the card looked
     * for left of the panel, its choices scrolled into the window if they can be, a picture; then back to the
     * orchestrator. Answers whether the card shows there and whether its choices can be reached.
     */
    async lookInThreadTab(question, file) {
      const nodes = await tree();
      const open = nodes.find((n) => n.role === "push button" && n.name === `Open thread ${question.from}` && shown(n));
      if (!open) return { opened: false };
      await press(open);
      await pause(1500);
      let card = null;
      let reachable = false;
      for (let n = 0; n < 20; n++) {
        const all = await tree();
        const panel = panelNode(all);
        card = all.find((x) => shown(x) && (!panel || x.box[0] < panel.box[0] - 2) && x.role === "panel" && x.name.startsWith(question.text.slice(0, 60)) && below(x).some((c) => c.role === "push button" && c.name === "Submit"));
        if (!card) break;
        const radios = below(card).filter((x) => x.role === "radio button");
        const low = radios.find((x) => x.box[1] + x.box[3] > HEIGHT - 8);
        if (radios.length > 0 && !low) {
          reachable = true;
          break;
        }
        if (!low) break;
        await app.send(`scroll ${Math.round(card.box[0] + 40)} ${Math.min(Math.max(card.box[1] + 20, 60), HEIGHT - 60)} 0 -200`);
        await settle();
      }
      await settle();
      screenshotDisplay(screen.display, file);
      // Back to the orchestrator: the project's row in the sidebar.
      const back = (await tree()).find((n) => n.role === "push button" && project && (n.name.startsWith(`${project.name} `) || n.name === project.name) && shown(n));
      if (back) await press(back);
      return { opened: true, cardShown: Boolean(card), choices: card ? below(card).filter((x) => x.role === "radio button").map((x) => x.name.split("\n")[0]) : [], choicesReachable: reachable };
    },
    /**
     * What the agent was given for an answered question, from its conversation as its engine keeps it: the message
     * "Your question is settled: {…}" of that question's id. Null until it is there.
     */
    async delivered(question) {
      const messages = await driver.messagesOf(question.thread);
      const one = messages.find((m) => m.text.includes("settled") && m.text.includes(`"request":${JSON.stringify(question.dialog)}`));
      return one ? { ...receivedOf(one.text), from: "the engine: the agent's conversation" } : null;
    },
    /** Whether the card of `question` is still drawn (`where` as for `choose`). */
    async cardShown(question, where = "chat") {
      const nodes = await tree();
      const panel = panelNode(nodes);
      const inPanel = (n) => panel && n.box[0] >= panel.box[0] - 2;
      return nodes.some((n) => shown(n) && (where === "chat" ? !inPanel(n) : inPanel(n)) && n.role === "panel" && n.name.startsWith(question.text.slice(0, 60)) && below(n).some((c) => c.role === "push button" && c.name === "Submit"));
    },
    /** Answers a question in the person's own words, as the panel's answer sends it (`project_answer`). */
    async answer(question, words) {
      await client.ask({ type: "project_answer", project: project.id, thread: question.thread, dialog: question.dialog, value: words });
      return "in the card";
    },
    /** A conversation's messages, from its agent (`get_messages`), each with its role and text. */
    async messagesOf(session) {
      const reply = await rpc(session, { type: "get_messages" }, 60_000).catch(() => null);
      return (reply?.data?.messages ?? []).map((m) => ({
        role: m.role,
        customType: m.customType ?? null,
        details: m.details ?? null,
        text: partsText(m.content),
        tools: (Array.isArray(m.content) ? m.content : []).filter((p) => p?.type === "toolCall").map((p) => ({ name: p.name, arguments: p.arguments })),
      }));
    },
    /** What the agent of `session` counts of its own use (`get_session_stats`) and its model. */
    async usageOf(session) {
      const stats = (await rpc(session, { type: "get_session_stats" }).catch(() => null))?.data ?? null;
      const state = (await rpc(session, { type: "get_state" }).catch(() => null))?.data ?? null;
      return {
        model: state?.model ? `${state.model.provider}/${state.model.id}` : null,
        thinking: state?.thinkingLevel ?? null,
        requests: stats?.assistantMessages ?? null,
        tokens: stats?.tokens ?? null,
        cost: stats?.cost ?? null,
      };
    },
    /** The model and effort a thread's agent runs with now. */
    async threadModel(name) {
      const t = (await driver.state()).threads.find((one) => one.name === name);
      if (!t) return null;
      const used = await driver.usageOf(t.session);
      return { model: used.model, thinking: used.thinking };
    },
    get project() {
      return project;
    },
    /** The hard stop: every thread's Stop and the orchestrator's, then the app, its server and their agents end. */
    async hardStop() {
      const now = await driver.state().catch(() => ({ threads: [] }));
      for (const t of now.threads.filter((one) => one.group === "working")) {
        await client.ask({ type: "project_thread", project: project.id, thread: t.session, do: "stop" }).catch(() => {});
      }
      await rpc(project.session, { type: "abort" }).catch(() => {});
      await pause(3000);
      const after = await driver.state().catch(() => null);
      return { stillWorking: after?.threads.filter((t) => t.group === "working").map((t) => t.name) ?? null, orchestratorBusy: after?.orchestratorBusy ?? null };
    },
    async screenshot(file) {
      await settle();
      screenshotDisplay(screen.display, file);
    },
    /** Ends what this side started: the app, its server and every agent of that server, the screen and the bus. */
    async close() {
      client?.close();
      await app.stop();
      const ended = reap(serverDir);
      a11y.stop();
      screen.stop();
      return ended;
    },
  };
  return driver;
}
