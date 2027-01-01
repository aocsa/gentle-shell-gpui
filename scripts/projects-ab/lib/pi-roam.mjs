// An isolated, real Pi Roam server for side A: its own folder, port, HOME,
// the plugin copied in as a plugin root of its own, and one model provider,
// the scripted model, through models.json.
import { spawn, spawnSync } from "node:child_process";
import { chmodSync, cpSync, existsSync, mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { createConnection } from "node:net";
import { basename, join } from "node:path";
import { cleanEnv, PATHS } from "./env.mjs";

const LEFT_OUT = new Set(["node_modules", "test", ".git", "demo"]);

/** The models.json that points Pi Roam at the scripted model, and only at it. */
export function modelsJson(url) {
  return {
    providers: {
      mock: {
        baseUrl: url,
        api: "openai-completions",
        // Long enough for Pi Roam to take it out of an error and show the rest (a short one withholds every error).
        apiKey: "ab-scripted-model-not-a-secret",
        models: [
          {
            id: "mock",
            name: "Scripted model",
            reasoning: false,
            input: ["text"],
            contextWindow: 200000,
            maxTokens: 4096,
            cost: { input: 0, output: 0, cacheRead: 0, cacheWrite: 0 },
          },
          // A second scripted model, with effort, for a person to pick instead (the same scripts answer).
          {
            id: "mock-deep",
            name: "Scripted model, deep",
            reasoning: true,
            input: ["text"],
            contextWindow: 200000,
            maxTokens: 4096,
            cost: { input: 0, output: 0, cacheRead: 0, cacheWrite: 0 },
          },
        ],
      },
    },
  };
}

/**
 * Lays out a Pi in `dir` (config, data and plugins in one folder, `--dir`),
 * with the plugin and models.json. `bin` is put first on PATH (the fake gh).
 */
export function preparePi(dir, { modelUrl, bin, extraEnv = {} }) {
  const pi = join(dir, "pi");
  mkdirSync(join(pi, "plugins"), { recursive: true, mode: 0o700 });
  chmodSync(pi, 0o700);
  chmodSync(join(pi, "plugins"), 0o700);
  const target = join(pi, "plugins", "pi-roam-projects");
  if (!existsSync(target)) {
    cpSync(PATHS.plugin, target, {
      recursive: true,
      filter: (path) => path === PATHS.plugin || !LEFT_OUT.has(basename(path)),
    });
  }
  writeFileSync(join(pi, "models.json"), `${JSON.stringify(modelsJson(modelUrl), null, 2)}\n`, { mode: 0o600 });
  const env = cleanEnv(dir, { bin, extra: extraEnv });
  return { pi, env };
}

/** Runs the `pi-roam` command for that Pi and answers what it printed. */
export function piRoam(pi, env, args, { timeout = 60_000 } = {}) {
  const result = spawnSync(PATHS.node, [PATHS.piRoam, ...args, "--dir", pi], { env, encoding: "utf8", timeout });
  return { code: result.status, out: `${result.stdout ?? ""}${result.stderr ?? ""}` };
}

/**
 * Starts the server in the foreground as a child of ours, so it can be killed
 * outright (SIGKILL) and started again on the same data. Resolves once it listens.
 */
export async function startServer(pi, env, port, { log } = {}) {
  // The port of a server that just stopped is free only once its last worker let go of it.
  for (let n = 0; n < 150; n++) {
    const taken = await new Promise((done) => {
      const socket = createConnection(port, "127.0.0.1", () => {
        socket.destroy();
        done(true);
      }).on("error", () => done(false));
    });
    if (!taken) break;
    await new Promise((done) => setTimeout(done, 200));
  }
  const child = spawn(PATHS.node, [PATHS.piRoam, "server", "--dir", pi, "--port", String(port)], {
    env,
    stdio: ["ignore", "pipe", "pipe"],
    detached: true,
  });
  let out = "";
  const keep = (part) => {
    out += part;
    if (log !== undefined) writeFileSync(log, part, { flag: "a" });
  };
  child.stdout.setEncoding("utf8").on("data", keep);
  child.stderr.setEncoding("utf8").on("data", keep);
  const start = Date.now();
  for (;;) {
    if (child.exitCode !== null) throw new Error(`Pi Roam exited (${child.exitCode}): ${out.slice(-2000)}`);
    try {
      const answer = await fetch(`http://127.0.0.1:${port}/`, { signal: AbortSignal.timeout(2000) });
      if (answer.status > 0) break;
    } catch {
      // not yet
    }
    if (Date.now() - start > 120_000) throw new Error(`Pi Roam did not listen: ${out.slice(-2000)}`);
    await new Promise((done) => setTimeout(done, 250));
  }
  return {
    child,
    output: () => out,
    /** Stops it: `SIGKILL` for a crash, else a clean stop. Also ends its workers (its process group). */
    stop: async (signal = "SIGTERM") => {
      if (child.exitCode !== null || child.signalCode !== null) return;
      const gone = new Promise((done) => child.once("exit", done));
      // A crash (SIGKILL) ends the server alone, as a real one would; what it started fares as it does then.
      // A clean stop ends its whole process group.
      try {
        process.kill(signal === "SIGKILL" ? child.pid : -child.pid, signal);
      } catch {
        child.kill(signal);
      }
      const timer = setTimeout(() => {
        try {
          process.kill(-child.pid, "SIGKILL");
        } catch {
          // gone
        }
      }, 15_000);
      await gone;
      clearTimeout(timer);
    },
  };
}

/** A fresh owner link for the running Pi. */
export function ownerLink(pi, env) {
  const { code, out } = piRoam(pi, env, ["login", "--link"]);
  const link = out.match(/https?:\/\/\S+/)?.[0];
  if (code !== 0 || link === undefined) throw new Error(`no owner link (${code}): ${out}`);
  return link;
}

/** The server's log, for a failed case. */
export const serverLog = (pi) => {
  const path = join(pi, "logs", "server.log");
  return existsSync(path) ? readFileSync(path, "utf8") : "";
};
