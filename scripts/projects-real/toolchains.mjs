// Sets up FTLC and Blood for R6 under /tmp/roam/toolchains, once, for both
// sides and the judge; then proves each with a hello program. Nothing goes into
// a home, no shell profile changes, no sudo, no installer is piped into a shell:
// the release files are downloaded from the projects' own GitHub releases,
// checked against the checksums those releases list, and unpacked. Running it
// again only checks and proves again.
//
//   node scripts/projects-real/toolchains.mjs
import { execFileSync, spawnSync } from "node:child_process";
import { createHash } from "node:crypto";
import { chmodSync, copyFileSync, existsSync, mkdirSync, mkdtempSync, readdirSync, readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { listing } from "./lib/isolated.mjs";
import { RELEASES, TOOLCHAINS } from "./lib/toolchains.mjs";

const root = TOOLCHAINS.root;
const dl = join(root, "dl");
for (const dir of [root, dl, TOOLCHAINS.bin, join(root, "ftlc", "bin"), join(root, "blood"), join(root, "cache")]) mkdirSync(dir, { recursive: true });

const sha256 = (file) => createHash("sha256").update(readFileSync(file)).digest("hex");
const fetchTo = (url, file) => {
  if (existsSync(file)) return;
  execFileSync("curl", ["-sSfL", "-o", file, url], { stdio: "inherit", timeout: 600_000 });
};
/** Downloads a release file and its checksum list; throws unless they agree. */
function release(name) {
  const r = RELEASES[name];
  const file = join(dl, `${name}-${r.sumName}`);
  const sums = join(dl, `${name}-sums.txt`);
  fetchTo(r.sums, sums);
  fetchTo(r.url, file);
  const want = readFileSync(sums, "utf8").split("\n").map((l) => l.trim().split(/\s+/)).find(([, n]) => n === r.sumName)?.[0];
  const got = sha256(file);
  if (!want || want !== got) throw new Error(`${name}: checksum ${got} is not the listed ${want}`);
  return { file, sha256: got };
}

const ftlc = release("ftlc");
const ftlcBin = join(root, "ftlc", "bin", "ftlc");
if (!existsSync(ftlcBin)) {
  copyFileSync(ftlc.file, ftlcBin);
  chmodSync(ftlcBin, 0o755);
}
const blood = release("blood");
if (!existsSync(join(root, "blood", "blood"))) execFileSync("tar", ["xzf", blood.file, "-C", join(root, "blood")]);

// The wrappers: the same commands by name, with every cache kept here.
const wrapper = (body) => `#!/bin/sh\n# Written by scripts/projects-real/toolchains.mjs. Caches stay under ${root}, never in a home.\n${body}\n`;
writeFileSync(join(TOOLCHAINS.bin, "ftlc"), wrapper(`: "\${FTLC_CACHE_DIR:=${root}/cache/ftlc}"\nexport FTLC_CACHE_DIR\nexec ${ftlcBin} "$@"`));
writeFileSync(
  join(TOOLCHAINS.bin, "blood"),
  // Blood's cache through XDG_CACHE_HOME, for Blood alone: BLOOD_CACHE_DIR is refused anywhere under /tmp on this
  // machine, because /tmp itself is a git checkout (/tmp/.git, not ours).
  wrapper(`XDG_CACHE_HOME=${root}/cache\n# This compiler, whatever a package pins: no compiler is downloaded into ~/.blood.\n: "\${BLOOD_TOOLCHAIN:=local}"\n: "\${BLOOD_TOOLCHAIN_AUTO:=0}"\nexport XDG_CACHE_HOME BLOOD_TOOLCHAIN BLOOD_TOOLCHAIN_AUTO\nexec ${root}/blood/blood "$@"`),
);
chmodSync(join(TOOLCHAINS.bin, "ftlc"), 0o755);
chmodSync(join(TOOLCHAINS.bin, "blood"), 0o755);

// The proof: a hello program each, in an empty HOME of its own, which must stay empty of anything of theirs.
const proofDir = mkdtempSync(join(root, "proof-"));
const home = join(proofDir, "home");
mkdirSync(home);
const env = { PATH: `${TOOLCHAINS.bin}:/usr/bin:/bin`, HOME: home, TMPDIR: proofDir, LANG: "C.UTF-8" };
const run = (cmd, args, cwd) => {
  const r = spawnSync(cmd, args, { cwd, env, encoding: "utf8", timeout: 300_000 });
  return { code: r.status, out: `${r.stdout ?? ""}${r.stderr ?? ""}`.trim() };
};
writeFileSync(join(proofDir, "hello.cpp"), '#include <cstdio>\n#include <list>\n#include <unordered_map>\nint main() { std::unordered_map<int, int> m; m[1] = 2; std::list<int> l{1, 2, 3}; std::printf("hello from ftlc %d %zu\\n", m[1], l.size()); }\n');
const cppBuild = run("ftlc", ["-o", "hello-cpp", "hello.cpp"], proofDir);
const cppRun = cppBuild.code === 0 ? run(join(proofDir, "hello-cpp"), [], proofDir) : { code: null, out: "" };
const made = run("blood", ["new", "hello"], proofDir);
const bloodTest = run("blood", ["test"], join(proofDir, "hello"));
const bloodRun = run("blood", ["run"], join(proofDir, "hello"));
const homeAfter = listing(home);
const proof = {
  at: new Date().toISOString(),
  machine: `${execFileSync("uname", ["-sm"], { encoding: "utf8" }).trim()}`,
  bin: TOOLCHAINS.bin,
  ftlc: { version: RELEASES.ftlc.version, from: RELEASES.ftlc.url, sha256: ftlc.sha256, version_said: run("ftlc", ["--version"], proofDir).out.split("\n")[0], build: cppBuild.code, said: cppRun.out, hello: cppRun.code === 0 && /hello from ftlc 2 3/.test(cppRun.out) },
  blood: { version: RELEASES.blood.version, from: RELEASES.blood.url, sha256: blood.sha256, new: made.code, test: bloodTest.out.split("\n").slice(-1)[0], said: bloodRun.out.split("\n").slice(-1)[0], hello: made.code === 0 && bloodTest.code === 0 && /passed=1 failed=0/.test(bloodTest.out) && bloodRun.code === 0 && /hello from hello/.test(bloodRun.out) },
  homeWritten: homeAfter,
  proofDir,
  files: readdirSync(root),
};
writeFileSync(TOOLCHAINS.proof, `${JSON.stringify(proof, null, 1)}\n`);
console.log(JSON.stringify(proof, null, 1));
process.exitCode = proof.ftlc.hello && proof.blood.hello && homeAfter.length === 0 ? 0 : 1;
