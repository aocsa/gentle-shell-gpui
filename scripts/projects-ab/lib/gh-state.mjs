// The fake GitHub's state file, changed under a lock: several `gh` processes
// (three threads opening pull requests at once) and the case itself change it,
// and a read-modify-write without one loses updates.
import { mkdirSync, readFileSync, renameSync, rmdirSync, statSync, writeFileSync } from "node:fs";

const WAIT = new Int32Array(new SharedArrayBuffer(4));
/** A lock older than this was left by a process that died: taken over. */
const STALE_MS = 10_000;

/** Runs `change(state)` under the lock; what it returns, if anything, is the new state. */
export function withState(path, change) {
  const lock = `${path}.lock`;
  const start = Date.now();
  for (;;) {
    try {
      mkdirSync(lock);
      break;
    } catch (error) {
      if (error.code !== "EEXIST") throw error;
      try {
        if (Date.now() - statSync(lock).mtimeMs > STALE_MS) rmdirSync(lock);
      } catch {
        // gone meanwhile
      }
      if (Date.now() - start > 30_000) throw new Error(`the fake gh's state stayed locked: ${lock}`);
      Atomics.wait(WAIT, 0, 0, 10);
    }
  }
  try {
    const state = JSON.parse(readFileSync(path, "utf8"));
    const next = change(state);
    if (next !== undefined) {
      writeFileSync(`${path}.${process.pid}.tmp`, `${JSON.stringify(next, null, 2)}\n`);
      renameSync(`${path}.${process.pid}.tmp`, path);
    }
    return next ?? state;
  } finally {
    rmdirSync(lock);
  }
}

/** Reads the state; a rename makes every read whole. */
export const readState = (path) => JSON.parse(readFileSync(path, "utf8"));
