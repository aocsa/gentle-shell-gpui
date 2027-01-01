// Side B: ours, gentle-shell-server with the app. Not built yet: the engine
// (T5 onwards) doesn't exist, so every entry point says so. It must offer the
// same driver as side A; DRIVER in `driver.mjs` lists each method and what it
// must do.
import { DRIVER } from "./driver.mjs";

export const NOT_BUILT = "side B is not built yet: gentle-shell-server has no Projects engine (T5 onwards)";

export const adapter = {
  side: "b",
  /** Neutral calls become native tool calls, one per action: `project_start_thread`, … */
  toCalls: () => {
    throw new Error(NOT_BUILT);
  },
};

/** What one new message says, as trace entries (see `entriesOfMessageA`). */
export function entriesOfMessage() {
  throw new Error(NOT_BUILT);
}

/** The news marks this side's prompts gave, for the `news-mark` rule. */
export const marksOf = () => {
  throw new Error(NOT_BUILT);
};

/** Host tool names → neutral actions, for the `tool-names` rule. */
export const TOOL_NAMES = {};

/** The worktree root of this side, for the `worktree-root` rule. */
export const worktreeRoot = (home) => `${home}/.gentle-projects`;

export async function open() {
  throw new Error(`${NOT_BUILT}. It must offer: ${Object.keys(DRIVER).join(", ")}`);
}
