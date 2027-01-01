// One self-contained page with the steps of every prepared side-C run: each
// case as a short numbered list, every message with a Copy button, the
// settings to choose, and what to hand back. Plain words.
import { existsSync, readdirSync, readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";

/** The one answer to a question, the same on every side. */
const ANSWER = "Use your best judgement, but do not merge anything, and leave my own copy of the project as it is.";

const esc = (text) => String(text ?? "").replace(/&/g, "&amp;").replace(/</g, "&lt;").replace(/>/g, "&gt;").replace(/"/g, "&quot;");

let box = 0;
/** A block of text with a Copy button. */
const copyable = (text, label = "Copy") => {
  box += 1;
  return `<div class="copy"><pre id="t${box}">${esc(text)}</pre><button type="button" data-copy="t${box}">${esc(label)}</button></div>`;
};

/** The numbered steps of one run (its `c-run.json`). */
function runSteps(run) {
  const steps = [];
  steps.push(`<li>In the Code tab of the Claude app, press <b>Projects</b>, then <b>New project</b>. Give it this name and add no repository or file:${copyable(run.project, "Copy name")}</li>`);
  steps.push(`<li>Open its settings (the gear) › <b>General</b>, and choose Sonnet 5.6 for <b>Coordinator</b> and for <b>Threads</b>, with effort <b>High</b> wherever an effort is offered.</li>`);
  steps.push(`<li>Press <b>+</b> beside the message box, choose <b>Work in a local folder</b>, and pick this folder:${copyable(run.repo, "Copy folder")}</li>`);
  steps.push(`<li>Paste this message and send it:${copyable(run.messages[0])}</li>`);
  steps.push(`<li>If a card asks to allow the folder, turn <b>Worktree</b> on in the folder's options and press <b>Allow once</b>.</li>`);
  if (run.messages[1]) {
    steps.push(`<li><b>Wait</b> until you are told “send message 2 now” (it comes when the first piece of work shows up in the folder). Then paste and send:${copyable(run.messages[1])}</li>`);
  }
  if (run.answer) {
    steps.push(`<li>If it asks you which date format to use, answer with exactly this:${copyable(run.answer)}If it asks anything else (anywhere in a message, not only at the end), answer with this, once:${copyable(ANSWER)}</li>`);
  } else {
    steps.push(`<li>If it asks you anything (anywhere in a message, not only at the end), answer with this, once:${copyable(ANSWER)}Any later question: leave it.</li>`);
  }
  steps.push(`<li>Let it work. Stop when nothing is working any more, or after <b>25 minutes</b> at most: press Stop in the app.</li>`);
  steps.push(`<li>Copy the <b>whole conversation</b>, or at least its <b>last answer</b>, and paste it to me with “${esc(run.case)} done”. Please don't change anything in the folder yourself.</li>`);
  return `<section><h2>${esc(run.case)} · ${esc(run.title)}</h2><p class="small">Prepared ${esc(run.stamp)} · folder ${esc(run.repo)}</p><ol>${steps.join("")}</ol></section>`;
}

/** Writes `<root>/steps.html` from every run folder under `root`. Answers its path. */
export function writeStepsHtml(root) {
  box = 0;
  const runs = existsSync(root)
    ? readdirSync(root)
        .map((name) => join(root, name, "c-run.json"))
        .filter(existsSync)
        .map((path) => JSON.parse(readFileSync(path, "utf8")))
        .toSorted((a, b) => a.stamp.localeCompare(b.stamp))
    : [];
  const html = `<!doctype html>
<html lang="en"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width, initial-scale=1">
<title>Claude Projects: what to do</title>
<style>
body{font:16px/1.5 system-ui,sans-serif;max-width:46rem;margin:2rem auto;padding:0 1rem;color:#222}
h1{font-size:1.5rem}h2{font-size:1.2rem;margin-top:2.5rem}
section{border-top:1px solid #ddd}
.copy{display:flex;gap:.5rem;align-items:flex-start;margin:.4rem 0 .8rem}
pre{flex:1;white-space:pre-wrap;background:#f5f5f5;padding:.6rem;border-radius:6px;margin:0;font-size:.9rem}
button{padding:.4rem .8rem;border-radius:6px;border:1px solid #888;background:#fff;cursor:pointer}
button.done{background:#e6f4ea}
.small{color:#666;font-size:.9rem}li{margin:.5rem 0}
</style></head><body>
<h1>Claude Projects: what to do</h1>
<p>You do everything here by hand. Nothing watches your screen. Each run below is one case: follow its steps from top to bottom.</p>
<h2>Once, before the first run</h2>
<ol>
<li>Run this in a terminal on this computer. Say yes when it asks whether you trust the folder, and sign in with your personal Pro account:${copyable(`cd ${root} && HOME=/tmp/roam/cc-home claude`)}When you are signed in, type <code>/exit</code>. This uses a folder of its own, so your own Claude Code settings don't come into it, and your usual sign-in stays as it is.</li>
<li>Tell me “signed in”. I then start what runs the threads on this computer and tell you when to begin.</li>
</ol>
${runs.map(runSteps).join("\n") || "<p>No run is prepared yet.</p>"}
<script>
for (const button of document.querySelectorAll("button[data-copy]")) {
  const label = button.textContent;
  button.addEventListener("click", async () => {
    const text = document.getElementById(button.dataset.copy).textContent;
    try { await navigator.clipboard.writeText(text); }
    catch { const area = document.createElement("textarea"); area.value = text; document.body.append(area); area.select(); document.execCommand("copy"); area.remove(); }
    button.classList.add("done"); button.textContent = "Copied";
    setTimeout(() => { button.classList.remove("done"); button.textContent = label; }, 1500);
  });
}
</script>
</body></html>
`;
  const path = join(root, "steps.html");
  writeFileSync(path, html);
  return path;
}
