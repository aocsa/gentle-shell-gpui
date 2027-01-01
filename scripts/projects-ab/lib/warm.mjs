// Fills the shared compile caches (lib/env.mjs, COMPILE_CACHE) once before a
// run: one real `gentle-shell` is started in RPC mode until it answers, and one
// Pi Roam server until it listens. Both in folders of their own, then stopped.
import { spawn } from "node:child_process";
import { mkdirSync } from "node:fs";
import { join } from "node:path";
import { prepareB } from "./gss.mjs";
import { preparePi, startServer } from "./pi-roam.mjs";

/** Starts one agent of side B until it answers `get_state`; resolves with the seconds it took. */
async function warmB(dir) {
  const bin = join(dir, "bin");
  const { env } = prepareB(dir, { modelUrl: "http://127.0.0.1:9/v1", bin });
  const started = Date.now();
  const child = spawn(join(bin, "gentle-shell"), ["--mode", "rpc"], { env, cwd: env.HOME, stdio: ["pipe", "pipe", "ignore"] });
  try {
    await new Promise((done, fail) => {
      const timer = setTimeout(() => fail(new Error("warming side B: gentle-shell never answered")), 180_000);
      let said = "";
      child.stdout.on("data", (part) => {
        said += part;
        if (/"type":"response"/.test(said)) {
          clearTimeout(timer);
          done();
        }
      });
      child.on("exit", (code) => {
        clearTimeout(timer);
        fail(new Error(`warming side B: gentle-shell ended (${code})`));
      });
      child.stdin.write(`${JSON.stringify({ id: "warm", type: "get_state" })}\n`);
    });
  } finally {
    child.kill("SIGKILL");
  }
  return (Date.now() - started) / 1000;
}

/** Starts one Pi Roam server until it listens; resolves with the seconds it took. */
async function warmA(dir, port) {
  const { pi, env } = preparePi(dir, { modelUrl: "http://127.0.0.1:9/v1", bin: join(dir, "bin") });
  const started = Date.now();
  const server = await startServer(pi, env, port, { log: join(dir, "server.log") });
  const took = (Date.now() - started) / 1000;
  await server.stop();
  return took;
}

/** Warms what `sides` need, in `root`; answers how long each start took. */
export async function warm(root, sides, port) {
  mkdirSync(root, { recursive: true });
  const jobs = [];
  if (sides.includes("b")) jobs.push(warmB(join(root, "warm-b")).then((s) => ["b", s]));
  if (sides.includes("a")) jobs.push(warmA(join(root, "warm-a"), port).then((s) => ["a", s]));
  return Object.fromEntries(await Promise.all(jobs));
}
