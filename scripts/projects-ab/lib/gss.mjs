// Side B's host: an isolated gentle-shell-server with the real `gentle-shell`
// as its agent, the scripted model through models.json, and a protocol client
// (`gentle-shell-server stdio`, JSON lines) that speaks the Projects messages
// of docs/projects.md.
import { spawn } from "node:child_process";
import { chmodSync, existsSync, mkdirSync, readdirSync, readFileSync, realpathSync, writeFileSync } from "node:fs";
import { homedir } from "node:os";
import { join } from "node:path";
import { createConnection } from "node:net";
import { createInterface } from "node:readline";
import { PassThrough } from "node:stream";
import { cleanEnv } from "./env.mjs";

const env = process.env;

/** Where side B's programs are: our server (built into the harness's own target) and the real agent. */
export const B_PATHS = {
  server: env.AB_GSS ?? ["/tmp/roam/ab/target/debug/gentle-shell-server", "/tmp/roam/ab/target/release/gentle-shell-server"].find(existsSync),
  /** The real `gentle-shell` launcher (a Node script), found on the PATH the harness runs with. */
  agent:
    env.AB_GENTLE_SHELL ??
    (env.PATH ?? "")
      .split(":")
      .map((dir) => join(dir, "gentle-shell"))
      .find(existsSync),
  /** The Node the launcher runs with: the one beside it. */
  node: env.AB_AGENT_NODE,
};

/** The model id side B's sessions use. */
export const MODEL_B = { provider: "mock", id: "mock" };

/**
 * Lays out side B in `dir`: server state, agent homes with the scripted model,
 * and a `gentle-shell` stand-in in `bin` that runs the real one.
 */
export function prepareB(dir, { modelUrl, bin, extraEnv = {} }) {
  if (B_PATHS.server === undefined) throw new Error("not built: gentle-shell-server (build it into /tmp/roam/ab/target)");
  if (B_PATHS.agent === undefined) throw new Error("not built: no gentle-shell on the PATH");
  const launcher = realpathSync(B_PATHS.agent);
  const node = B_PATHS.node ?? join(B_PATHS.agent, "..", "node");
  mkdirSync(bin, { recursive: true });
  // The real agent, by a file of its own: its path never goes into an environment variable.
  writeFileSync(join(bin, "gentle-shell"), `#!/bin/sh\nexec ${JSON.stringify(existsSync(node) ? node : process.execPath)} ${JSON.stringify(launcher)} "$@"\n`);
  chmodSync(join(bin, "gentle-shell"), 0o755);
  const base = cleanEnv(dir, { bin });
  const home = base.HOME;
  const models = {
    providers: {
      mock: {
        baseUrl: modelUrl,
        api: "openai-completions",
        apiKey: "ab-scripted-model-not-a-secret",
        models: [
          { id: "mock", name: "Scripted model", contextWindow: 200000, maxTokens: 4096, cost: { input: 0, output: 0, cacheRead: 0, cacheWrite: 0 } },
          // A second scripted model, with effort, for a person to pick instead (the same scripts answer).
          { id: "mock-deep", name: "Scripted model, deep", reasoning: true, contextWindow: 200000, maxTokens: 4096, cost: { input: 0, output: 0, cacheRead: 0, cacheWrite: 0 } },
        ],
      },
    },
  };
  const settings = { defaultProvider: "mock", defaultModel: "mock" };
  for (const agent of [join(home, ".gentle-shell", "agent"), join(dir, "agent")]) {
    mkdirSync(agent, { recursive: true });
    writeFileSync(join(agent, "models.json"), JSON.stringify(models, null, 2));
    writeFileSync(join(agent, "settings.json"), JSON.stringify(settings, null, 2));
  }
  for (const one of ["state", "config"]) mkdirSync(join(dir, one), { recursive: true });
  const vars = {
    ...base,
    GENTLE_SHELL_SERVER_DIR: join(dir, "state"),
    GENTLE_SHELL_BIN: join(bin, "gentle-shell"),
    GENTLE_PI_CONFIG_HOME: join(dir, "config"),
    GENTLE_PI_AGENT_HOME: join(dir, "agent"),
    PI_CODING_AGENT_DIR: join(dir, "agent"),
    GENTLE_SHELL_NO_AUTO_SETUP: "1",
    GENTLE_PI_SKIP_GENTLE_AI_INSTALL: "1",
    PI_OFFLINE: "1",
    PI_NO_LOCAL_LLM: "1",
    NO_COLOR: "1",
    ...extraEnv,
  };
  for (const [name, value] of Object.entries(vars)) {
    if (typeof value === "string" && value.startsWith(`${homedir()}/`)) throw new Error(`refused: ${name} points into the real home`);
  }
  mkdirSync(vars.GENTLE_SHELL_SERVER_DIR, { recursive: true });
  return { env: vars, state: vars.GENTLE_SHELL_SERVER_DIR };
}

/**
 * Ends every process that belongs to the server of `stateDir`: its agents
 * leave its process group (they outlive a server that crashed, as they should),
 * so they are found by the server folder in their environment.
 */
export function reap(stateDir) {
  for (const pid of readdirSync("/proc").filter((name) => /^\d+$/.test(name))) {
    let environ;
    try {
      environ = readFileSync(`/proc/${pid}/environ`, "latin1");
    } catch {
      continue;
    }
    if (!environ.split("\0").includes(`GENTLE_SHELL_SERVER_DIR=${stateDir}`) || Number(pid) === process.pid) continue;
    try {
      process.kill(Number(pid), "SIGKILL");
    } catch {
      // gone
    }
  }
}

/** Starts `gentle-shell-server run` as a child of ours (its own process group, so a kill ends its sessions too). */
export async function startServerB(env, { log }) {
  const child = spawn(B_PATHS.server, ["run"], { env, stdio: ["ignore", "pipe", "pipe"], detached: true });
  const keep = (part) => log && writeFileSync(log, part, { flag: "a" });
  child.stdout.on("data", keep);
  child.stderr.on("data", keep);
  // Ready once its socket takes a connection: a socket file left by a killed server takes none.
  const answers = () =>
    new Promise((done) => {
      const socket = createConnection(join(env.GENTLE_SHELL_SERVER_DIR, "server.sock"), () => {
        socket.destroy();
        done(true);
      }).on("error", () => done(false));
    });
  const start = Date.now();
  while (child.exitCode === null && !(await answers())) {
    if (Date.now() - start > 30_000) throw new Error("gentle-shell-server did not listen");
    await new Promise((done) => setTimeout(done, 100));
  }
  if (child.exitCode !== null) throw new Error(`gentle-shell-server exited (${child.exitCode})`);
  return {
    child,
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

/**
 * A client on the server's local socket: JSON lines both ways, as
 * `gentle-shell-server stdio` bridges them. The socket and not `stdio`: that
 * would start a server of its own when ours is down, which nobody then stops.
 */
export async function connect(env) {
  const socket = createConnection(join(env.GENTLE_SHELL_SERVER_DIR, "server.sock"));
  await new Promise((done, fail) => socket.once("connect", done).once("error", fail));
  const child = { stdout: socket, stderr: new PassThrough(), stdin: socket, kill: () => socket.destroy() };
  const listeners = new Set();
  const seen = [];
  createInterface({ input: child.stdout }).on("line", (line) => {
    let message;
    try {
      message = JSON.parse(line);
    } catch {
      return;
    }
    seen.push(message);
    if (seen.length > 5000) seen.splice(0, 1000);
    for (const listener of [...listeners]) listener(message);
  });
  let stderr = "";
  child.stderr.on("data", (part) => (stderr += part));
  let n = 0;
  const client = {
    send: (message) => child.stdin.write(`${JSON.stringify(message)}\n`),
    /** The next message `test` accepts, within `ms`. */
    next: (test, ms = 30_000, what = "a message") =>
      new Promise((done, fail) => {
        const listener = (message) => {
          if (!test(message)) return;
          listeners.delete(listener);
          clearTimeout(timer);
          done(message);
        };
        const timer = setTimeout(() => {
          listeners.delete(listener);
          fail(new Error(`side B: no ${what} within ${ms} ms${stderr ? `: ${stderr.slice(-400)}` : ""}`));
        }, ms);
        listeners.add(listener);
      }),
    /** Sends a request with an id of its own and answers its reply (an `error` reply throws). */
    ask: async (message, ms = 30_000) => {
      const id = `ab-${++n}`;
      const reply = client.next((m) => m.id === id && m.type !== "response" && m.type !== "sessions", ms, `answer to ${message.type}`);
      client.send({ ...message, id });
      const answer = await reply;
      if (answer.type === "error") throw new Error(`side B refused ${message.type}: ${answer.message}`);
      return answer;
    },
    /** A command for the agent of `session`, as a device sends it; answers its response. */
    command: async (session, command, ms = 30_000) => {
      const id = `ab-${++n}`;
      const reply = client.next((m) => m.type === "response" && m.id === id, ms, `response to ${command.type}`);
      client.send({ type: "request", session, id, command });
      return reply;
    },
    on: (listener) => {
      listeners.add(listener);
      return () => listeners.delete(listener);
    },
    close: () => {
      child.stdin.end();
      child.kill();
    },
  };
  client.send({ type: "hello", version: 1 });
  const hello = await client.next((m) => m.type === "hello" || m.type === "refused", 30_000, "hello");
  if (hello.type !== "hello") throw new Error(`side B refused the client: ${hello.reason}`);
  if (hello.projects !== 1) throw new Error("not built: the server's hello offers no projects");
  return { ...client, hello };
}

/** The server's own log, for a failed case. */
export const serverLogB = (state) => {
  const path = join(state, "server.log");
  return existsSync(path) ? readFileSync(path, "utf8") : "";
};
