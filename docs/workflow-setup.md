# Set up workflows

Two parts: the **app** (this repository) and the **engine** that runs the agents
([`aocsa/gentle-workflows`](https://github.com/aocsa/gentle-workflows), private: you need access).
These steps are for macOS and Linux.

You need Git, [rustup](https://rustup.rs), Node.js 22.19 or newer, `jq`, and a C++ compiler
(on a Mac: `xcode-select --install`). Linux needs [a few more libraries](install.md#requirements).

## 1. Build and start the app

```sh
git clone https://github.com/aocsa/gentle-shell-gpui.git
cd gentle-shell-gpui
rustup toolchain install 1.100.1
export PATH="$HOME/.cargo/bin:$PATH"      # rustup's Rust before any other, such as Homebrew's
cargo +1.100.1 build --release --locked -p gentle-shell-gpui -p gentle-shell-server
target/release/gentle-shell-gpui .
```

The first build takes about 7 minutes. On the first start, press **Install everything**, then **Sign in**.
The workflows use Claude models, so sign in to Anthropic.

## 2. Install the engine

Choose one place, or use both.

### On this computer

It needs no build, only `pi` on your PATH: `npm install -g @earendil-works/pi-coding-agent@1.5.2`

```sh
git clone https://github.com/aocsa/gentle-workflows.git
cd gentle-workflows
bin/gw install
for f in planning implementation local-review pr-review push-open-pr optimization; do
  bin/gw templates import tests/fixtures/$f.json
done
```

That's all: the app starts the engine when it needs it, and it stops by itself when nothing uses it.
`bin/gw status` says what runs and whether it is signed in.

### On a Linux machine

It keeps running when you close your laptop. `my-server` is an ssh name that logs in without
asking for a password. Run this on your own computer, in the `gentle-workflows` folder:

```sh
bin/gw remote setup my-server      # installs the engine as a service
bin/gw remote login my-server      # type /login, choose Anthropic, then /quit
bin/gw remote status my-server     # should say "active, answering"
for f in planning implementation local-review pr-review push-open-pr optimization; do
  bin/gw --host my-server templates import tests/fixtures/$f.json
done
```

The app also needs [its server there](remote.md#setting-up-a-server). Then, in the app:
**⌘K** → **Add a machine** → `my-server` → **Add**.

## 3. Sign in to GitHub

Only for pull requests, on the machine where the engine runs: `gh auth login`

## 4. Check it

Press **+** beside a project and choose **New workflow**. You should see **Workflow engine ready** and
six cards, from **Plan a change** to **Make it faster**. Next: [how to use them](workflow-guide.html).

## Update

```sh
git pull                                      # in both folders, then build the app again
bin/gw install && bin/gw templates refresh    # the engine on this computer
bin/gw remote setup my-server && bin/gw --host my-server templates refresh    # on a server
```

## If something is wrong

| You see | Do this |
|---|---|
| `rustc … is not supported` | Another Rust comes first: run the `export PATH` line of step 1 |
| The workflow engine is not installed | Run `bin/gw install` in the `gentle-workflows` folder |
| The workflow engine needs an update | Do the update above. If it runs in a terminal, stop it there with Ctrl-C |
| The workflow engine did not start | The reason is beside it; more in `~/.gentle-workflows/service.log` |
| Not signed in | Press **Sign in** beside it, then **Check again** |
| A card is missing | Import the workflows (step 2) |
| The remote engine does not answer | `bin/gw remote logs my-server` |
