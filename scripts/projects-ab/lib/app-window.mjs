// Side B's window: the real app, a debug build with GPUI Kit's driver, on a
// virtual screen (Xvfb) of its own, driven and read through the driver's
// socket by element ids and accessibility names (docs/development.md,
// "Driving the app"). Never a person's display or app.
import { spawn } from "node:child_process";
import { existsSync, mkdirSync } from "node:fs";
import { createConnection } from "node:net";
import { dirname, join } from "node:path";
import { createInterface } from "node:readline";

export const APP = process.env.AB_APP ?? "/tmp/roam/ab/target/debug/gentle-shell-gpui";
const XVFB = process.env.AB_XVFB ?? "/usr/bin/Xvfb";
/**
 * The window: the app's own default size, 1280 × 820, where the sidebar, the conversation and the Project panel all show
 * in full; side A's page is the same size, so the pictures compare directly. Lists draw only what is in sight: what
 * doesn't fit is reached by scrolling.
 */
export const WIDTH = Number(process.env.AB_WINDOW_WIDTH ?? 1280);
export const HEIGHT = Number(process.env.AB_WINDOW_HEIGHT ?? 820);
const HEIGHT_SIZE = `${WIDTH}x${HEIGHT}`;

const pause = (ms) => new Promise((done) => setTimeout(done, ms));

/** A virtual screen `:display`, stopped with the answer's `stop`. */
export async function virtualScreen(display, { size = HEIGHT_SIZE } = {}) {
  if (!existsSync(XVFB)) throw new Error("not built: no Xvfb on this machine");
  // A display another server holds (a stale one, another run's) is never borrowed: its size and its windows aren't ours.
  if (existsSync(`/tmp/.X${display}-lock`) || existsSync(`/tmp/.X11-unix/X${display}`)) throw new Error(`the virtual display :${display} is taken`);
  const child = spawn(XVFB, [`:${display}`, "-screen", "0", `${size}x24`, "-nolisten", "tcp", "-nolisten", "unix"].slice(0, 6), {
    stdio: "ignore",
    detached: true,
  });
  const socket = `/tmp/.X11-unix/X${display}`;
  for (let n = 0; n < 100 && !existsSync(socket); n++) await pause(100);
  if (!existsSync(socket)) throw new Error(`Xvfb :${display} did not start`);
  return { display: `:${display}`, stop: () => child.kill() };
}

/**
 * Starts the app in `env` (its own data folder), on `display`, with the driver
 * listening on `socket`; answers the driver's client: `send(line)` → reply.
 */
export async function startApp(env, { display, dataDir, socket, folder, log }) {
  if (!existsSync(APP)) throw new Error("not built: the app with --features driver (gentle-shell-gpui into /tmp/roam/ab/target)");
  mkdirSync(dirname(socket), { recursive: true });
  const child = spawn(APP, folder ? [folder] : [], {
    env: {
      ...env,
      DISPLAY: display,
      GENTLE_SHELL_GPUI_DATA_DIR: dataDir,
      GPUI_KIT_DRIVER: `socket:${socket}`,
      GPUI_KIT_DRIVER_SIZE: HEIGHT_SIZE,
      LIBGL_ALWAYS_SOFTWARE: "1",
    },
    stdio: ["ignore", "pipe", "pipe"],
    detached: true,
  });
  let said = "";
  const keep = (part) => {
    said = (said + part).slice(-20_000);
  };
  child.stdout.on("data", keep);
  child.stderr.on("data", keep);
  for (let n = 0; n < 300 && !existsSync(socket); n++) {
    if (child.exitCode !== null) throw new Error(`the app exited (${child.exitCode}): ${said.slice(-1500)}`);
    await pause(100);
  }
  if (!existsSync(socket)) throw new Error(`the app's driver never listened: ${said.slice(-1500)}`);
  const connection = createConnection(socket);
  await new Promise((done, fail) => connection.once("connect", done).once("error", fail));
  const replies = [];
  const waiting = [];
  createInterface({ input: connection }).on("line", (line) => {
    let reply;
    try {
      reply = JSON.parse(line);
    } catch {
      reply = { ok: false, error: line };
    }
    const next = waiting.shift();
    if (next) next(reply);
    else replies.push(reply);
  });
  let queue = Promise.resolve();
  /** One command, its one reply; commands go one at a time. */
  const send = (line) => {
    const turn = queue.then(
      () =>
        new Promise((done) => {
          waiting.push(done);
          connection.write(`${line}\n`);
        }),
    );
    queue = turn.catch(() => {});
    return turn;
  };
  return {
    send,
    output: () => said,
    stop: async () => {
      connection.destroy();
      try {
        process.kill(-child.pid, "SIGTERM");
      } catch {
        child.kill();
      }
      await pause(500);
      try {
        process.kill(-child.pid, "SIGKILL");
      } catch {
        // gone
      }
      void log;
    },
  };
}

/** `find` as a list of elements: { path, id, label, value, role, bounds }. */
export async function findAll(app, selector) {
  const reply = await app.send(`find ${selector}`);
  if (!reply.ok) return [];
  return (reply.elements ?? []).map((element) => ({ ...element, id: element.path?.at(-1) ?? null }));
}

/** Clicks `selector`; throws with the driver's words when it can't. */
export async function click(app, selector) {
  const reply = await app.send(`click ${selector}`);
  if (!reply.ok) throw new Error(`side B window: click ${selector}: ${reply.error ?? JSON.stringify(reply)}`);
  return reply;
}

/** Waits until `find selector` finds something; answers the elements. */
export async function until(app, selector, what = selector, ms = 60_000) {
  const start = Date.now();
  for (;;) {
    const found = await findAll(app, selector);
    if (found.length > 0) return found;
    if (Date.now() - start > ms) throw new Error(`side B window: never ${what}`);
    await pause(200);
  }
}

export { join };
