// Tests for the fake gh. Run with `node --test "scripts/projects-ab/**/*.test.mjs"`.
import assert from "node:assert/strict";
import { execFile } from "node:child_process";
import { mkdtempSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { after, test } from "node:test";
import { promisify } from "node:util";
import { fakeGh } from "./github.mjs";

const run = promisify(execFile);
const made = [];
after(() => made.forEach((dir) => rmSync(dir, { recursive: true, force: true })));

test("pull requests opened at the same moment each get a number of their own", async () => {
  const dir = mkdtempSync(join(tmpdir(), "ab-gh-"));
  made.push(dir);
  const gh = fakeGh(dir, join(dir, "bin"));
  const opened = await Promise.all(
    Array.from({ length: 12 }, (_, n) => run(join(dir, "bin", "gh"), ["pr", "create", "--fill", ...(n % 2 ? ["--draft"] : [])], { cwd: dir })),
  );
  const urls = opened.map(({ stdout }) => stdout.trim());
  assert.equal(new Set(urls).size, 12);
  assert.equal(gh.urls().length, 12);
  assert.equal(gh.read().next, 19);
  gh.pull(urls[0], { state: "MERGED" });
  const viewed = JSON.parse((await run(join(dir, "bin", "gh"), ["pr", "view", urls[0], "--json", "state"])).stdout);
  assert.equal(viewed.state, "MERGED");
  gh.set({ signedIn: false });
  await assert.rejects(run(join(dir, "bin", "gh"), ["api", "--hostname", "github.com", "user"]), /not logged/);
});
