// The driver interface both sides offer to the cases. `side-a.mjs` fulfils it
// on Pi Roam in Chromium; `side-b.mjs` must fulfil it on gentle-shell-server
// with the app. Every method is async. Thread names are the names the
// orchestrator gave; a project is named as created (left out: the current one).

export const DRIVER = {
  createProject: "(name, { folder? }) — the person makes a project on a folder; it becomes the current one",
  starters: "() → [text] — the ways to begin the empty chat offers",
  tell: "(text, { project? }) — the person writes to the orchestrator",
  write: "(thread, text) — the person writes in a thread",
  compact: "({ thread? }) — the person asks for a compaction of the orchestrator's conversation, or a thread's",
  answer: "(thread, choice, { where: 'panel'|'thread', expand=true, question? }) — answers the thread's open question",
  decline: "(thread) — declines the thread's open question",
  stop: "(thread) — the person's Stop of a thread",
  resolve: "(thread) — puts a thread away",
  reopen: "(thread) — brings a resolved thread back",
  search: "(query) → panel — the threads the search shows",
  setInstructions: "(text) — replaces the project's instructions",
  setMemory: "(text) — replaces the shared memory",
  context: "() → { instructions, memory, pinned:[{kind,name}], files:[{kind,name}] }",
  pin: "(name, pinned=true) — pins or unpins a listed file or artifact",
  removeFile: "(name) — takes a file off the project, the file stays",
  tick: "(machine, on=true) → bool — ticks a machine threads may run on; false when the tick can't change",
  machines: "() → [{ name, ticked, locked, note }]",
  addView: "() → bool — adds a custom view; false when none more can be added",
  views: "() → [name] — the custom views' tabs",
  until: "(test(panel), what, timeout?) → panel — waits until the panel satisfies test",
  panel: "() → { groups:[{group, threads:[{name,line,question,questions,unread,pulls,machine,quiet,stop}]}], badge, amber:[{project,needs}], artifacts }",
  chat: "() → [{ kind:'person'|'agent'|'handed'|'report'|'activity'|'other', names?, count?, outcome?, text? }] — everything a person sees in the orchestrator's conversation, in order",
  screenshot: "(path) — a PNG of the window as it is",
  restart: "({ kill=false }) — stops the server (kill: SIGKILL) and starts it again on the same data",
  use: "(project) — makes the named project the current one",
  closeWindow: "() — closes the app's window; the server and its agents go on",
  openWindow: "() — opens the window again at the current project",
  openThread: "(thread) — opens a thread, as a person reads it (its unread dot goes)",
  later: "(minutes) — moves the clock the panel reads by that much (B6)",
  card: "(thread) → { text, steps:[{stand:'done'|'now'|'next', text}] } — the thread's card",
  askedToReadFirst: "(thread) → bool — whether the panel asks to read a long question whole before an answer goes",
  moreQuestions: "(thread) — shows the rest of a thread's questions",
  makeProjectAgain: "() → { refused, reason } — tries to make the current project's session a project again",
  addMemoryLine: "(line) — adds a line at the end of the shared memory, as typed",
  addMachine: "({ name, port, user, trust(publicKey) }) — adds this machine again, over the harness's sshd, as a person adds an SSH host",
  setFollow: "(on) — turns 'Follow up on pull requests' on or off",
  pickArtifact: "(name) — shows an artifact in the open custom view",
  renameView: "(name, to)",
  removeView: "(name)",
  newChat: "(text) — a plain chat, no project, with a first message",
  adoptChat: "() — makes the current plain chat a project",
  renameChat: "(name) — renames the current plain chat, as a person does from its menu",
  threadChat: "(name) → [item] — everything a person sees in a thread's own conversation",
  setModel: "(label, effort?) — the person picks the orchestrator's model and effort",
  projects: "() → [name] — the Projects section's rows, top first",
  unlist: "(index) — takes the project at that row off the list",
  relist: "() — puts the first session of the tree back on the list",
  mainText: "() → text of the current session's conversation",
  close: "() — stops everything this side started",
};

/**
 * Also exported by each side module: `adapter` ({ side, toCalls(calls, key, index, step) → [{ name, arguments }] }),
 * `entriesOfMessage(to, message, record)` → trace entries, `marksOf(records)` → [news mark],
 * `TOOL_NAMES` { hostName: action }, `worktreeRoot(home)`, `open(run)` → driver.
 */
export const SIDE_EXPORTS = ["adapter", "entriesOfMessage", "marksOf", "TOOL_NAMES", "worktreeRoot", "open"];
