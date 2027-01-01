// The scripted model both sides talk to: an OpenAI-compatible server on 127.0.0.1.
//
// A case gives one script per conversation. A conversation is found by a word in
// its first task: the script key `alpha` answers the conversation whose first
// user message holds `alpha:`; every other conversation is `main`, the
// orchestrator. Each request of a conversation takes its next step:
//
//   { say: "text" }                         a final answer
//   { call: { action, args } }              one tool call, in neutral words
//   { calls: [{ action, args }, ...] }      several in one turn
//   { fail: "message" }                     the model fails with that error
//   any step + { gate: "name" }             held until the driver opens the gate
//   any step + { mark: "name" }             the driver may wait for this request
//
// A script is a list of steps, taken in order, or `{ rules, otherwise }` for
// conversations whose turns a case can't count ahead (random sequences): each
// rule `{ when, step }` answers, once, the first request whose newest message
// of a person or a thread contains `when`; `otherwise` answers the rest.
//
// Neutral actions become the host's real tool calls through `adapter.toCalls`,
// so the timing is the case's and never a sleep. Requests that aren't a turn of
// an agent (a title, a compaction's summary) are answered with `aux` text and
// take no step. Every request body is kept, one JSON line each.
import { appendFileSync } from "node:fs";
import { createServer } from "node:http";

/** What a conversation says once its script ran out. */
export const RAN_OUT = "Nothing more to add.";

/** The text of a message's content, whatever its shape. */
export function textOf(content) {
  if (typeof content === "string") return content;
  if (!Array.isArray(content)) return "";
  return content.map((part) => (typeof part === "string" ? part : (part?.text ?? ""))).join("");
}

/** Which script answers a request: the first key named as `key:` in its first user message, else `main`. */
export function keyOf(body, keys) {
  const first = (body.messages ?? []).find((message) => message.role === "user");
  const text = first === undefined ? "" : textOf(first.content);
  const named = [...keys]
    .filter((key) => key !== "main")
    .sort((a, b) => b.length - a.length)
    .find((key) => new RegExp(`(^|[^\\w-])${key.replace(/[.*+?^${}()|[\]\\]/g, "\\$&")}:`).test(text));
  return named ?? "main";
}

/** The newest message that isn't the agent's own: what a rule is matched against. */
/** What a host adds of its own after a message, never the person's or an agent's words. */
export const HOST_NOTE = "[Harness note, not written by the human]";

const newest = (body) => {
  const last = (body.messages ?? []).findLast(
    (message) => (message.role === "user" || message.role === "tool") && !textOf(message.content).startsWith(HOST_NOTE),
  );
  return last === undefined ? "" : textOf(last.content);
};

/**
 * A summary for a compaction. It names the conversation's key, as its first
 * message did, so the conversation is still found by it once its history starts
 * with the summary.
 */
function auxText(body, keys, aux) {
  const text = (body.messages ?? []).filter((m) => m.role === "user").map((m) => textOf(m.content)).join("\n");
  const first = text.match(/\[User\]:([\s\S]*?)(\n\n\[|$)/)?.[1] ?? text;
  const key = keyOf({ messages: [{ role: "user", content: first }] }, keys);
  return key === "main" ? aux : `${aux} This is the ${key}: conversation.`;
}

/** The step a script gives request `index` of its conversation. */
function stepOf(script, index, body) {
  // A script that decides from the whole conversation (scripts/projects-real: the order reports come in is the host's).
  if (typeof script === "function") return script({ body, index, text: newest(body) }) ?? { say: RAN_OUT };
  if (Array.isArray(script)) return script[index] ?? { say: RAN_OUT };
  if (script === undefined) return { say: RAN_OUT };
  const text = newest(body);
  const rule = script.rules?.find((one) => !one.used && text.includes(one.when));
  if (rule !== undefined) {
    rule.used = true;
    return rule.step;
  }
  return typeof script.otherwise === "function" ? script.otherwise(text, index) : (script.otherwise ?? { say: RAN_OUT });
}

/** Whether a request is an agent's turn: it offers tools. Titles and summaries don't. */
export const isTurn = (body) => Array.isArray(body.tools) && body.tools.length > 0;

/**
 * Starts the server. `adapter` turns neutral calls into the host's tool calls
 * (`toCalls(calls, key, index) → [{ name, arguments }]`). `log` is the JSONL file
 * for request bodies; `port` 0 takes a free one.
 */
export async function startModelServer({ adapter, log, port = 0, aux = "A short summary." } = {}) {
  let scripts = {};
  const counts = new Map();
  const gates = new Set();
  const waiters = [];
  const marks = [];
  const held = new Map();
  const requests = [];
  const faults = [];

  const wake = () => {
    for (const waiter of [...waiters]) {
      if (waiter.ready()) {
        waiters.splice(waiters.indexOf(waiter), 1);
        waiter.done();
      }
    }
  };
  const until = (ready, what, ms) =>
    new Promise((done, fail) => {
      if (ready()) return done();
      const waiter = { ready, done: () => (clearTimeout(timer), done()) };
      const timer = setTimeout(() => {
        waiters.splice(waiters.indexOf(waiter), 1);
        fail(new Error(`timed out waiting for ${what}`));
      }, ms);
      waiters.push(waiter);
    });

  const answer = async (body, response) => {
    const turn = isTurn(body);
    const key = turn ? keyOf(body, Object.keys(scripts)) : "aux";
    const index = turn ? (counts.get(key) ?? 0) : 0;
    if (turn) counts.set(key, index + 1);
    const step = turn ? stepOf(scripts[key], index, body) : { say: auxText(body, Object.keys(scripts), aux) };
    const record = { n: requests.length, conv: key, index, at: Date.now(), body };
    if (process.env.AB_DEBUG) process.stderr.write(`model: ${key} #${index} ${JSON.stringify(step).slice(0, 120)}\n`);
    requests.push(record);
    if (log !== undefined) appendFileSync(log, `${JSON.stringify(record)}\n`);
    if (step.mark !== undefined) marks.push(step.mark);
    if (step.gate !== undefined && !gates.has(step.gate)) {
      // A host that gives up on a held request (a stop, a restart) frees its place at the gate.
      let gone = false;
      response.on("close", () => {
        if (!response.writableEnded) {
          gone = true;
          wake();
        }
      });
      held.set(step.gate, (held.get(step.gate) ?? 0) + 1);
      wake();
      await until(() => gone || gates.has(step.gate), `gate ${step.gate}`, 30 * 60_000);
      held.set(step.gate, held.get(step.gate) - 1);
      record.abandoned = gone;
      wake();
      if (gone) return;
    }
    wake();
    if (step.fail !== undefined) {
      response.writeHead(400, { "content-type": "application/json" });
      response.end(JSON.stringify({ error: { message: step.fail, type: "invalid_request_error" } }));
      return;
    }
    const calls = step.call !== undefined ? [step.call] : (step.calls ?? []);
    const tools = calls.length > 0 ? adapter.toCalls(calls, key, index, step) : [];
    const message =
      tools.length > 0
        ? {
            role: "assistant",
            content: null,
            tool_calls: tools.map((tool, at) => ({
              id: `call_${key}_${index}_${at}`,
              type: "function",
              function: { name: tool.name, arguments: JSON.stringify(tool.arguments) },
            })),
          }
        : { role: "assistant", content: step.say ?? RAN_OUT };
    const finish = tools.length > 0 ? "tool_calls" : "stop";
    // About four characters a token, so a host's sense of how full the context is holds.
    const prompt = Math.ceil(JSON.stringify(body.messages ?? []).length / 4);
    const usage = { prompt_tokens: prompt, completion_tokens: 5, total_tokens: prompt + 5 };
    const model = body.model ?? "mock";
    if (body.stream !== true) {
      response.writeHead(200, { "content-type": "application/json" });
      response.end(
        JSON.stringify({ id: `r${record.n}`, object: "chat.completion", created: 0, model, choices: [{ index: 0, message, finish_reason: finish }], usage }),
      );
      return;
    }
    response.writeHead(200, { "content-type": "text/event-stream", "cache-control": "no-cache" });
    const chunk = (delta, finish_reason = null, extra = {}) =>
      response.write(
        `data: ${JSON.stringify({ id: `r${record.n}`, object: "chat.completion.chunk", created: 0, model, choices: [{ index: 0, delta, finish_reason }], ...extra })}\n\n`,
      );
    chunk({ role: "assistant", content: "" });
    if (message.content) chunk({ content: message.content });
    for (const [at, call] of (message.tool_calls ?? []).entries()) chunk({ tool_calls: [{ index: at, ...call }] });
    chunk({}, finish, { usage });
    response.end("data: [DONE]\n\n");
  };

  const server = createServer((request, response) => {
    if (process.env.AB_DEBUG) process.stderr.write(`model: ${request.method} ${request.url}\n`);
    const path = new URL(request.url, "http://x").pathname.replace(/^\/v1/, "");
    if (request.method === "GET" && path === "/models") {
      response.writeHead(200, { "content-type": "application/json" });
      response.end(JSON.stringify({ object: "list", data: [{ id: "mock", object: "model", created: 0, owned_by: "ab" }] }));
      return;
    }
    if (request.method !== "POST" || path !== "/chat/completions") {
      faults.push(`asked for ${request.method} ${request.url}`);
      response.writeHead(404).end();
      return;
    }
    let raw = "";
    request.setEncoding("utf8");
    request.on("data", (part) => (raw += part));
    request.on("end", () => {
      let body;
      try {
        body = JSON.parse(raw);
      } catch {
        faults.push(`a body that isn't JSON: ${raw.slice(0, 200)}`);
        response.writeHead(400).end();
        return;
      }
      answer(body, response).catch((error) => {
        // A fault of the case's script: kept, so the run fails with it instead of the host seeing a provider error.
        faults.push(String(error?.stack ?? error));
        if (!response.headersSent) response.writeHead(500);
        response.end(String(error));
      });
    });
  });
  await new Promise((done) => server.listen(port, "127.0.0.1", done));
  const address = server.address();

  return {
    port: address.port,
    url: `http://127.0.0.1:${address.port}/v1`,
    /** A case's scripts, by conversation key; resets the counts. */
    load(next) {
      scripts = structuredClone(
        Object.fromEntries(Object.entries(next).map(([k, v]) => [k, typeof v === "function" ? null : typeof v?.otherwise === "function" ? { ...v, otherwise: undefined } : v])),
      );
      for (const [k, v] of Object.entries(next)) if (typeof v?.otherwise === "function") scripts[k].otherwise = v.otherwise;
      for (const [k, v] of Object.entries(next)) if (typeof v === "function") scripts[k] = v;
      counts.clear();
      gates.clear();
      marks.length = 0;
    },
    open(gate) {
      gates.add(gate);
      wake();
    },
    /** Shuts a gate again: later requests at it are held anew. */
    shut(gate) {
      gates.delete(gate);
    },
    /** Requests held at a gate right now. */
    holding: (gate) => held.get(gate) ?? 0,
    /** Waits until `count` requests are held at `gate`. */
    held: (gate, count = 1, ms = 120_000) => until(() => (held.get(gate) ?? 0) >= count, `${count} at gate ${gate}`, ms),
    /** Waits until a step with `mark` was requested `count` times. */
    reached: (mark, count = 1, ms = 120_000) =>
      until(() => marks.filter((one) => one === mark).length >= count, `mark ${mark}`, ms),
    /** Waits until the conversation `key` has made `count` requests. */
    asked: (key, count = 1, ms = 120_000) => until(() => (counts.get(key) ?? 0) >= count, `${count} requests of ${key}`, ms),
    /** Waits until nothing new was asked for `ms`. */
    quiet: async (ms = 1500, limit = 120_000) => {
      const start = Date.now();
      for (;;) {
        const before = requests.length;
        await new Promise((done) => setTimeout(done, ms));
        if (requests.length === before) return;
        if (Date.now() - start > limit) throw new Error("the model never went quiet");
      }
    },
    count: (key) => counts.get(key) ?? 0,
    /** Errors of the scripts themselves, which make a case fail. */
    faults: () => faults,
    requests: () => requests,
    close: () =>
      new Promise((done) => {
        for (const waiter of waiters) waiter.done();
        server.closeAllConnections?.();
        server.close(() => done());
      }),
  };
}
