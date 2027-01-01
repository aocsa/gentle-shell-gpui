// The two toolchains R6 asks for, set up once under /tmp/roam/toolchains
// (toolchains.mjs does it) and used by side A's agents, side B's agents and
// the judge alike: FTLC (C and C++, https://rysana.com/ftlc) and Blood
// (https://blood-lang.org/). Both are reached by name through one folder put
// first on PATH, `bin/`, whose two small wrappers keep every cache under
// /tmp/roam/toolchains, never in a home.
import { existsSync, readFileSync } from "node:fs";
import { join } from "node:path";

export const TOOLCHAINS = {
  root: process.env.REAL_TOOLCHAINS ?? "/tmp/roam/toolchains",
  get bin() {
    return join(this.root, "bin");
  },
  get proof() {
    return join(this.root, "PROOF.json");
  },
};

/** The releases taken, from the official places, with the checksums their own release lists give. */
export const RELEASES = {
  ftlc: {
    version: "0.6.1",
    url: "https://github.com/rysana-os/ftlc/releases/download/0.6.1/ftlc-a64-linux",
    sums: "https://github.com/rysana-os/ftlc/releases/download/0.6.1/checksums.txt",
    sumName: "ftlc-a64-linux",
  },
  blood: {
    version: "0.0.30",
    url: "https://github.com/anomalyco/blood/releases/download/v0.0.30/blood-0.0.30-linux-arm64.tar.gz",
    sums: "https://github.com/anomalyco/blood/releases/download/v0.0.30/SHA256SUMS.txt",
    sumName: "blood-0.0.30-linux-arm64.tar.gz",
  },
};

/** Whether both are set up and proven (toolchains.mjs wrote its proof). Answers the proof, or null. */
export function toolchainsReady() {
  if (!existsSync(join(TOOLCHAINS.bin, "ftlc")) || !existsSync(join(TOOLCHAINS.bin, "blood")) || !existsSync(TOOLCHAINS.proof)) return null;
  const proof = JSON.parse(readFileSync(TOOLCHAINS.proof, "utf8"));
  return proof.ftlc?.hello === true && proof.blood?.hello === true ? proof : null;
}

/** `path` with the toolchains' folder first. */
export const withToolchains = (path) => `${TOOLCHAINS.bin}:${path ?? "/usr/bin:/bin"}`;
