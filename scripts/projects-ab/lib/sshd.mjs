// F2's second machine: this machine again, over an sshd of the harness's own.
//
// `/usr/sbin/sshd` runs as this user on a high port on 127.0.0.1, with a host
// key, a client key and authorized_keys generated in the run's folder, its own
// sshd_config (no PAM, keys only, no user rc), and a forced command that gives
// every session a HOME of its own inside the run. A stand-in `ssh` on the PATH
// the host gets calls the real one with `-F <our config>`, so nothing of the
// person's ~/.ssh is ever read or written.
import { execFileSync, spawn } from "node:child_process";
import { chmodSync, existsSync, mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { createConnection } from "node:net";
import { join } from "node:path";

const SSHD = process.env.AB_SSHD ?? "/usr/sbin/sshd";
const SSH = process.env.AB_SSH ?? "/usr/bin/ssh";

/**
 * Starts the second machine for a run in `dir`; `bin` gets the stand-in `ssh`.
 * Answers { port, home, hostKey (the public line), stop }.
 */
export async function secondMachine(dir, bin, port, { exports = {} } = {}) {
  if (!existsSync(SSHD) || !existsSync(SSH)) throw new Error(`blocked: no ${SSHD} or ${SSH} on this machine`);
  const at = join(dir, "twin-ssh");
  const home = join(dir, "twin-home");
  mkdirSync(at, { recursive: true, mode: 0o700 });
  mkdirSync(home, { recursive: true, mode: 0o700 });
  const key = (name) => execFileSync("ssh-keygen", ["-q", "-t", "ed25519", "-N", "", "-C", `ab-${name}`, "-f", join(at, name)]);
  if (!existsSync(join(at, "host"))) key("host");
  if (!existsSync(join(at, "client"))) key("client");
  writeFileSync(join(at, "authorized_keys"), readFileSync(join(at, "client.pub")));
  chmodSync(join(at, "authorized_keys"), 0o600);
  // Every session of the machine: its own HOME, started there, whatever passwd says.
  const enter = join(at, "enter");
  writeFileSync(
    enter,
    `#!/bin/sh\nexport HOME=${JSON.stringify(home)}\n${Object.entries(exports)
      .map(([name, value]) => `export ${name}=${JSON.stringify(value)}\n`)
      .join("")}cd "$HOME" || exit 1\nif [ -n "$SSH_ORIGINAL_COMMAND" ]; then exec /bin/sh -c "$SSH_ORIGINAL_COMMAND"; else exec /bin/sh -l; fi\n`,
  );
  chmodSync(enter, 0o755);
  writeFileSync(
    join(at, "sshd_config"),
    [
      `Port ${port}`,
      "ListenAddress 127.0.0.1",
      `HostKey ${join(at, "host")}`,
      `AuthorizedKeysFile ${join(at, "authorized_keys")}`,
      `PidFile ${join(at, "sshd.pid")}`,
      "UsePAM no",
      "PasswordAuthentication no",
      "KbdInteractiveAuthentication no",
      "PubkeyAuthentication yes",
      "StrictModes no",
      "PermitUserRC no",
      "PermitUserEnvironment no",
      "AllowTcpForwarding yes",
      "AllowStreamLocalForwarding yes",
      `ForceCommand ${enter}`,
      "LogLevel ERROR",
      "",
    ].join("\n"),
  );
  const hostLine = readFileSync(join(at, "host.pub"), "utf8").trim().split(" ").slice(0, 2).join(" ");
  writeFileSync(join(at, "known_hosts"), `[127.0.0.1]:${port} ${hostLine}\n127.0.0.1 ${hostLine}\n`);
  writeFileSync(
    join(at, "ssh_config"),
    [
      "Host *",
      `  Port ${port}`,
      `  IdentityFile ${join(at, "client")}`,
      "  IdentitiesOnly yes",
      `  UserKnownHostsFile ${join(at, "known_hosts")}`,
      "  GlobalKnownHostsFile /dev/null",
      "  StrictHostKeyChecking yes",
      "  BatchMode yes",
      "  ControlPath none",
      "",
    ].join("\n"),
  );
  mkdirSync(bin, { recursive: true });
  // `-p` given by a caller wins over the config's Port: the host is told the port too.
  writeFileSync(join(bin, "ssh"), `#!/bin/sh\nexec ${SSH} -F ${join(at, "ssh_config")} "$@"\n`);
  chmodSync(join(bin, "ssh"), 0o755);
  const child = spawn(SSHD, ["-D", "-e", "-f", join(at, "sshd_config")], { stdio: ["ignore", "ignore", "pipe"] });
  let said = "";
  child.stderr.on("data", (part) => (said += part));
  const start = Date.now();
  for (;;) {
    if (child.exitCode !== null) throw new Error(`blocked: sshd would not start as this user: ${said.trim()}`);
    const open = await new Promise((done) => {
      const socket = createConnection(port, "127.0.0.1", () => {
        socket.destroy();
        done(true);
      }).on("error", () => done(false));
    });
    if (open) break;
    if (Date.now() - start > 10_000) throw new Error(`blocked: sshd did not listen: ${said.trim()}`);
    await new Promise((done) => setTimeout(done, 100));
  }
  // Proves it: a command there, with its own HOME.
  const there = execFileSync(join(bin, "ssh"), ["127.0.0.1", "echo $HOME"], { encoding: "utf8", env: { PATH: "/usr/bin:/bin" } }).trim();
  const user = execFileSync("id", ["-un"], { encoding: "utf8" }).trim();
  if (there !== home) throw new Error(`blocked: the second machine's HOME is ${there}, not ${home}`);
  return {
    port,
    home,
    user,
    /** How our app names it: its SSH address. */
    id: `ssh://${user}@127.0.0.1:${port}`,
    hostKey: hostLine,
    stop: () => child.kill(),
  };
}
