// Where things are, and the clean environment every process of a run gets.
//
// Paths come from environment variables, with the reference setup under
// /tmp/roam as defaults. A run never sees the person's HOME, config folders or
// credentials: each process gets HOME and every XDG folder inside the run's own
// temp folder, an allowlist of variables, and a dead proxy, so nothing but the
// scripted model on 127.0.0.1 can answer as a model.
import { existsSync, mkdirSync, symlinkSync } from "node:fs";
import { homedir } from "node:os";
import { join, resolve } from "node:path";

const env = process.env;

export const PATHS = {
  node: env.AB_NODE ?? "/tmp/roam/node26/bin/node",
  nodeBin: env.AB_NODE_BIN ?? "/tmp/roam/node26/bin",
  piRoam: env.AB_PI_ROAM ?? "/tmp/roam/pi/node_modules/@earendil-works/pi-roam/dist/pi-roam.js",
  plugin: env.AB_PLUGIN ?? "/tmp/roam/pi-roam-projects",
  chromium: env.AB_CHROMIUM ?? "/tmp/roam/chromium",
  playwright: env.AB_PLAYWRIGHT ?? "/tmp/roam/tools/node_modules/playwright/index.mjs",
  /** Every run's folders go below this. */
  root: env.AB_ROOT ?? "/tmp/roam/ab",
  /** The first port a run takes; side A's reference Pi on 47100 is left alone. */
  firstPort: Number(env.AB_PORT ?? 47200),
};

/** Folders nobody may ever hand to a run: the person's own homes and credentials. */
const FORBIDDEN = [".pi", ".config/pi", ".gentle-shell", ".ssh", ".aws", ".config/gh", ".netrc", ".env", "auth.json"];

/** Throws when `path` points into the person's real home or at a credential file. */
export function assertSafePath(path) {
  const full = resolve(path);
  const home = homedir();
  if (full === home || full.startsWith(`${home}/`)) throw new Error(`refused: ${full} is inside the real home`);
  for (const part of FORBIDDEN) {
    if (full.split("/").includes(part) || full.endsWith(`/${part}`)) throw new Error(`refused: ${full} looks like credentials`);
  }
  if (!full.startsWith(`${resolve(PATHS.root)}/`)) throw new Error(`refused: ${full} is outside ${PATHS.root}`);
  return full;
}

/** Variables a provider could read a key from; a run never carries one. */
const SECRET = /KEY|TOKEN|SECRET|PASSWORD|CREDENTIAL|^AUTH|_AUTH$|COOKIE/i;

/**
 * The environment for a process of a run whose folder is `dir`: HOME and the
 * XDG folders inside it, `bin` first on PATH, nothing else of the person's.
 */
export function cleanEnv(dir, { bin, extra = {} } = {}) {
  assertSafePath(dir);
  const home = join(dir, "home");
  const out = {
    HOME: home,
    USER: "abperson",
    LOGNAME: "abperson",
    SHELL: "/bin/sh",
    LANG: "C.UTF-8",
    TZ: "UTC",
    TMPDIR: join(dir, "tmp"),
    XDG_CONFIG_HOME: join(home, ".config"),
    XDG_DATA_HOME: join(home, ".local/share"),
    XDG_STATE_HOME: join(home, ".local/state"),
    XDG_CACHE_HOME: join(home, ".cache"),
    XDG_RUNTIME_DIR: join(dir, "run"),
    PATH: [bin, PATHS.nodeBin, "/usr/bin", "/bin"].filter(Boolean).join(":"),
    GIT_CONFIG_NOSYSTEM: "1",
    GIT_AUTHOR_NAME: "AB",
    GIT_AUTHOR_EMAIL: "ab@example.invalid",
    GIT_COMMITTER_NAME: "AB",
    GIT_COMMITTER_EMAIL: "ab@example.invalid",
    GIT_TERMINAL_PROMPT: "0",
    // Nothing leaves the machine: any proxied request fails at once.
    HTTP_PROXY: "http://127.0.0.1:9",
    HTTPS_PROXY: "http://127.0.0.1:9",
    NO_PROXY: "127.0.0.1,localhost",
    NODE_USE_ENV_PROXY: "1",
    ...extra,
  };
  for (const key of ["HOME", "TMPDIR", "XDG_CONFIG_HOME", "XDG_DATA_HOME", "XDG_STATE_HOME", "XDG_CACHE_HOME"]) {
    mkdirSync(out[key], { recursive: true, mode: 0o700 });
  }
  mkdirSync(out.XDG_RUNTIME_DIR, { recursive: true, mode: 0o700 });
  shareCompileCaches(out.TMPDIR);
  assertNoSecrets(out);
  return out;
}

/**
 * The compiled copies Node makes on start (`$TMPDIR/jiti`, `$TMPDIR/node-compile-cache`), shared by every case: they
 * are keyed by the content of the sources, so nothing of a case reaches another; a cold one costs about 10 s a start.
 * The rest of each TMPDIR stays its own.
 */
export const COMPILE_CACHE = join(PATHS.root, "cache");
const SHARED_IN_TMP = ["jiti", "node-compile-cache"];

/** Links the shared compile caches into the temp folder `tmp`. */
export function shareCompileCaches(tmp) {
  for (const name of SHARED_IN_TMP) {
    mkdirSync(join(COMPILE_CACHE, name), { recursive: true, mode: 0o700 });
    if (!existsSync(join(tmp, name))) symlinkSync(join(COMPILE_CACHE, name), join(tmp, name));
  }
}

/** Throws when an environment carries anything that looks like a credential. */
export function assertNoSecrets(vars) {
  for (const [name, value] of Object.entries(vars)) {
    if (SECRET.test(name)) throw new Error(`refused: ${name} may carry a credential`);
    if (typeof value === "string" && value.startsWith(homedir())) throw new Error(`refused: ${name} points at the real home`);
  }
}
