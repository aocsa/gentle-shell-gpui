// Gives a Gentle Shell session of a project what its agent needs of it: the
// project's tools, its part of the system prompt, news of what changed, and the
// deliveries (tasks, reports) the engine sends it. It decides nothing: each call
// goes to the engine, which runs in the server that started this session
// (crates/server/src/projects/, contract in docs/projects.md), and its answers
// are put where Pi wants them.
// The engine is asked through a dialog that Pi writes on stdout, whose title the
// server keeps for itself: it knows from the session who asks.
// Ported from pi-roam-projects 0.9.1 (MIT, Ben Vinegar): the wording of its
// tools, and where news stands (`src/agents/told.ts`).
// Written by the server at each start: changes made here are lost.

/** The title of the dialog that carries a call to the engine. */
const CALL = 'gentle-projects:call';
/** With a delivery's JSON after it: the engine sends one. */
const DELIVER = 'gentle-projects:deliver';
/** The custom type of a delivery, with its id in `details`. */
const DELIVERY = 'gentle-projects';
/** The custom type of news, which only the model reads. */
const NEWS = 'gentle-projects.news';
/** The entry that says a section was written since the last compaction. */
const BEGUN = 'gentle-projects.begun';
/** The section of the system prompt, as Pi writes it: `<project>…</project>`. */
const SECTION = 'project';
/** What news begins with; the section names the mark of the day. */
const MARK = /\[Projects [0-9A-Za-z]+\]/;
/** What parts news from a tool's own result. */
const RESULT = "That was from Projects. The tool's own result:";
/** The most a hook waits for the engine: a run, a message or a call waits for it. */
const CALL_MS = 30_000;
/** The most a tool waits: making a worktree can clone a repository first. */
const TOOL_MS = 600_000;
const ROLES = ['orchestrator', 'thread'];
const KINDS = ['task', 'heard', 'report', 'pull', 'answer'];
const WHEN = ['steer', 'followUp'];

// The limits of the original's contract.
const NOTE_MAX = 160;
const STEP_MAX = 80;
const STEPS_MAX = 10;
const FILES_AT_ONCE = 50;
const MEMORY_LINE_MAX = 1_000;
const QUESTION_MAX = 4_000;
const CHOICE_MAX = 400;
const CHOICES_MAX = 10;
const PULL_PATTERN = 'https://github\\.com/[A-Za-z0-9_.-]+/[A-Za-z0-9_.-]+/pull/[0-9]+';
const BRANCH_PATTERN = '^[A-Za-z0-9][A-Za-z0-9._-]*(/[A-Za-z0-9][A-Za-z0-9._-]*)*$';

const text = (description, more = {}) => ({ type: 'string', description, ...more });
const flag = (description) => ({ type: 'boolean', description });
const object = (properties, required = []) => ({ type: 'object', properties, required, additionalProperties: false });
const WAIT = flag('Refused, whatever other tools do: an orchestrator never waits for a thread, because the person\'s messages would wait too.');
const WHERE = {
  model: text('The model it runs with, as `provider/id`. Left out: the project\'s.', { minLength: 1 }),
  machine: text('The machine it works on, by name. Left out: the project\'s own.', { minLength: 1 }),
  folder: text('The full path of the folder it works in there.', { minLength: 1 }),
};

/** Each tool the engine can give a role, as the model sees it. */
const TOOLS = [
  {
    name: 'project_start_thread',
    description: 'Starts a thread: an agent of its own that works on `task` while you go on, and whose report reaches you as a message when its run ends. `name` is the title people read: a short phrase such as "Test narrow terminals", never a slug. Give the task everything it needs: the aim, the limits, the relevant files and what to report back. A thread doesn\'t see this conversation.',
    parameters: object({
      name: text('The title people read.', { minLength: 1, maxLength: 120 }),
      task: text('Everything the thread needs to know to do its work.', { minLength: 1 }),
      ...WHERE,
      wait: WAIT,
    }, ['name', 'task']),
  },
  {
    name: 'project_message_thread',
    description: 'Writes `message` to thread `to`, by its name, for follow-up work on its subject: it reads it at once, also while it works, and its answer reaches you as its next report. A thread writes only to `main`, the orchestrator.',
    parameters: object({
      to: text('The thread\'s name, or `main`.', { minLength: 1 }),
      message: text('What you write to it.', { minLength: 1 }),
      wait: WAIT,
    }, ['to', 'message']),
  },
  {
    name: 'project_stop_thread',
    description: 'Stops the run of thread `name`. Once its work is finished and nothing is open, give `archive: true` too: that resolves it, and the person can still read it.',
    parameters: object({
      name: text('The thread\'s name.', { minLength: 1 }),
      archive: flag('Also resolves it.'),
    }, ['name']),
  },
  {
    name: 'project_update_thread',
    description: 'Renames thread `name`, or changes its model, its machine or its folder, from its next run on.',
    parameters: object({
      name: text('The thread\'s name.', { minLength: 1 }),
      new_name: text('Its new title.', { minLength: 1, maxLength: 120 }),
      ...WHERE,
    }, ['name']),
  },
  {
    name: 'project_threads',
    description: 'Lists the project\'s threads: each one\'s group (such as needs you, ready, working or resolved), the line it shows the person, and its last answer. `archived: true` lists the resolved ones too.',
    parameters: object({ archived: flag('Also the resolved threads.') }),
  },
  {
    name: 'project_note',
    description: `Sets the line your thread shows in the person's list of threads: one plain sentence, at most ${NOTE_MAX} characters. \`status\` when your work rests: \`ready\` once there is a result for the person to look at, \`waiting\` while it waits for another thread or something outside; left out, none. \`pull_request\` is the GitHub address of one you opened or work on. The line and status replace those before. \`steps\` is your plan, in order, a few words each; \`done\` how many of them, from the first, are finished. Either stays until given again, so \`{ done: 2 }\` alone is a whole call.`,
    parameters: object({
      line: text('Where the work stands, in one plain sentence.', { minLength: 1, maxLength: NOTE_MAX }),
      status: { type: 'string', enum: ['ready', 'waiting'] },
      pull_request: text('The address of a pull request on GitHub.', { maxLength: 300, pattern: `^${PULL_PATTERN}$` }),
      steps: { type: 'array', items: { type: 'string', minLength: 1, maxLength: STEP_MAX }, minItems: 1, maxItems: STEPS_MAX },
      done: { type: 'integer', minimum: 0, maximum: STEPS_MAX },
    }),
  },
  {
    name: 'project_add_files',
    description: 'Adds files or folders to the project, where the person sees and opens them (the Project panel\'s Threads and Context tabs). `paths` are full paths on the machine you work on. The files stay where they are, so keep them: a deleted one shows as missing.',
    parameters: object({ paths: { type: 'array', items: { type: 'string', minLength: 1 }, minItems: 1, maxItems: FILES_AT_ONCE } }, ['paths']),
  },
  {
    name: 'project_show_artifact',
    description: 'Shows an artifact of this session, by its id, in a tab of its own in the Project panel, a custom view: in the first one still empty, else in a new one. An artifact that has a tab already keeps it. For what the person asked to have there, never for everything you make.',
    parameters: object({ artifact: text('The artifact\'s id.', { minLength: 1, maxLength: 200 }) }, ['artifact']),
  },
  {
    name: 'project_remember',
    description: 'Adds one line to the project\'s shared memory, which the orchestrator and every thread read: a decision, a requirement, a pitfall. Say it on one line, so that it stands alone.',
    parameters: object({ line: text('The line.', { minLength: 1, maxLength: MEMORY_LINE_MAX }) }, ['line']),
  },
  {
    name: 'project_edit_memory',
    description: 'Corrects the project\'s shared memory: replaces `old`, which must occur exactly once in it, by `new` (empty: drops it). Leave out the bar your prompt has before each line.',
    parameters: object({ old: text('The text to replace.', { minLength: 1 }), new: text('What replaces it.') }, ['old', 'new']),
  },
  {
    name: 'project_ask',
    description: 'Asks the person something only they can decide. The call answers at once: end your turn then, and their answer, or that they decline, comes to you as a message. Ask one thing at a time, in words that stand alone, since they may read it in a list and not in this conversation. `choices` are short answers to pick from; they can always write their own. `why` says in a sentence what hangs on it.',
    parameters: object({
      question: text('What you ask.', { minLength: 1, maxLength: QUESTION_MAX }),
      choices: { type: 'array', items: { type: 'string', minLength: 1, maxLength: CHOICE_MAX }, minItems: 2, maxItems: CHOICES_MAX },
      why: text('What hangs on the answer.', { minLength: 1, maxLength: CHOICE_MAX }),
    }, ['question']),
  },
  {
    name: 'project_make_worktree',
    description: 'Makes a git worktree on the machine you work on: a new branch from the remote\'s default branch, in a folder of its own. You work in that folder from your next tool call on, an orchestrator until its run ends. The answer names it, the branch and commit it starts from, and the uncommitted changes of the repository\'s own folder, none of which it holds. `repo` is a folder in the repository, or its GitHub address, which is cloned there once. `fresh: false`: the remote couldn\'t be reached, so it starts from what was last fetched.',
    parameters: object({
      repo: text('A folder in the repository, or its GitHub address.', { minLength: 1 }),
      branch: text('The new branch.', { minLength: 1, maxLength: 120, pattern: BRANCH_PATTERN }),
    }, ['repo', 'branch']),
  },
  {
    name: 'project_remove_worktree',
    description: 'Removes a worktree made for a thread, once its work is merged or dropped. Refused while it holds uncommitted changes, or files git ignores that no install or build makes again; its branch stays. A thread then works in the repository\'s own folder, an orchestrator in its own.',
    parameters: object({ folder: text('The worktree\'s folder.', { minLength: 1 }) }, ['folder']),
  },
];
const OURS = new Set(TOOLS.map(({ name }) => name));
/** The tools that can change a file, so never run unchecked. */
const CHANGING = ['bash', 'bash_background', 'monitor', 'edit', 'write'];

/** What the agent reads when the engine gives no answer it can use. */
const unanswered = (op) => `projects: Gentle Shell didn't answer (${op}). Try again in a moment, and tell the person if it goes on.`;
const unreadable = (op) => `projects: Gentle Shell's answer (${op}) can't be read. Tell the person.`;

/** What each answer must be; anything else can't be read. */
const SHAPES = {
  hello: ({ role, tools, off }) => ROLES.includes(role) && strings(tools) && strings(off),
  begin: ({ section, news }) => typeof section === 'string' && optional(news),
  news: ({ text }) => optional(text),
  check: ({ block, input }) => optional(block) && (input === undefined || (typeof input === 'object' && input !== null && !Array.isArray(input))),
  tool: ({ text }) => typeof text === 'string',
  ran: () => true,
  delivered: () => true,
};
const strings = (list) => Array.isArray(list) && list.every((one) => typeof one === 'string');
const optional = (value) => value === undefined || typeof value === 'string';

/** `*` stands for any text, in a pattern of tools. */
const matcher = (pattern) => new RegExp(`^${pattern.split('*').map((part) => part.replace(/[.+?^${}()|[\]\\]/g, '\\$&')).join('.*')}$`);

/** The text the model reads of a tool's result. */
const textOf = (content) => (content ?? []).filter(({ type }) => type === 'text').map(({ text: one }) => one).join('\n');

/** A message's text, given as a string or in parts. */
const textIn = (content) => (typeof content === 'string' ? content : textOf(content));

export default function projects(pi) {
  // A session that belongs to no project has none of this.
  if (process.env.GENTLE_PROJECT !== '1') return;
  let session; // the context of the last event
  let role; // what hello said
  let hello; // its answer, on its way
  let fresh = false; // the section must be written anew
  let section; // the last the engine gave
  let telling = Promise.resolve(); // news is asked for one call after another
  let confirming = Promise.resolve();
  const sent = new Set(); // deliveries added by this runtime, not yet confirmed
  const quiet = new Set(); // those of them that start no turn
  const held = []; // deliveries that wait for those before them, in order
  let moved = false; // the engine has put a call into a folder of the thread's own
  const runtime = new AbortController();

  /** Calls `op` of the engine: its result, or an error the agent can read. */
  async function call(op, args, { context = session, signal, timeout = CALL_MS } = {}) {
    const ui = context?.ui;
    if (!ui?.input || runtime.signal.aborted) throw new Error(unanswered(op));
    const ended = signal ? AbortSignal.any([signal, runtime.signal]) : runtime.signal;
    let value;
    try {
      value = await ui.input(CALL, JSON.stringify({ v: 1, op, args }), { timeout, signal: ended });
    } catch {
      throw new Error(unanswered(op));
    }
    if (typeof value !== 'string') throw new Error(unanswered(op));
    let answer;
    try { answer = JSON.parse(value); } catch { throw new Error(unreadable(op)); }
    if (answer?.ok === false && typeof answer.error === 'string') throw new Error(answer.error);
    const { result } = answer ?? {};
    if (answer?.ok !== true || typeof result !== 'object' || result === null || !SHAPES[op](result)) throw new Error(unreadable(op));
    return result;
  }

  /** What hello says, asked again after it failed. Never throws. */
  function greeted() {
    hello ??= call('hello', {}).then((said) => { role = said; return said; }, () => { hello = undefined; });
    return hello;
  }

  /** The role's tools on, those of the other role and those `off` says off; the
   * others' tools as they are. Also after another extension changed them. */
  function applyTools() {
    if (!role) return;
    const mine = new Set(role.tools.filter((name) => OURS.has(name)));
    const off = role.off.map(matcher);
    const active = pi.getActiveTools();
    const next = [...new Set([...active.filter((name) => !(OURS.has(name) && !mine.has(name)) && !off.some((pattern) => pattern.test(name))), ...mine])];
    if (next.length !== active.length || next.some((name, index) => name !== active[index])) pi.setActiveTools(next);
  }

  /** Whether the engine wrote a section since the last compaction of this branch. */
  function begunHere(context) {
    const entries = context.sessionManager?.getBranch?.() ?? [];
    const compacted = entries.findLastIndex(({ type }) => type === 'compaction');
    return entries.slice(compacted + 1).some(({ type, customType }) => type === 'custom' && customType === BEGUN);
  }

  /** The section the conversation has, as its system messages replay it. */
  function sectionOfTranscript(context) {
    let found;
    for (const entry of context.sessionManager?.getBranch?.() ?? []) {
      const sections = entry.type === 'compaction' ? entry.systemMessage?.sections
        : entry.type === 'message' && entry.message?.role === 'system' ? entry.message.sections : undefined;
      if (sections && SECTION in sections) found = sections[SECTION];
    }
    const wrapped = /^<project>\n([\s\S]*)\n<\/project>$/.exec(found ?? '');
    return wrapped?.[1];
  }

  /** Hidden news, saved in the conversation: while idle it goes in now, else
   * at the end of the turn or the start of the run, in either case before the
   * message that caused it. */
  function tell(news) {
    if (news) pi.sendMessage({ customType: NEWS, content: news, display: false }, { triggerTurn: false });
  }

  /** The news since the agent was last told, one call after another: two that
   * ask at once never both get the same news. */
  function news(at, context) {
    const asked = telling.then(() => call('news', { at }, { context, signal: context?.signal }));
    telling = asked.catch(() => {});
    return asked.then(({ text: said }) => said, () => undefined);
  }

  /** The ids of the deliveries in the conversation. */
  const landed = () => new Set((session?.sessionManager.getEntries() ?? []).flatMap((entry) => (isDelivery(entry) ? [entry.details.id] : [])));

  /** Whether `delivery` can go to Pi now without changing the order. Pi keeps
   * one that starts no turn apart from its queues while the agent works (it is
   * saved at the end of the turn), so it waits for those sent before it, and
   * those after it wait until it is in. */
  function free({ turn }, ids = landed()) {
    const out = [...sent].filter((id) => !ids.has(id));
    return turn ? out.every((id) => !quiet.has(id)) : out.length === 0;
  }

  function send({ id, kind, from, sender, text: said, outcome, when, turn }) {
    sent.add(id);
    if (!turn) quiet.add(id);
    pi.sendMessage({ customType: DELIVERY, content: said, display: true, details: { id, kind, from, ...(sender && { session: sender }), outcome } }, { triggerTurn: turn, deliverAs: when });
    // Added at once while idle.
    confirmSoon();
  }

  /** Sends the held deliveries whose turn has come, in order. */
  function release() {
    while (held.length && free(held[0])) send(held.shift());
  }

  /** Confirms what is in the conversation by now, in order. */
  function confirm() {
    release();
    confirming = confirming.then(async () => {
      if (!sent.size || !session) return;
      const ids = landed();
      for (const id of [...sent]) {
        if (!ids.has(id)) continue;
        sent.delete(id);
        quiet.delete(id);
        // The engine sends it again when it doesn't hear this.
        await call('delivered', { id }).catch(() => {});
      }
    });
    return confirming;
  }
  // Pi saves a message right after the extensions heard of it.
  const confirmSoon = () => { setImmediate(confirm); };

  for (const tool of TOOLS) {
    pi.registerTool({
      ...tool,
      label: tool.name,
      // Until the engine says the role.
      defaultActive: false,
      async execute(id, input, signal, _onUpdate, context) {
        const { text: said } = await call('tool', { tool: tool.name, input, call: id }, { context, signal, timeout: TOOL_MS });
        return { content: [{ type: 'text', text: said }], details: {} };
      },
    });
  }

  pi.registerCommand(DELIVER, {
    description: 'Used by Gentle Shell: a task or a report for this agent',
    handler: async (args, context) => {
      session = context;
      let delivery;
      try { delivery = JSON.parse(args); } catch { return; }
      const { id, kind, from, session: sender, text: said, outcome, when, turn = true } = delivery ?? {};
      if (typeof id !== 'string' || !id || !KINDS.includes(kind) || typeof from !== 'string' || !optional(sender) || typeof said !== 'string' || !WHEN.includes(when) || typeof turn !== 'boolean') return;
      const ids = landed();
      if (ids.has(id)) {
        await call('delivered', { id }, { context }).catch(() => {});
        return;
      }
      // On its way: confirmed once it is in.
      if (sent.has(id) || held.some((one) => one.id === id)) return;
      const one = { id, kind, from, sender, text: said, outcome, when, turn };
      if (held.length || !free(one, ids)) held.push(one);
      else send(one);
    },
  });

  pi.on('session_start', ({ reason }, context) => {
    session = context;
    // Another conversation than the one the engine told.
    if (['new', 'resume', 'fork'].includes(reason)) fresh = true;
    // Pi reads the answer only once the session has started: not awaited.
    greeted().then(applyTools);
  });
  pi.on('session_compact', () => { fresh = true; });
  pi.on('session_tree', () => { fresh = true; });

  pi.on('before_agent_start', async ({ systemPromptOptions: options }, context) => {
    session = context;
    await greeted();
    applyTools();
    const anew = fresh || !begunHere(context);
    try {
      const begun = await call('begin', { fresh: anew }, { context });
      section = begun.section;
      if (anew) pi.appendEntry(BEGUN, {});
      fresh = false;
      tell(begun.news);
    } catch {
      // The run starts with the section it had, never without it: Pi would take
      // it out, and put it back later with other bytes.
      fresh ||= anew;
      section ??= sectionOfTranscript(context);
    }
    if (section === undefined || !options) return;
    options.sections[SECTION] = section;
    // Another extension replaced the whole prompt: it carries the section too.
    const wrapped = `<${SECTION}>\n${section}\n</${SECTION}>`;
    if (options.forceSystemPrompt !== undefined && !options.forceSystemPrompt.includes(wrapped)) options.forceSystemPrompt += `\n\n${wrapped}`;
  });
  // News from before the section was written anew is in that section, and its
  // mark is of no use any more: the original takes it out as well. Until then
  // nothing changes here, so that the provider's cache holds.
  pi.on('context', ({ messages }) => {
    const mark = MARK.exec(section ?? '')?.[0];
    if (!mark) return;
    const old = (said) => MARK.exec(said)?.index === 0 && !said.startsWith(mark);
    let changed = false;
    const left = messages.flatMap((message) => {
      if (message.role === 'custom' && message.customType === NEWS && old(textIn(message.content))) {
        changed = true;
        return [];
      }
      const [news, parting, ...own] = message.role === 'toolResult' && Array.isArray(message.content) ? message.content : [];
      if (parting?.text !== RESULT || !old(news?.text ?? '')) return [message];
      changed = true;
      return [{ ...message, content: own }];
    });
    if (changed) return { messages: left };
  });
  // Another extension may have switched a tool on again in the turn.
  pi.on('turn_end', () => { applyTools(); });

  // Before the message is added: while idle Pi adds this first, and while it
  // works it adds this at the end of the turn, before the queued message.
  pi.on('input', async (_event, context) => {
    session = context;
    tell(await news('message', context));
  });

  pi.on('tool_call', async ({ toolName, input }, context) => {
    try {
      const { block, input: changed } = await call('check', { tool: toolName, input }, { context, signal: context.signal });
      if (block !== undefined) return { block: true, reason: block };
      if (changed) {
        moved = true;
        Object.assign(input, changed);
      }
    } catch ({ message }) {
      // Nothing of a project goes through unchecked, nor anything of a thread
      // with a folder of its own: it would work in the person's. Nor what can
      // change a file, whoever calls it: without the engine's word it isn't
      // known whether the agent has a folder of its own, and it could change
      // the person's copy. A look goes on.
      if (moved || CHANGING.includes(toolName) || OURS.has(toolName)) return { block: true, reason: message };
    }
  });

  pi.on('tool_result', async ({ toolName, input, content, structuredContent }, context) => {
    session = context;
    if (toolName === 'bash' && role?.role === 'thread') {
      await call('ran', { command: String(input?.command ?? ''), output: textOf(content) }, { context, signal: context.signal }).catch(() => {});
    }
    const said = await news('tool', context);
    if (!said) return;
    const parts = [{ type: 'text', text: said }, { type: 'text', text: RESULT }, ...(content ?? [])];
    return structuredContent === undefined ? { content: parts } : { content: parts, structuredContent };
  });

  pi.on('message_end', ({ message }) => { if (message?.role === 'custom' && message.customType === DELIVERY) confirmSoon(); });
  pi.on('agent_settled', confirmSoon);
  pi.on('session_shutdown', () => { runtime.abort(); });
}

const isDelivery = (entry) => entry.type === 'custom_message' && entry.customType === DELIVERY && typeof entry.details?.id === 'string';
