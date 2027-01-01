// Tests for the scripted model. Run with `node --test scripts/projects-ab/`.
import assert from "node:assert/strict";
import { mkdtempSync, readFileSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { after, test } from "node:test";
import { keyOf, RAN_OUT, startModelServer } from "./model-server.mjs";

const made = [];
after(() => made.forEach((dir) => rmSync(dir, { recursive: true, force: true })));

const adapter = { toCalls: (calls) => calls.map((call) => ({ name: `tool_${call.action}`, arguments: call.args })) };
const TOOLS = [{ type: "function", function: { name: "tool_x", parameters: {} } }];
const user = (text) => ({ role: "user", content: [{ type: "text", text }] });

/** Posts a chat completion and reads the whole answer: its text, tool calls and finish. */
async function ask(server, messages, { stream = true, tools = TOOLS } = {}) {
  const response = await fetch(`${server.url}/chat/completions`, {
    method: "POST",
    headers: { "content-type": "application/json" },
    body: JSON.stringify({ model: "mock", stream, messages, ...(tools ? { tools } : {}) }),
  });
  if (!stream || response.status !== 200) return { status: response.status, body: await response.json() };
  const text = await response.text();
  const chunks = text
    .split("\n\n")
    .filter((line) => line.startsWith("data: ") && !line.includes("[DONE]"))
    .map((line) => JSON.parse(line.slice(6)));
  const deltas = chunks.map((chunk) => chunk.choices[0].delta);
  return {
    status: 200,
    content: deltas.map((d) => d.content ?? "").join(""),
    calls: deltas.flatMap((d) => d.tool_calls ?? []),
    finish: chunks.at(-1).choices[0].finish_reason,
    done: text.trimEnd().endsWith("data: [DONE]"),
  };
}

test("finds a conversation by a word of its first task, else main", () => {
  const keys = ["main", "alpha", "alphabet"];
  assert.equal(keyOf({ messages: [user("alpha: do it")] }, keys), "alpha");
  assert.equal(keyOf({ messages: [user("alphabet: do it")] }, keys), "alphabet");
  assert.equal(keyOf({ messages: [user("Three things: alpha, beta")] }, keys), "main");
  assert.equal(keyOf({ messages: [{ role: "system", content: "alpha:" }, user("hello")] }, keys), "main");
});

test("answers each conversation with its own script, in order, then says it ran out", async () => {
  const server = await startModelServer({ adapter });
  try {
    server.load({ main: [{ say: "one" }, { calls: [{ action: "x", args: { a: 1 } }, { action: "y", args: {} }] }], alpha: [{ say: "alpha one" }] });
    assert.equal((await ask(server, [user("hi")])).content, "one");
    assert.equal((await ask(server, [user("alpha: go")])).content, "alpha one");
    const second = await ask(server, [user("hi")]);
    assert.equal(second.finish, "tool_calls");
    assert.deepEqual(
      second.calls.map((call) => [call.function.name, JSON.parse(call.function.arguments)]),
      [["tool_x", { a: 1 }], ["tool_y", {}]],
    );
    assert.equal((await ask(server, [user("hi")])).content, RAN_OUT);
    assert.equal(server.count("main"), 3);
    assert.equal(server.count("alpha"), 1);
  } finally {
    await server.close();
  }
});

test("holds an answer at a gate until the driver opens it", async () => {
  const server = await startModelServer({ adapter });
  try {
    server.load({ main: [{ gate: "go", say: "released" }] });
    let answered = false;
    const pending = ask(server, [user("hi")]).then((answer) => {
      answered = true;
      return answer;
    });
    await server.held("go", 1, 5000);
    assert.equal(server.holding("go"), 1);
    assert.equal(answered, false);
    server.open("go");
    assert.equal((await pending).content, "released");
    assert.equal(server.holding("go"), 0);
  } finally {
    await server.close();
  }
});

test("fails with the case's error, and takes no step for a request without tools", async () => {
  const server = await startModelServer({ adapter, aux: "The summary." });
  try {
    server.load({ main: [{ fail: "Out of credit" }, { say: "after" }] });
    const failed = await ask(server, [user("hi")]);
    assert.equal(failed.status, 400);
    assert.equal(failed.body.error.message, "Out of credit");
    assert.equal((await ask(server, [user("summarise")], { tools: null })).content, "The summary.");
    assert.equal((await ask(server, [user("hi")])).content, "after");
    assert.deepEqual(
      server.requests().map((r) => r.conv),
      ["main", "aux", "main"],
    );
  } finally {
    await server.close();
  }
});

test("answers without streaming, lists its model, and keeps every request body as a JSON line", async () => {
  const dir = mkdtempSync(join(tmpdir(), "ab-model-"));
  made.push(dir);
  const log = join(dir, "requests.jsonl");
  const server = await startModelServer({ adapter, log });
  try {
    server.load({ main: [{ say: "plain" }] });
    const answer = await ask(server, [user("hi")], { stream: false });
    assert.equal(answer.body.choices[0].message.content, "plain");
    const models = await (await fetch(`${server.url}/models`)).json();
    assert.deepEqual(models.data.map((m) => m.id), ["mock", "mock-deep"]);
    const lines = readFileSync(log, "utf8").trim().split("\n").map((line) => JSON.parse(line));
    assert.equal(lines.length, 1);
    assert.equal(lines[0].conv, "main");
    assert.equal(lines[0].body.messages[0].content[0].text, "hi");
  } finally {
    await server.close();
  }
});

test("answers by rules, each once, and holds again at a gate that was shut", async () => {
  const server = await startModelServer({ adapter });
  try {
    server.load({
      main: { rules: [{ when: "Start Ant.", step: { say: "starting Ant" } }], otherwise: { say: "noted" } },
      ant: { otherwise: (_text, index) => ({ gate: "Ant", say: `Ant run ${index + 1}` }) },
    });
    assert.equal((await ask(server, [user("Start Ant.")])).content, "starting Ant");
    assert.equal((await ask(server, [user("Start Ant.")])).content, "noted", "a rule answers once");
    server.open("Ant");
    assert.equal((await ask(server, [user("ant: go")])).content, "Ant run 1");
    server.shut("Ant");
    const second = ask(server, [user("ant: go")]);
    await server.held("Ant", 1, 5000);
    server.open("Ant");
    assert.equal((await second).content, "Ant run 2");
  } finally {
    await server.close();
  }
});

test("waits for marks and for a count of requests", async () => {
  const server = await startModelServer({ adapter });
  try {
    server.load({ main: [{ say: "a", mark: "first" }, { say: "b" }] });
    const reached = server.reached("first", 1, 5000);
    const asked = server.asked("main", 2, 5000);
    await ask(server, [user("hi")]);
    await reached;
    await ask(server, [user("hi")]);
    await asked;
    await assert.rejects(server.asked("main", 3, 100), /timed out/);
  } finally {
    await server.close();
  }
});
