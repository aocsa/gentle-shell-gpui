// Side B's environment for a dry run, and a listing of names under a folder.
// Moved here from run.mjs unchanged, so that the probe of the question card
// (choices-probe.mjs) starts side B the same way a dry run does.
import { existsSync, mkdirSync, readdirSync, statSync, writeFileSync } from "node:fs";
import { join, relative } from "node:path";
import { shareCompileCaches } from "./env.mjs";
import { personEnv } from "./side-b.mjs";

/** Files below `root` as relative paths (folders end with /), to `depth` levels. Names only: nothing is opened. */
export function listing(root, maxDepth = 6) {
  const out = [];
  const walk = (dir, depth) => {
    if (!existsSync(dir)) return;
    let names;
    try {
      names = readdirSync(dir);
    } catch {
      return;
    }
    for (const name of names) {
      const path = join(dir, name);
      let stat;
      try {
        stat = statSync(path);
      } catch {
        continue;
      }
      out.push(`${relative(root, path)}${stat.isDirectory() ? "/" : ""}`);
      if (stat.isDirectory() && depth < maxDepth) walk(path, depth + 1);
    }
  };
  walk(root, 0);
  return out;
}

/** The side B environment of a dry run: the person's, but HOME (and every XDG folder) isolated, the scripted model only. */
export function isolatedEnv(dir, modelUrl, { path } = {}) {
  const home = join(dir, "home");
  const agent = join(home, ".gentle-shell", "agent");
  mkdirSync(agent, { recursive: true });
  const provider = {
    providers: {
      mock: {
        baseUrl: modelUrl,
        api: "openai-completions",
        apiKey: "ab-scripted-model-not-a-secret",
        // Two names for the one scripted model: the person's default ("mock-default", medium) is not the one the run
        // chooses ("mock", high), as with a real person; whether threads take the chosen one shows.
        models: ["mock", "mock-default"].map((id) => ({ id, name: id === "mock" ? "Scripted model" : "Scripted default", reasoning: true, contextWindow: 200000, maxTokens: 4096, cost: { input: 0, output: 0, cacheRead: 0, cacheWrite: 0 } })),
      },
    },
  };
  writeFileSync(join(agent, "models.json"), JSON.stringify(provider, null, 2));
  writeFileSync(join(agent, "settings.json"), JSON.stringify({ defaultProvider: "mock", defaultModel: "mock-default", defaultThinkingLevel: "medium" }, null, 2));
  writeFileSync(join(home, ".gitconfig"), "[user]\n\tname = Dry Run\n\temail = dry@example.invalid\n");
  const tmp = join(dir, "tmp");
  mkdirSync(tmp, { recursive: true });
  shareCompileCaches(tmp);
  for (const xdg of [".config", ".local/share", ".local/state", ".cache"]) mkdirSync(join(home, xdg), { recursive: true });
  mkdirSync(join(dir, "xdg-run"), { recursive: true, mode: 0o700 });
  const env = personEnv({
    HOME: home,
    TMPDIR: tmp,
    XDG_CONFIG_HOME: join(home, ".config"),
    XDG_DATA_HOME: join(home, ".local/share"),
    XDG_STATE_HOME: join(home, ".local/state"),
    XDG_CACHE_HOME: join(home, ".cache"),
    XDG_RUNTIME_DIR: join(dir, "xdg-run"),
    // Nothing leaves the machine: only the scripted model on 127.0.0.1 answers.
    HTTP_PROXY: "http://127.0.0.1:9",
    HTTPS_PROXY: "http://127.0.0.1:9",
    NO_PROXY: "127.0.0.1,localhost",
    NODE_USE_ENV_PROXY: "1",
    PI_OFFLINE: "1",
    GENTLE_SHELL_NO_AUTO_SETUP: "1",
    GENTLE_PI_SKIP_GENTLE_AI_INSTALL: "1",
  });
  // R6: the toolchains first on PATH, the same folder as side A's agents get.
  if (path) env.PATH = `${path}:${env.PATH}`;
  return env;
}
