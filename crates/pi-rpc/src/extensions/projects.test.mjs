// The extension that gives a session of a project its tools, its part of the
// system prompt and its news, with the engine played by this test: alone, with
// a Pi that is only what it uses of one, and in the real Pi in RPC mode with a
// model that is a server of this test.
// `node --test crates/pi-rpc/src/extensions/projects.test.mjs`.
// The second part needs an installed gentle-pi (GENTLE_PI_DIR, else npm's) and
// is skipped without one.
import test from 'node:test';
import assert from 'node:assert/strict';
import { spawn } from 'node:child_process';
import { existsSync, mkdirSync, mkdtempSync, readdirSync, realpathSync, rmSync, writeFileSync } from 'node:fs';
import { createServer } from 'node:http';
import { homedir, tmpdir } from 'node:os';
import { delimiter, dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';

const EXTENSION = new URL('./projects.mjs', import.meta.url);
const CALL = 'gentle-projects:call';
const DELIVER = 'gentle-projects:deliver';
const RESULT = "That was from Projects. The tool's own result:";
const TOOLS = ['project_start_thread', 'project_message_thread', 'project_stop_thread', 'project_update_thread', 'project_threads', 'project_note',
  'project_add_files', 'project_show_artifact', 'project_remember', 'project_edit_memory', 'project_ask', 'project_make_worktree', 'project_remove_worktree'];
const THREAD_TOOLS = TOOLS.filter((name) => !['project_start_thread', 'project_stop_thread', 'project_update_thread'].includes(name));

const ok = (result = {}) => ({ ok: true, result });
const no = (error) => ({ ok: false, error });
const later = () => new Promise((resolve) => setImmediate(resolve));

async function until(is, what, ms = 60_000) {
  const late = Date.now() + ms;
  for (;;) {
    const found = await is();
    if (found) return found;
    if (Date.now() > late) assert.fail(`never: ${what}`);
    await new Promise((resolve) => setTimeout(resolve, 10));
  }
}

/** What the engine says to each `op` when a test says nothing else. */
const DEFAULTS = {
  hello: () => ok({ role: 'orchestrator', tools: TOOLS, off: [] }),
  begin: () => ok({ section: 'S1' }),
  news: () => ok({}),
  check: () => ok({}),
  ran: () => ok({}),
  tool: ({ tool }) => ok({ text: `did ${tool}` }),
  delivered: () => ok({}),
};

let loads = 0;
/** The extension in a Pi that is only what it uses of one. `engine[op]` answers
 * a call: an object is sent as JSON, a string as it is, `undefined` is what Pi
 * gives when the dialog timed out or was aborted. */
async function fake({ engine = {}, entries = [], active = ['read', 'bash', 'edit', 'subagent_run', 'orchestrator_plan'], env = { GENTLE_PROJECT: '1' }, start = true } = {}) {
  Object.assign(process.env, { GENTLE_PROJECT: '' }, env);
  const { default: extension } = await import(`${EXTENSION}?${loads += 1}`);
  const [hooks, tools, commands, sent, asked] = [new Map(), new Map(), new Map(), [], []];
  const state = { active: [...active] };
  const encode = (reply) => (reply === undefined || typeof reply === 'string' ? reply : JSON.stringify(reply));
  const context = {
    cwd: '/w',
    hasUI: true,
    isIdle: () => true,
    ui: {
      input: async (title, placeholder, options) => {
        const request = JSON.parse(placeholder);
        asked.push({ title, ...request, timeout: options?.timeout, signal: options?.signal });
        return encode(await (engine[request.op] ?? DEFAULTS[request.op])(request.args, options));
      },
    },
    sessionManager: { getEntries: () => entries, getBranch: () => entries, getSessionId: () => 's1' },
  };
  extension({
    on: (event, run) => hooks.set(event, [...(hooks.get(event) ?? []), run]),
    registerTool: (tool) => tools.set(tool.name, tool),
    registerCommand: (name, { handler }) => commands.set(name, (args) => handler(args, context)),
    sendMessage: (message, options) => sent.push({ message, options }),
    appendEntry: (customType, data) => entries.push({ type: 'custom', customType, data }),
    getActiveTools: () => [...state.active],
    setActiveTools: (names) => { state.active = [...names]; },
  });
  const emit = async (event, more = {}, own = context) => {
    let last;
    for (const run of hooks.get(event) ?? []) last = await run({ type: event, ...more }, own);
    return last;
  };
  /** A run's start: the options Pi builds the system prompt from. */
  const begin = async (options = {}) => {
    const systemPromptOptions = { sections: {}, selectedTools: [], ...options };
    await emit('before_agent_start', { messageType: 'user', prompt: 'hi', systemPromptOptions });
    return systemPromptOptions;
  };
  const call = (name, input, { signal, id = 'c1' } = {}) => tools.get(name).execute(id, input, signal, undefined, context);
  const ops = (op) => asked.filter((request) => request.op === op);
  if (start) {
    await emit('session_start', { reason: 'startup' });
    await until(() => ops('hello').length, 'hello');
    await later();
  }
  return { hooks, tools, commands, sent, asked, ops, state, entries, emit, begin, call, context };
}

test('a session of no project has none of it', async () => {
  const pi = await fake({ env: { GENTLE_PROJECT: '' }, start: false });
  assert.deepEqual([pi.tools.size, pi.hooks.size, pi.commands.size], [0, 0, 0]);
});

test('every call goes to the engine as a dialog of its own, with a time limit', async () => {
  const pi = await fake();
  const [hello] = pi.ops('hello');
  assert.deepEqual([hello.title, hello.v, hello.args], [CALL, 1, {}]);
  assert.ok(hello.timeout > 0 && hello.timeout <= 60_000);
  await pi.begin();
  assert.ok(pi.asked.every(({ timeout }) => timeout > 0), 'each call has a limit');
});

test('hello is not awaited at the start, and switches on the tools of the role', async () => {
  let answer;
  const held = new Promise((resolve) => { answer = resolve; });
  const pi = await fake({ start: false, engine: { hello: () => held } });
  assert.deepEqual([...pi.tools.keys()].sort(), [...TOOLS].sort());
  assert.ok(pi.tools.get('project_note').defaultActive === false, 'none before the engine says the role');
  // Pi reads the answer only after session_start: awaiting it would hang.
  await pi.emit('session_start', { reason: 'startup' });
  assert.equal(pi.ops('hello').length, 1);
  answer(ok({ role: 'thread', tools: THREAD_TOOLS, off: ['subagent_*'] }));
  await until(() => pi.state.active.includes('project_note'), 'the tools');
  assert.deepEqual(pi.state.active.sort(), ['bash', 'edit', 'orchestrator_plan', 'read', ...THREAD_TOOLS].sort());
});

test('off switches tools off again after another extension switches them on, and keeps the rest', async () => {
  const pi = await fake({ engine: { hello: () => ok({ role: 'orchestrator', tools: TOOLS, off: ['subagent_*', 'orchestrator_*'] }) } });
  assert.deepEqual(pi.state.active.sort(), ['bash', 'edit', 'read', ...TOOLS].sort());
  pi.state.active = [...pi.state.active.filter((name) => name !== 'project_note'), 'subagent_run', 'intercom_read'];
  await pi.begin();
  assert.deepEqual(pi.state.active.sort(), ['bash', 'edit', 'intercom_read', 'read', ...TOOLS].sort());
  pi.state.active.push('orchestrator_plan');
  await pi.emit('turn_end', { toolResults: [] });
  assert.equal(pi.state.active.includes('orchestrator_plan'), false, 'also between turns');
});

test('a role without a tool has it off', async () => {
  const pi = await fake({ engine: { hello: () => ok({ role: 'thread', tools: ['project_note'], off: [] }) } });
  assert.deepEqual(pi.state.active.filter((name) => name.startsWith('project_')), ['project_note']);
});

test('hello that fails is asked again at the next run', async () => {
  let fails = true;
  const pi = await fake({ engine: { hello: () => (fails ? no('not yet') : ok({ role: 'thread', tools: ['project_note'], off: [] })) } });
  assert.equal(pi.state.active.includes('project_note'), false);
  fails = false;
  await pi.begin();
  assert.deepEqual([pi.ops('hello').length, pi.state.active.includes('project_note')], [2, true]);
});

test('the section stays the same bytes from run to run, as the engine gives it', async () => {
  let section = 'S1\nwith lines';
  const pi = await fake({ engine: { begin: () => ok({ section }) } });
  const first = await pi.begin();
  assert.equal(first.sections.project, 'S1\nwith lines');
  assert.equal((await pi.begin()).sections.project, 'S1\nwith lines');
  section = 'S2';
  assert.equal((await pi.begin()).sections.project, 'S2');
});

test('another extension that forces the whole prompt still carries the section', async () => {
  const pi = await fake();
  const options = await pi.begin({ forceSystemPrompt: 'Forced.' });
  assert.equal(options.forceSystemPrompt, 'Forced.\n\n<project>\nS1\n</project>');
  assert.equal(options.sections.project, 'S1');
});

test('begin is fresh at a first run, after a compaction, a new, switched or forked session and a branch change', async () => {
  const pi = await fake();
  const fresh = async () => { await pi.begin(); return pi.ops('begin').at(-1).args.fresh; };
  assert.equal(await fresh(), true, 'no section yet');
  assert.equal(await fresh(), false);
  pi.entries.push({ type: 'compaction', summary: 's' });
  await pi.emit('session_compact', { reason: 'threshold' });
  assert.equal(await fresh(), true, 'compaction');
  assert.equal(await fresh(), false);
  for (const reason of ['new', 'resume', 'fork']) {
    await pi.emit('session_start', { reason });
    assert.equal(await fresh(), true, reason);
    assert.equal(await fresh(), false);
  }
  await pi.emit('session_tree', { newLeafId: 'x' });
  assert.equal(await fresh(), true, 'branch');
  await pi.emit('session_start', { reason: 'reload' });
  assert.equal(await fresh(), false, 'a reload is the same conversation');
});

test('a restarted session with a section since its last compaction is not fresh', async () => {
  const entries = [{ type: 'compaction' }, { type: 'custom', customType: 'gentle-projects.begun', data: {} }];
  const pi = await fake({ entries });
  await pi.begin();
  assert.equal(pi.ops('begin')[0].args.fresh, false);
  const old = await fake({ entries: [{ type: 'custom', customType: 'gentle-projects.begun', data: {} }, { type: 'compaction' }] });
  await old.begin();
  assert.equal(old.ops('begin')[0].args.fresh, true, 'its section is older than the compaction');
});

test('news of begin goes in unseen, before the message that starts the run', async () => {
  const pi = await fake({ engine: { begin: () => ok({ section: 'S1', news: '[Projects k] N0' }) } });
  await pi.begin();
  assert.deepEqual(pi.sent, [{ message: { customType: 'gentle-projects.news', content: '[Projects k] N0', display: false }, options: { triggerTurn: false } }]);
});

test('a run still starts when begin fails, with the section it had', async () => {
  let reply = ok({ section: 'S1' });
  const pi = await fake({ engine: { begin: () => reply } });
  await pi.begin();
  for (const bad of [no('down'), undefined, 'nonsense', ok({ section: 5 }), { ok: true }]) {
    reply = bad;
    assert.equal((await pi.begin()).sections.project, 'S1', JSON.stringify(bad));
    assert.equal(pi.ops('begin').at(-1).args.fresh, false);
  }
  reply = ok({ section: 'S1' });
  await pi.emit('session_compact', {});
  reply = no('down');
  await pi.begin();
  reply = ok({ section: 'S1' });
  await pi.begin();
  assert.equal(pi.ops('begin').at(-1).args.fresh, true, 'a failed fresh begin is fresh again');
});

test('a restarted session whose engine fails keeps the section of its transcript', async () => {
  const entries = [
    { type: 'message', message: { role: 'system', content: '', sections: { preamble: 'P', project: '<project>\nOLD\n</project>' } } },
    { type: 'message', message: { role: 'system', content: '', sections: { project: '<project>\nKEPT\n</project>' } } },
  ];
  const pi = await fake({ entries, engine: { begin: () => no('down') } });
  assert.equal((await pi.begin()).sections.project, 'KEPT');
  const compacted = await fake({ engine: { begin: () => undefined }, entries: [
    { type: 'compaction', systemMessage: { role: 'system', content: '', sections: { project: '<project>\nCHECKPOINT\n</project>' } } }] });
  assert.equal((await compacted.begin()).sections.project, 'CHECKPOINT');
  const none = await fake({ engine: { begin: () => undefined } });
  assert.equal('project' in (await none.begin()).sections, false);
});

test('news for a message is added unseen before it, and nothing when there is none', async () => {
  let text = '[Projects k] N1';
  const pi = await fake({ engine: { news: () => ok(text ? { text } : {}) } });
  for (const streamingBehavior of [undefined, 'steer', 'followUp']) {
    pi.sent.length = 0;
    const result = await pi.emit('input', { text: 'hello', source: 'rpc', streamingBehavior });
    assert.notEqual(result?.action, 'handled');
    assert.deepEqual(pi.sent, [{ message: { customType: 'gentle-projects.news', content: text, display: false }, options: { triggerTurn: false } }]);
    assert.deepEqual(pi.ops('news').at(-1).args, { at: 'message' });
  }
  text = undefined;
  pi.sent.length = 0;
  await pi.emit('input', { text: 'hello', source: 'rpc' });
  assert.deepEqual(pi.sent, []);
});

test('a message goes on when news fails', async () => {
  for (const reply of [no('down'), undefined, '{', ok({ text: 3 })]) {
    const pi = await fake({ engine: { news: () => reply } });
    const result = await pi.emit('input', { text: 'hello', source: 'rpc' });
    assert.notEqual(result?.action, 'handled');
    assert.deepEqual(pi.sent, []);
  }
});

const result = (toolName, text, more = {}) => ({ toolName, toolCallId: 'c1', input: {}, content: [{ type: 'text', text }], isError: false, ...more });

test('news for a tool stands inside its result, ahead of its own content', async () => {
  const pi = await fake({ engine: { news: () => ok({ text: '[Projects k] N2' }) } });
  const patch = await pi.emit('tool_result', result('read', 'file text', { content: [{ type: 'text', text: 'file text' }, { type: 'image', data: 'x', mimeType: 'image/png' }] }));
  assert.deepEqual(patch.content, [{ type: 'text', text: '[Projects k] N2' }, { type: 'text', text: RESULT }, { type: 'text', text: 'file text' }, { type: 'image', data: 'x', mimeType: 'image/png' }]);
  assert.deepEqual(pi.ops('news')[0].args, { at: 'tool' });
});

test('a result without news stays as it is', async () => {
  const pi = await fake();
  assert.equal(await pi.emit('tool_result', result('read', 'file text')), undefined);
  const failing = await fake({ engine: { news: () => no('down') } });
  assert.equal(await failing.emit('tool_result', result('read', 'file text')), undefined);
});

test('parallel results ask one after another, so news goes into one only', async () => {
  let given = false;
  let open = 0;
  let most = 0;
  const pi = await fake({ engine: { news: async () => {
    open += 1;
    most = Math.max(most, open);
    await new Promise((resolve) => setTimeout(resolve, 20));
    open -= 1;
    if (given) return ok({});
    given = true;
    return ok({ text: '[Projects k] N3' });
  } } });
  const patches = await Promise.all(['a', 'b', 'c'].map((text) => pi.emit('tool_result', result('read', text))));
  assert.equal(most, 1);
  assert.equal(patches.filter(Boolean).length, 1);
});

test('a thread tells the engine what bash ran; an orchestrator does not', async () => {
  const thread = await fake({ engine: { hello: () => ok({ role: 'thread', tools: THREAD_TOOLS, off: [] }) } });
  await thread.emit('tool_result', result('bash', 'https://github.com/o/r/pull/1', { input: { command: 'gh pr create' } }));
  await thread.emit('tool_result', result('read', 'x'));
  assert.deepEqual(thread.ops('ran').map(({ args }) => args), [{ command: 'gh pr create', output: 'https://github.com/o/r/pull/1' }]);
  const main = await fake();
  await main.emit('tool_result', result('bash', 'out', { input: { command: 'ls' } }));
  assert.deepEqual(main.ops('ran'), []);
});

test('check refuses with the engine\'s reason', async () => {
  const pi = await fake({ engine: { check: ({ tool }) => ok(tool === 'project_start_thread' ? { block: 'no waiting' } : {}) } });
  const input = { name: 'A', task: 't', wait: true };
  assert.deepEqual(await pi.emit('tool_call', { toolName: 'project_start_thread', toolCallId: 'c1', input }), { block: true, reason: 'no waiting' });
  assert.deepEqual(pi.ops('check')[0].args, { tool: 'project_start_thread', input });
  assert.equal(await pi.emit('tool_call', { toolName: 'read', toolCallId: 'c2', input: { path: 'f' } }), undefined);
});

test('check moves a call into the thread\'s own folder, and no call slips out of it when the engine fails', async () => {
  let reply = ok({ input: { command: "cd '/w/fix' && make" } });
  const pi = await fake({ engine: { check: () => reply } });
  const input = { command: 'make', timeout: 5 };
  assert.equal(await pi.emit('tool_call', { toolName: 'bash', toolCallId: 'c1', input }), undefined);
  assert.deepEqual(input, { command: "cd '/w/fix' && make", timeout: 5 });
  reply = no('the engine is down');
  const blocked = await pi.emit('tool_call', { toolName: 'bash', toolCallId: 'c2', input: { command: 'make' } });
  assert.deepEqual(blocked, { block: true, reason: 'the engine is down' });
  reply = ok({ input: 'cd' });
  assert.equal((await pi.emit('tool_call', { toolName: 'bash', toolCallId: 'c3', input: { command: 'make' } }))?.block, true);
});

test('check that fails blocks project tools and lets a look through', async () => {
  for (const reply of [no('the engine is down'), undefined, 'nonsense', ok({ block: 7 })]) {
    const pi = await fake({ engine: { check: () => reply } });
    const blocked = await pi.emit('tool_call', { toolName: 'project_note', toolCallId: 'c1', input: { line: 'x' } });
    assert.equal(blocked?.block, true, JSON.stringify(reply));
    assert.match(blocked.reason, reply?.error ? /^the engine is down$/ : /^projects: /);
    assert.equal(await pi.emit('tool_call', { toolName: 'read', toolCallId: 'c2', input: { path: '/w/a.txt' } }), undefined);
  }
});

// A call that isn't checked would work in the person's own copy.
test('check that fails blocks what can change a file, for an orchestrator, a thread and before the role is known', async () => {
  const roles = {
    orchestrator: {},
    thread: { hello: () => ok({ role: 'thread', tools: THREAD_TOOLS, off: [] }) },
    unknown: { hello: () => no('the engine is down') },
  };
  for (const [who, engine] of Object.entries(roles)) {
    for (const reply of [no('the engine is down'), undefined]) {
      const pi = await fake({ engine: { ...engine, check: () => reply } });
      for (const toolName of ['bash', 'bash_background', 'edit', 'write']) {
        const blocked = await pi.emit('tool_call', { toolName, toolCallId: 'c1', input: { path: '/w/a.txt', command: 'ls' } });
        assert.equal(blocked?.block, true, `${who} ${toolName} ${JSON.stringify(reply)}`);
      }
      assert.equal(await pi.emit('tool_call', { toolName: 'read', toolCallId: 'c2', input: { path: '/w/a.txt' } }), undefined, who);
    }
  }
});

test('the worktree tool says where its answer tells what the worktree starts from', async () => {
  const pi = await fake();
  const { description } = pi.tools.get('project_make_worktree');
  assert.match(description, /You work in that folder from your next tool call on, an orchestrator until its run ends/);
  assert.match(description, /the branch and commit it starts from, and the uncommitted changes of the repository's own folder, none of which it holds/);
});

test('a project tool passes the call on and gives the engine\'s text', async () => {
  const pi = await fake();
  const input = { line: 'Testing', steps: ['a', 'b'], done: 1 };
  const stop = new AbortController();
  assert.deepEqual(await pi.call('project_note', input, { signal: stop.signal, id: 'call-9' }), { content: [{ type: 'text', text: 'did project_note' }], details: {} });
  const [asked] = pi.ops('tool');
  assert.deepEqual(asked.args, { tool: 'project_note', input, call: 'call-9' });
  assert.ok(asked.timeout > 0);
  assert.equal(asked.signal.aborted, false);
  stop.abort();
  assert.equal(asked.signal.aborted, true, 'the call\'s own signal ends the wait');
});

test('a project tool says why when the engine fails', async () => {
  for (const [reply, why] of [[no('no thread "B"'), /^Error: no thread "B"$/], [undefined, /^Error: projects: .*didn't answer/], ['{', /^Error: projects: .*can't be read/], [ok({}), /^Error: projects: .*can't be read/]]) {
    const pi = await fake({ engine: { tool: () => reply } });
    await assert.rejects(pi.call('project_threads', {}), why);
  }
});

test('the tools have the inputs of the contract and the limits of the original', async () => {
  const pi = await fake();
  const shape = (name) => {
    const { properties, required = [] } = pi.tools.get(name).parameters;
    return Object.keys(properties).map((key) => (required.includes(key) ? key : `${key}?`));
  };
  assert.deepEqual(Object.fromEntries(TOOLS.map((name) => [name, shape(name)])), {
    project_start_thread: ['name', 'task', 'model?', 'machine?', 'folder?', 'wait?'],
    project_message_thread: ['to', 'message', 'wait?'],
    project_stop_thread: ['name', 'archive?'],
    project_update_thread: ['name', 'new_name?', 'model?', 'machine?', 'folder?'],
    project_threads: ['archived?'],
    project_note: ['line?', 'status?', 'pull_request?', 'steps?', 'done?'],
    project_add_files: ['paths'],
    project_show_artifact: ['artifact'],
    project_remember: ['line'],
    project_edit_memory: ['old', 'new'],
    project_ask: ['question', 'choices?', 'why?'],
    project_make_worktree: ['repo', 'branch'],
    project_remove_worktree: ['folder'],
  });
  const note = pi.tools.get('project_note').parameters.properties;
  assert.deepEqual([note.line.maxLength, note.status.enum, note.steps.maxItems, note.steps.items.maxLength, note.done.maximum, note.pull_request.maxLength],
    [160, ['ready', 'waiting'], 10, 80, 10, 300]);
  assert.equal(pi.tools.get('project_add_files').parameters.properties.paths.maxItems, 50);
  assert.equal(pi.tools.get('project_remember').parameters.properties.line.maxLength, 1000);
  assert.equal(pi.tools.get('project_make_worktree').parameters.properties.branch.maxLength, 120);
  assert.match(pi.tools.get('project_note').description, /at most 160 characters/);
  for (const name of TOOLS) assert.ok(pi.tools.get(name).description.length > 40, name);
});

const delivery = (id, more = {}) => ({ id, kind: 'report', from: 'Tests', text: `Report ${id}`, outcome: 'answered', when: 'followUp', ...more });
const added = (entries, id) => entries.push({ type: 'custom_message', customType: 'gentle-projects', content: `Report ${id}`, display: true, details: { id } });

test('a delivery is added with its id, and confirmed once it is in the conversation', async () => {
  const pi = await fake();
  await pi.commands.get(DELIVER)(JSON.stringify(delivery('d1', { when: 'steer' })));
  assert.deepEqual(pi.sent, [{ message: { customType: 'gentle-projects', content: 'Report d1', display: true, details: { id: 'd1', kind: 'report', from: 'Tests', outcome: 'answered' } },
    options: { triggerTurn: true, deliverAs: 'steer' } }]);
  assert.deepEqual(pi.ops('delivered'), [], 'not before it is in the conversation');
  added(pi.entries, 'd1');
  await pi.emit('message_end', { message: { role: 'custom', customType: 'gentle-projects', details: { id: 'd1' } } });
  await until(() => pi.ops('delivered').length, 'delivered');
  assert.deepEqual(pi.ops('delivered').map(({ args }) => args), [{ id: 'd1' }]);
});

test('a delivery keeps the session it comes from, and one without it goes in as well', async () => {
  const pi = await fake();
  const one = { kind: 'report', from: 'Docs', text: 'done', outcome: 'answered', when: 'steer' };
  await pi.commands.get(DELIVER)(JSON.stringify({ ...one, id: 'd1', session: 's-7' }));
  await pi.commands.get(DELIVER)(JSON.stringify({ ...one, id: 'd2' }));
  await pi.commands.get(DELIVER)(JSON.stringify({ ...one, id: 'd3', session: 7 }));
  assert.deepEqual(pi.sent.map(({ message }) => [message.details.id, message.details.session]), [['d1', 's-7'], ['d2', undefined]]);
});

test('a delivery already in the conversation is only confirmed, and one on its way is not added again', async () => {
  const pi = await fake();
  added(pi.entries, 'd1');
  await pi.commands.get(DELIVER)(JSON.stringify(delivery('d1')));
  assert.deepEqual([pi.sent, pi.ops('delivered').map(({ args }) => args)], [[], [{ id: 'd1' }]]);
  await pi.commands.get(DELIVER)(JSON.stringify(delivery('d2')));
  await pi.commands.get(DELIVER)(JSON.stringify(delivery('d2')));
  assert.equal(pi.sent.length, 1);
});

test('deliveries that come together all arrive, in order', async () => {
  const pi = await fake();
  await Promise.all(['d1', 'd2', 'd3'].map((id) => pi.commands.get(DELIVER)(JSON.stringify(delivery(id)))));
  assert.deepEqual(pi.sent.map(({ message }) => message.details.id), ['d1', 'd2', 'd3']);
  for (const id of ['d1', 'd2', 'd3']) added(pi.entries, id);
  await pi.emit('agent_settled', {});
  await until(() => pi.ops('delivered').length === 3, 'all confirmed');
  assert.deepEqual(pi.ops('delivered').map(({ args }) => args.id), ['d1', 'd2', 'd3']);
});

test('a delivery with turn false goes in without starting a run, and is confirmed', async () => {
  const pi = await fake();
  await pi.commands.get(DELIVER)(JSON.stringify(delivery('h1', { kind: 'heard', turn: false })));
  assert.deepEqual(pi.sent.map(({ options }) => options), [{ triggerTurn: false, deliverAs: 'followUp' }]);
  added(pi.entries, 'h1');
  await pi.emit('message_end', { message: { role: 'custom', customType: 'gentle-projects', details: { id: 'h1' } } });
  await until(() => pi.ops('delivered').length, 'delivered');
  assert.deepEqual(pi.ops('delivered').map(({ args }) => args), [{ id: 'h1' }]);
});

test('one that starts no turn waits for those before it, and those after it wait until it is in', async () => {
  const pi = await fake();
  const deliver = (id, more) => pi.commands.get(DELIVER)(JSON.stringify(delivery(id, more)));
  const land = async (id) => {
    added(pi.entries, id);
    await pi.emit('message_end', { message: { role: 'custom', customType: 'gentle-projects', details: { id } } });
    await later();
  };
  await deliver('t1', { kind: 'task' });
  await deliver('h2', { kind: 'heard', turn: false });
  await deliver('r3', { turn: true });
  await deliver('h2', { kind: 'heard', turn: false });
  assert.deepEqual(pi.sent.map(({ message }) => message.details.id), ['t1'], 'Pi would add h2 at the end of the turn, before t1');
  await land('t1');
  assert.deepEqual(pi.sent.map(({ message }) => message.details.id), ['t1', 'h2'], 'r3 would go before h2');
  await land('h2');
  assert.deepEqual(pi.sent.map(({ message, options }) => [message.details.id, options.triggerTurn]), [['t1', true], ['h2', false], ['r3', true]]);
  await land('r3');
  await until(() => pi.ops('delivered').length === 3, 'all confirmed');
  assert.deepEqual(pi.ops('delivered').map(({ args }) => args.id), ['t1', 'h2', 'r3']);
});

test('news from before the section was written anew reaches the model no more', async () => {
  let mark = 'aa11';
  const pi = await fake({ engine: { begin: () => ok({ section: `News always begins with [Projects ${mark}]: so` }) } });
  const news = (of, text) => ({ role: 'custom', customType: 'gentle-projects.news', content: `[Projects ${of}] ${text}`, display: false });
  const result = (...parts) => ({ role: 'toolResult', toolName: 'bash', content: parts.map((text) => ({ type: 'text', text })) });
  const parted = (of) => result(`[Projects ${of}] old`, "That was from Projects. The tool's own result:", 'out');
  const quoted = result('[Projects zz] a file says so', 'more');
  const report = { role: 'custom', customType: 'gentle-projects', content: '[Projects aa11] quoted', details: { id: 'd1' } };
  const messages = [news('aa11', 'one'), { role: 'user', content: 'hi' }, parted('aa11'), quoted, report];
  await pi.begin();
  assert.equal(await pi.emit('context', { messages }), undefined, 'nothing to change while the mark holds');
  mark = 'bb22';
  await pi.begin();
  const left = await pi.emit('context', { messages: [...messages, news('bb22', 'two'), parted('bb22')] });
  assert.deepEqual(left.messages, [{ role: 'user', content: 'hi' }, result('out'), quoted, report, news('bb22', 'two'), parted('bb22')]);
});

test('a question goes to the engine and its answer comes as a delivery', async () => {
  const pi = await fake({ engine: { tool: () => ok({ text: '{"question":"q-1"}' }) } });
  const input = { question: 'Ship it?', choices: ['Yes', 'No'] };
  assert.deepEqual((await pi.call('project_ask', input)).content, [{ type: 'text', text: '{"question":"q-1"}' }]);
  const { properties, required } = pi.tools.get('project_ask').parameters;
  assert.deepEqual(required, ['question']);
  assert.deepEqual([properties.question.maxLength, properties.choices.minItems, properties.choices.maxItems, properties.choices.items.maxLength], [4000, 2, 10, 400]);
  await pi.commands.get(DELIVER)(JSON.stringify({ id: 'a1', kind: 'answer', from: 'Projects', text: 'Yes', when: 'steer', turn: true }));
  assert.equal(pi.sent.at(-1).message.details.kind, 'answer');
});

test('a delivery that cannot be read is not added', async () => {
  const pi = await fake();
  for (const bad of ['{', '{}', JSON.stringify(delivery('d1', { when: 'later' })), JSON.stringify(delivery('d1', { turn: 'no' })), JSON.stringify(delivery('', {})), JSON.stringify(delivery('d1', { text: 4 }))]) {
    await pi.commands.get(DELIVER)(bad);
  }
  assert.deepEqual(pi.sent, []);
});

// The real Pi: what its model received.

const PI = [process.env.GENTLE_PI_DIR, join(dirname(dirname(process.execPath)), 'lib', 'node_modules', 'gentle-pi'),
  join(homedir(), '.npm-global', 'lib', 'node_modules', 'gentle-pi'), join(homedir(), '.local', 'lib', 'node_modules', 'gentle-pi')]
  .filter(Boolean).map((dir) => join(dir, 'node_modules', '.bin', 'pi')).filter(existsSync).map((bin) => realpathSync(bin)).find((file) => file.endsWith('.js'));
const real = { skip: PI ? false : "no Pi here: it needs gentle-pi's node_modules/.bin/pi (set GENTLE_PI_DIR)", timeout: 120_000 };

/** The text of a message as the model got it. */
const said = ({ content }) => (typeof content === 'string' ? content : (content ?? []).map((part) => part.text ?? '').join('\n'));
const systemOf = (messages) => messages.filter(({ role }) => role === 'system' || role === 'developer').map(said).join('\n');

/** A model that does what the person's last message says: `CALL name {json}`
 * calls a tool, `CALLS [[name, {json}], …]` several at once, `SLOW` answers when
 * the test lets it; else, and after any tool, it says `done`. */
async function model(t) {
  const bodies = [];
  const held = [];
  const server = createServer(async (request, response) => {
    let body = '';
    try {
      for await (const piece of request) body += piece;
    } catch {
      return;
    }
    const parsed = JSON.parse(body || '{}');
    bodies.push(parsed);
    const messages = parsed.messages ?? [];
    const last = messages.at(-1);
    const text = last?.role === 'user' ? said(last) : '';
    const say = (delta, finish_reason = null) => response.write(`data: ${JSON.stringify({ id: 'x', object: 'chat.completion.chunk', created: 1, model: 'm', choices: [{ index: 0, delta, finish_reason }] })}\n\n`);
    if (text.startsWith('SLOW')) await new Promise((resolve) => held.push(resolve));
    response.writeHead(200, { 'content-type': 'text/event-stream' });
    const one = text.match(/^CALL (\S+) (.*)$/s);
    const calls = one ? [[one[1], JSON.parse(one[2])]] : text.startsWith('CALLS ') ? JSON.parse(text.slice(6)) : [];
    if (calls.length) {
      say({ role: 'assistant', tool_calls: calls.map(([name, args], index) => ({ index, id: `c${bodies.length}_${index}`, type: 'function', function: { name, arguments: JSON.stringify(args) } })) });
      say({}, 'tool_calls');
    } else {
      say({ role: 'assistant', content: 'done' });
      say({}, 'stop');
    }
    response.end('data: [DONE]\n\n');
  });
  await new Promise((resolve) => server.listen(0, '127.0.0.1', resolve));
  t.after(() => { for (const release of held) release(); server.closeAllConnections(); server.close(); });
  return { url: `http://127.0.0.1:${server.address().port}/v1`, bodies, held };
}

function folder(t) {
  const dir = realpathSync(mkdtempSync(join(tmpdir(), 'projects-')));
  t.after(() => rmSync(dir, { recursive: true, force: true, maxRetries: 10 }));
  for (const sub of ['work', 'home/agent', 'sessions']) mkdirSync(join(dir, sub), { recursive: true });
  return dir;
}

/** The real Pi with this extension, in a folder of its own, whose engine is
 * `engine(request)`: what it returns is the answer, none leaves it unanswered. */
async function pi(t, { dir, server, engine, session }) {
  writeFileSync(join(dir, 'home', 'agent', 'models.json'), JSON.stringify({
    providers: { mock: { baseUrl: server.url, api: 'openai-completions', apiKey: 'none', models: [{ id: 'm' }] } } }));
  const args = [PI, '--mode', 'rpc', '--no-extensions', '--no-skills', '--no-prompt-templates', '--no-context-files', '--offline',
    '--session-dir', join(dir, 'sessions'), '--model', 'mock/m', '--extension', fileURLToPath(EXTENSION), ...(session ? ['--session', session] : [])];
  const home = join(dir, 'home');
  const child = spawn(process.execPath, args, { cwd: join(dir, 'work'), env: {
    PATH: [dirname(process.execPath), '/usr/bin', '/bin'].join(delimiter), HOME: home, USERPROFILE: home, TMPDIR: dir, TEMP: dir, TMP: dir,
    PI_CODING_AGENT_DIR: join(home, 'agent'), PI_OFFLINE: '1', GENTLE_PROJECT: '1' } });
  let gone = false;
  const exited = new Promise((resolve) => child.on('exit', () => { gone = true; resolve(); }));
  const [seen, calls] = [[], []];
  let [rest, stderr] = ['', ''];
  child.stderr.setEncoding('utf8').on('data', (text) => { stderr += text; });
  const send = (record) => child.stdin.write(`${JSON.stringify(record)}\n`);
  child.stdout.setEncoding('utf8').on('data', (text) => {
    const lines = (rest + text).split('\n');
    rest = lines.pop();
    for (const line of lines.filter((one) => one.startsWith('{'))) {
      const record = JSON.parse(line);
      seen.push(record);
      if (record.type !== 'extension_ui_request' || record.title !== CALL) continue;
      const request = JSON.parse(record.placeholder);
      calls.push(request);
      const reply = (engine[request.op] ?? DEFAULTS[request.op])(request.args);
      if (reply !== undefined) send({ type: 'extension_ui_response', id: record.id, value: typeof reply === 'string' ? reply : JSON.stringify(reply) });
    }
  });
  const end = async () => {
    child.stdin.end();
    const late = setTimeout(() => child.kill('SIGKILL'), 20_000);
    await exited;
    clearTimeout(late);
  };
  t.after(end);
  const trace = () => `${JSON.stringify(seen.slice(-20)).slice(-4000)}\n${stderr}`;
  const wait = (is, what) => until(() => {
    if (gone) throw new Error(`Pi ended before: ${what}`);
    return is();
  }, what).catch((error) => { throw new Error(`${error.message}\n${trace()}`); });
  let prompts = 0;
  /** Sends a prompt and waits for the end of what it started. */
  const prompt = async (message, more = {}) => {
    const id = `p${prompts += 1}`;
    const settled = seen.filter(({ type }) => type === 'agent_settled').length;
    send({ type: 'prompt', id, message, ...more });
    const { data } = await wait(() => seen.find((record) => record.type === 'response' && record.id === id), `the answer to ${message}`);
    if (data?.disposition === 'started') await wait(() => seen.filter(({ type }) => type === 'agent_settled').length > settled, `the end of ${message}`);
    return data?.disposition;
  };
  const ops = (op) => calls.filter((request) => request.op === op);
  return { child, send, seen, calls, ops, prompt, wait, end, stderr: () => stderr };
}

/** The only session file in `dir`. */
const sessionFile = (dir) => readdirSync(join(dir, 'sessions'), { recursive: true }).filter((name) => String(name).endsWith('.jsonl')).map((name) => join(dir, 'sessions', String(name)))[0];
const requestWith = (server, text) => server.bodies.find(({ messages }) => said(messages.at(-1) ?? {}) === text);

test('in Pi the section stays the same bytes, also resumed, and news stands before a message and inside a tool\'s result', real, async (t) => {
  const dir = folder(t);
  const server = await model(t);
  let news = { message: ['[Projects k] N1'], tool: ['[Projects k] N2'] };
  const engine = {
    begin: () => ok({ section: 'S1 of the project' }),
    news: ({ at }) => ok(news[at].length ? { text: news[at].shift() } : {}),
  };
  const first = await pi(t, { dir, server, engine });
  assert.equal(await first.prompt('hello'), 'started');
  const [hello] = server.bodies;
  assert.match(systemOf(hello.messages), /<project>\nS1 of the project\n<\/project>/);
  assert.deepEqual(hello.messages.slice(-2).map(said), ['[Projects k] N1', 'hello'], 'news right before the message');
  assert.deepEqual(first.ops('begin').map(({ args }) => args.fresh), [true]);
  // All the tools of an orchestrator reach the model.
  assert.deepEqual(TOOLS.filter((name) => !hello.tools.some((tool) => tool.function.name === name)), []);

  await first.prompt(`CALL project_note ${JSON.stringify({ line: 'Working' })}`);
  const after = server.bodies.at(-1);
  const tool = after.messages.at(-1);
  assert.equal(tool.role, 'tool');
  const text = said(tool);
  assert.ok(text.indexOf('[Projects k] N2') === 0 && text.indexOf(RESULT) > 0 && text.indexOf('did project_note') > text.indexOf(RESULT), text);
  assert.deepEqual(first.ops('tool').map(({ args }) => [args.tool, args.input]), [['project_note', { line: 'Working' }]]);
  // Later requests repeat what was said: the news is saved.
  news = { message: [], tool: ['[Projects k] N3'] };
  await first.prompt(`CALLS ${JSON.stringify([['project_threads', {}], ['project_threads', { archived: true }]])}`);
  const both = server.bodies.at(-1).messages.filter(({ role }) => role === 'tool').slice(-2).map(said);
  assert.equal(both.filter((one) => one.includes('[Projects k] N3')).length, 1, 'news in one of the parallel results');
  const last = server.bodies.at(-1).messages;
  assert.ok(last.some((message) => said(message) === '[Projects k] N1'), 'the news of a message stays');
  assert.ok(last.some((message) => said(message).startsWith('[Projects k] N2')), 'the news of a tool stays');
  assert.deepEqual(new Set(server.bodies.map(({ messages }) => systemOf(messages))).size, 1, 'the same prompt in every request');
  assert.deepEqual(first.ops('begin').map(({ args }) => args.fresh), [true, false, false]);
  assert.ok(first.seen.every((record) => !(record.type === 'message_end' && record.message?.customType === 'gentle-projects.news' && record.message.display)), 'news is hidden');
  await first.end();

  // Resumed: the engine says the same, then fails: the bytes stay.
  const file = sessionFile(dir);
  let fails = false;
  const again = await pi(t, { dir, server, session: file, engine: { begin: () => (fails ? no('down') : ok({ section: 'S1 of the project' })) } });
  await again.prompt('again');
  fails = true;
  await again.prompt('and again');
  assert.deepEqual(again.ops('begin').map(({ args }) => args.fresh), [false, false]);
  const systems = server.bodies.map(({ messages }) => systemOf(messages));
  assert.equal(systems.at(-1), systems[0]);
  assert.equal(systems.at(-2), systems[0]);
});

test('in Pi deliveries arrive once, all of them, idle and while it works, and news stands before a steered message', real, async (t) => {
  const dir = folder(t);
  const server = await model(t);
  const news = [];
  const pi1 = await pi(t, { dir, server, engine: { news: ({ at }) => ok(at === 'message' && news.length ? { text: news.shift() } : {}) } });
  const deliver = (one) => `/${DELIVER} ${JSON.stringify(one)}`;
  const delivered = (id) => pi1.ops('delivered').filter(({ args }) => args.id === id).length;

  assert.equal(await pi1.prompt(deliver(delivery('d1'))), 'handled');
  await pi1.wait(() => delivered('d1') === 1, 'd1 confirmed');
  await pi1.wait(() => requestWith(server, 'Report d1'), 'd1 reached the model');
  await pi1.wait(() => pi1.seen.some(({ type }) => type === 'agent_settled'), 'its run ended');
  const count = server.bodies.length;
  await pi1.prompt(deliver(delivery('d1')));
  await pi1.wait(() => delivered('d1') === 2, 'd1 confirmed again');
  assert.equal(server.bodies.length, count, 'not added again');

  // Two at once.
  const settled = pi1.seen.filter(({ type }) => type === 'agent_settled').length;
  pi1.send({ type: 'prompt', id: 'x2', message: deliver(delivery('d2')) });
  pi1.send({ type: 'prompt', id: 'x3', message: deliver(delivery('d3', { when: 'steer' })) });
  await pi1.wait(() => delivered('d2') && delivered('d3'), 'both confirmed');
  await pi1.wait(() => pi1.seen.filter(({ type }) => type === 'agent_settled').length > settled, 'their run ended');
  const everything = server.bodies.at(-1).messages.map(said);
  assert.ok(everything.includes('Report d2') && everything.includes('Report d3'), JSON.stringify(everything));

  // While it works: a steered message with news, and a delivery.
  pi1.send({ type: 'prompt', id: 'slow', message: 'SLOW' });
  await pi1.wait(() => server.held.length, 'the slow request');
  news.push('[Projects k] N4');
  pi1.send({ type: 'prompt', id: 'st', message: 'STEERED', streamingBehavior: 'steer' });
  await pi1.wait(() => pi1.seen.find(({ type, id }) => type === 'response' && id === 'st'), 'the steer queued');
  pi1.send({ type: 'prompt', id: 'd4', message: deliver(delivery('d4', { when: 'steer' })) });
  await pi1.wait(() => pi1.seen.find(({ type, id }) => type === 'response' && id === 'd4'), 'd4 taken');
  const before = pi1.seen.filter(({ type }) => type === 'agent_settled').length;
  server.held.shift()();
  await pi1.wait(() => pi1.seen.filter(({ type }) => type === 'agent_settled').length > before, 'the end of the work');
  await pi1.wait(() => delivered('d4'), 'd4 confirmed');
  const steered = requestWith(server, 'STEERED');
  assert.ok(steered, 'the steered message reached the model');
  assert.deepEqual(steered.messages.slice(-2).map(said), ['[Projects k] N4', 'STEERED'], 'news right before it, in the same request');
  assert.ok(server.bodies.at(-1).messages.some((message) => said(message) === 'Report d4'));
  assert.equal(server.bodies.at(-1).messages.filter((message) => said(message) === 'Report d1').length, 1, 'd1 once');
});

test('in Pi a delivery with turn false waits in the conversation, in order, and starts no run of its own', real, async (t) => {
  const dir = folder(t);
  const server = await model(t);
  const pi1 = await pi(t, { dir, server, engine: {} });
  const deliver = (one) => `/${DELIVER} ${JSON.stringify(one)}`;
  const delivered = (id) => pi1.ops('delivered').some(({ args }) => args.id === id);
  const lastIs = (text) => server.bodies.some(({ messages }) => said(messages.at(-1) ?? {}) === text);

  // Idle: it goes in and nothing runs; the report after it starts the run.
  assert.equal(await pi1.prompt(deliver(delivery('h1', { kind: 'heard', turn: false }))), 'handled');
  await pi1.wait(() => delivered('h1'), 'h1 confirmed');
  assert.equal(server.bodies.length, 0, 'no run');
  await pi1.prompt(deliver(delivery('r1')));
  await pi1.wait(() => requestWith(server, 'Report r1'), 'the report');
  assert.deepEqual(requestWith(server, 'Report r1').messages.slice(-2).map(said), ['Report h1', 'Report r1']);

  // While it works: a task, then the quoted part, then the report.
  await pi1.wait(() => pi1.seen.some(({ type }) => type === 'agent_settled'), 'the first run ended');
  pi1.send({ type: 'prompt', id: 'slow', message: 'SLOW' });
  await pi1.wait(() => server.held.length, 'the slow request');
  const before = pi1.seen.filter(({ type }) => type === 'agent_settled').length;
  for (const one of [delivery('t5', { kind: 'task' }), delivery('h6', { kind: 'heard', turn: false }), delivery('r7')]) {
    pi1.send({ type: 'prompt', id: one.id, message: deliver(one) });
    await pi1.wait(() => pi1.seen.find(({ type, id }) => type === 'response' && id === one.id), `${one.id} taken`);
  }
  server.held.shift()();
  await pi1.wait(() => ['t5', 'h6', 'r7'].every(delivered), 'all confirmed');
  await pi1.wait(() => pi1.seen.filter(({ type }) => type === 'agent_settled').length > before && requestWith(server, 'Report r7'), 'the end of the work');
  const order = server.bodies.at(-1).messages.map(said).filter((text) => /^Report (t5|h6|r7)$/.test(text));
  assert.deepEqual(order, ['Report t5', 'Report h6', 'Report r7']);
  assert.deepEqual(requestWith(server, 'Report r7').messages.slice(-2).map(said), ['Report h6', 'Report r7'], 'right before the report');
  assert.equal(lastIs('Report h6') || lastIs('Report h1'), false, 'never answered on its own');
});

test('in Pi refusals and failures of the engine reach the model, other tools go on, and off tools are gone', real, async (t) => {
  const dir = folder(t);
  writeFileSync(join(dir, 'work', 'f.txt'), 'the file');
  const server = await model(t);
  const reply = { begin: ok({ section: 'S1' }) };
  const pi1 = await pi(t, { dir, server, engine: {
    hello: () => ok({ role: 'orchestrator', tools: TOOLS.filter((name) => name !== 'project_make_worktree'), off: ['write', 'edi*'] }),
    begin: () => reply.begin,
    check: ({ tool }) => ({ project_start_thread: ok({ block: 'NO WAITING' }), project_note: 'nonsense', read: no('down') }[tool] ?? ok({})),
    tool: ({ tool }) => (tool === 'project_threads' ? no('THREADS DOWN') : ok({ text: `did ${tool}` })),
  } });
  await pi1.prompt('hello');
  const names = server.bodies[0].tools.map((tool) => tool.function.name);
  assert.deepEqual([names.includes('write'), names.includes('edit'), names.includes('read'), names.includes('project_make_worktree'), names.includes('project_note')],
    [false, false, true, false, true]);
  const lastTool = () => said(server.bodies.at(-1).messages.at(-1));
  await pi1.prompt(`CALL project_start_thread ${JSON.stringify({ name: 'A', task: 't', wait: true })}`);
  assert.match(lastTool(), /NO WAITING/);
  assert.deepEqual(pi1.ops('tool'), [], 'a refused call never runs');
  await pi1.prompt(`CALL project_note ${JSON.stringify({ line: 'x' })}`);
  assert.match(lastTool(), /projects: .*can't be read/);
  await pi1.prompt(`CALL read ${JSON.stringify({ path: 'f.txt' })}`);
  assert.match(lastTool(), /the file/);
  await pi1.prompt('CALL project_threads {}');
  assert.match(lastTool(), /THREADS DOWN/);
  reply.begin = no('down');
  await pi1.prompt('still there');
  assert.match(systemOf(server.bodies.at(-1).messages), /<project>\nS1\n<\/project>/);
});
