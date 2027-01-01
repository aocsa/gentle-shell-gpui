// Tests for reading side B's window as a screen reader hears it.
import assert from "node:assert/strict";
import { test } from "node:test";
import { parseRow, readChatB, readPanelB, readSidebar, treeOf } from "./window-read.mjs";

const node = (ix, parent, role, name, box, extra = {}) => ({ ix, parent, depth: 0, role, name, box, states: {}, ...extra });

test("a thread row's label is read back into its parts", () => {
  assert.deepEqual(parseRow("Alpha, Working, quiet for 1 h 15 min, Halfway, 1 of 3 done, twin, Pull request 7, open, checks failed, New activity", "Alpha", ["twin"]), {
    stand: "Working",
    quiet: "Working, quiet for 1 h 15 min",
    line: "Halfway",
    steps: { done: 1, of: 3 },
    machine: "twin",
    offline: null,
    pulls: [{ state: "open", label: "Pull request 7, open, checks failed" }],
    unread: true,
    time: null,
  });
  assert.equal(parseRow("Mute, No news since it started, just now", "Mute").quiet, "No news since it started");
  assert.equal(parseRow("Beta, Finished, just now", "Beta").line, "");
});

test("the panel, the sidebar and the chat lines are read from the tree", () => {
  const nodes = treeOf([
    node(0, -1, "frame", "Gentle Shell", [0, 0, 1440, 900]),
    node(1, 0, "push button", "New project", [227, 125, 22, 22]),
    node(2, 0, "push button", "Sample · Needs you", [15, 152, 242, 26]),
    node(3, 0, "push button", "New workspace", [227, 187, 22, 22]),
    node(4, 0, "push button", "Sent to 2 threads: Alpha, Beta. Show them", [340, 150, 62, 27]),
    node(5, 0, "push button", "From a thread: Alpha · failed. Open it", [340, 250, 62, 27]),
    node(6, 0, "landmark", "Project", [1127, 37, 258, 856]),
    node(7, 6, "page tab", "Threads, 1 need you", [1135, 86, 79, 26]),
    node(8, 6, "panel", "Waiting on you · 1", [1135, 160, 242, 245]),
    node(9, 8, "push button", "Waiting on you · 1", [1135, 160, 242, 37]),
    node(10, 8, "list item", "Alpha, Waiting on you, New activity, just now", [1135, 197, 242, 208]),
    node(11, 10, "push button", "Open thread Alpha", [1135, 197, 242, 31]),
    node(12, 10, "panel", "Ship it?", [1161, 230, 216, 152]),
    node(13, 12, "radio button", "Yes", [1161, 257, 216, 27]),
    node(14, 12, "push button", "Submit", [1316, 354, 61, 28]),
  ]);
  const panel = readPanelB(nodes);
  assert.equal(panel.badge, "1 need you");
  assert.deepEqual(panel.groups[0].threads[0].name, "Alpha");
  assert.equal(panel.groups[0].group, "needs");
  assert.equal(panel.groups[0].threads[0].question, "Ship it?");
  assert.equal(panel.groups[0].threads[0].unread, true);
  assert.deepEqual(readSidebar(nodes).map(({ project, needs }) => [project, needs]), [["Sample", true]]);
  assert.deepEqual(readChatB(nodes), [
    { kind: "handed", count: 2, first: "Alpha" },
    { kind: "report", names: ["Alpha"], outcome: "failed" },
  ]);
});
