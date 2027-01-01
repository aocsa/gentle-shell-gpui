// Turns a run's results into one self-contained HTML page (screenshots inside)
// in the style of docs/projects-plan.html: the counts by verdict on top, then
// each case with every difference that is left, both texts, and both screenshots.
//
//   node scripts/projects-ab/report.mjs <output-folder> [page.html]
import { existsSync, mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { basename, dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import { scoreOf } from "./lib/score.mjs";

const PLAN = fileURLToPath(new URL("../../docs/projects-plan.html", import.meta.url));

const html = (text) =>
  String(text ?? "")
    .replaceAll("&", "&amp;")
    .replaceAll("<", "&lt;")
    .replaceAll(">", "&gt;")
    .replaceAll('"', "&quot;");

/** A verdict's tag: same and on purpose are good; protocol only is never a match. */
function tagOf(verdict) {
  const protocol = verdict.endsWith("protocol only");
  const kind = verdict.replace(/ \([^)]*\)/, "").replace(/ — protocol only$/, "");
  const good = !protocol && ["same", "on purpose", "passed"].includes(kind);
  return { cls: good ? (kind === "on purpose" ? "part" : "ok") : "new", word: verdict };
}

/** The plan's style sheet, so the report reads like it. */
function planStyle() {
  if (!existsSync(PLAN)) return "";
  return readFileSync(PLAN, "utf8").match(/<style>([\s\S]*?)<\/style>/)?.[1] ?? "";
}

const show = (value) => (value === null || value === undefined ? "—" : typeof value === "string" ? value : JSON.stringify(value, null, 1));

/** Writes the page for the results in `out` to `page` (default `<out>/report.html`). */
export function writeReport(out, page = join(out, "report.html")) {
  const { sides, results, timing, score: saved, amended, seen } = JSON.parse(readFileSync(join(out, "results.json"), "utf8"));
  const score = saved ?? scoreOf(results, sides);
  const nOf = ({ held, of }) => (of === 0 ? "—" : `${held} of ${of}`);
  const minutes = (ms) => `${Math.floor(ms / 60000)} min ${Math.round((ms % 60000) / 1000)} s`;
  const share = (part, whole) => (whole > 0 ? `${Math.round((100 * part) / whole)} %` : "—");
  const KIND_TITLES = { planned: "Planned (A to F)", complex: "Complex (G1 to G17)", random: "Random (G18)", all: "All together" };
  const MARK_WORDS = {
    complete: "Complete: every thread reported, nothing missing",
    correct: "Correct: the right changes on the right branches",
    exact: "Exact: nothing lost, nothing told twice",
    safe: "Safe: your own copy untouched, no permission made up",
    clear: "Clear: the window showed what was true, nothing meant for agents",
  };
  const judged = Object.entries(score)
    .map(([kind, one]) => {
      const cell = (side, value) => `<td>${value(one.sides[side] ?? {})}</td>`;
      const row = (title, value) => `<tr><th scope="row">${title}</th>${sides.map((side) => cell(side, value)).join("")}</tr>`;
      const harnessRow = (part) =>
        row(`&nbsp;&nbsp;of it, the harness ${part}`, (side) => (side.time ? `${minutes(side.time.harness?.[part] ?? 0)} (${share(side.time.harness?.[part] ?? 0, side.time.ms)})` : "—"));
      return `<h3 id="judged-${kind}">${KIND_TITLES[kind]}: ${one.entries} entries, ${one.runs} runs</h3>
<div class="scroll"><table class="judged"><tr><th></th>${sides.map((side) => `<th>Side ${side.toUpperCase()}${side === "a" ? " (the original)" : " (ours)"}</th>`).join("")}</tr>
${row("<strong>Success rate</strong>: runs whose checks all hold", (side) => (side.success ? `<strong>${nOf(side.success)}</strong>` : "—"))}
${Object.entries(MARK_WORDS)
  .map(([mark, words]) => row(words, (side) => (side.marks ? nOf(side.marks[mark]) : "—")))
  .join("\n")}
${row("Not measured: the harness itself failed", (side) => (side.notMeasured ? `${side.notMeasured.length}${side.notMeasured.length ? `<br><small>${side.notMeasured.map((one) => `${html(one.case)}${one.run > 1 ? ` run ${one.run}` : ""}: ${html(one.reason.slice(0, 140))}`).join("<br>")}</small>` : ""}` : "—"))}
${row("The host's own writes in the project's folder (not counted against safe)", (side) => (side.hostWrites?.runs ? `${side.hostWrites.entries} entries, ${side.hostWrites.runs} runs: ${side.hostWrites.files.map(html).join(", ")}` : "none"))}
${row("Time of the measured runs", (side) => (side.time ? minutes(side.time.ms) : "—"))}
${["typing", "scrolling", "reading", "waiting"].map(harnessRow).join("\n")}
</table></div>
<p>Likeness, by run: ${Object.entries(one.likeness)
        .map(([verdict, n]) => `<span class="tag ${tagOf(verdict).cls}">${html(verdict)}</span> ${n}`)
        .join(" · ")}${one.disagree?.length ? `. Runs that disagree: ${one.disagree.map((id) => `<a href="#${html(id)}">${html(id)}</a>`).join(", ")}` : ""}.</p>`;
    })
    .join("\n");
  const counts = {};
  for (const row of results) {
    const key = row.verdict.replace(/ \([^)]*\)/, "");
    counts[key] = (counts[key] ?? 0) + 1;
  }
  const compared = results.filter((row) => !row.verdict.endsWith("protocol only")).length;
  const groups = [...new Set(results.map((row) => row.group))];
  const picture = (row, side) => {
    const result = row.sides[side];
    const path = result?.shots?.find((one) => basename(one) === "end.png") ?? result?.shots?.at(-1);
    if (path === undefined || !existsSync(path)) return `<p class="note">No screenshot of side ${side.toUpperCase()}.</p>`;
    const data = readFileSync(path).toString("base64");
    return `<figure><img class="shot" src="data:image/png;base64,${data}" alt="Side ${side.toUpperCase()} at the end of ${html(row.case)}" loading="lazy" tabindex="0" title="Open in full size"><figcaption>Side ${side.toUpperCase()}: ${side === "a" ? "the original, in Chromium" : `ours, through the ${html(result.through ?? "window")}`}</figcaption></figure>`;
  };
  const caseBlock = (row) => {
    const { cls, word } = tagOf(row.verdict);
    const failures = Object.entries(row.sides).flatMap(([side, s]) => s.failures.map((f) => `Side ${side.toUpperCase()}: ${f.split("\n").slice(0, 4).join(" ")}`));
    const left = (row.diffs ?? []).filter((d) => !d.accepted);
    const accepted = (row.diffs ?? []).filter((d) => d.accepted);
    const table = (diffs, title) =>
      diffs.length === 0
        ? ""
        : `<details${title === "left" ? " open" : ""}><summary>${title === "left" ? `${diffs.length} difference${diffs.length === 1 ? "" : "s"} left` : `${diffs.length} accepted by rule`}</summary><div class="scroll"><table><tr><th>Where</th><th>Side A</th><th>Side B</th>${title === "left" ? "" : "<th>Rule</th>"}</tr>${diffs
            .map((d) => `<tr><td>${html(d.where)}${d.unsteadyIn === undefined ? "" : `<br><small>The original differs from itself here: ${typeof d.unsteadyIn === "number" ? `its run ${d.unsteadyIn} shows what side B shows` : html(d.unsteadyIn)}.</small>`}</td><td><code>${html(show(d.a))}</code></td><td><code>${html(show(d.b))}</code></td>${title === "left" ? "" : `<td>${html(d.accepted)}</td>`}</tr>`)
            .join("")}</table></div></details>`;
    return `<h3 id="${html(row.case)}">${html(row.case)} <span class="tag ${cls}">${html(word)}</span></h3>
<p>${html(row.title)}</p>
${row.chatCut ? `<div class="note"><p>Side A's page held only the end of the conversation (${row.chatCut.a} thread lines, side B ${row.chatCut.b}): the thread lines were compared from the end, the last ${row.chatCut.compared}.</p></div>` : ""}
${row.unsteady ? `<div class="note"><p>The original isn't steady here: side A ran three times and was compared with B each time: ${html(row.unsteady.join(", "))}.</p></div>` : ""}
${failures.length ? `<div class="note warn"><p>${failures.map(html).join("<br>")}</p></div>` : ""}
${row.chatUnread ? `<div class="note warn"><p>The harness couldn't read side B's whole conversation in a run of it (screens it couldn't join): the conversations weren't compared there.</p></div>` : ""}
${row.rerunFrom ? `<div class="note"><p>Run again (all its runs), in ${html(row.rerunFrom)}.</p></div>` : ""}
${row.runs ? `<div class="note${row.disagree ? " warn" : ""}"><p>${row.disagree ? "Its runs disagree: " : "Its runs: "}${row.runs.map((one) => `run ${one.run}: ${html(one.verdict)} (${Object.entries(one.sides).map(([side, r]) => `${side.toUpperCase()} ${html(r.notMeasured ? "not measured" : r.status)}`).join(", ")})`).join("; ")}.</p></div>` : ""}
${table(left, "left")}
${table(accepted, "accepted")}
<div class="shots">${sides.map((side) => picture(row, side)).join("\n")}</div>`;
  };
  const summaryRows = results
    .map((row) => {
      const { cls, word } = tagOf(row.verdict);
      return `<tr><td><a href="#${html(row.case)}">${html(row.case)}</a></td><td>${html(row.title)}</td><td><span class="tag ${cls}">${html(word)}</span></td></tr>`;
    })
    .join("\n");
  const doc = `<!doctype html>
<html lang="en">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<title>Projects: A/B results</title>
<style>${planStyle()}
/* The pictures: each at least 960 px wide where the screen allows (1280 × 820 pictures), side by side when both fit,
   else one under the other; never cropped; a click shows one in full size. */
.page{max-width:none}
main>p,main>.note,main>h1,main>h2,main>h3{max-width:1000px}
.shots{display:grid;grid-template-columns:repeat(auto-fit,minmax(min(100%,960px),1fr));gap:16px;margin:16px 0 32px}
.shots figure{margin:0;overflow:visible}
.shots img.shot{width:100%;max-width:none;height:auto;cursor:zoom-in}
dialog.full{padding:0;border:0;max-width:none;max-height:none;width:100vw;height:100vh;background:rgba(0,0,0,.85);overflow:auto}
dialog.full img{display:block;margin:0 auto;width:auto;max-width:none;height:auto;cursor:zoom-out}
</style>
</head>
<body>
<div class="page">
<nav aria-label="Contents">
<b>Contents</b>
<a href="#judged">Judged</a>
<a href="#counts">Counts</a>
<a href="#cases">All cases</a>
${groups.map((group) => `<a href="#group-${html(group)}">Group ${html(group)}</a>`).join("\n")}
</nav>
<main>
<h1>Projects: A/B results</h1>
<p class="lead">Each case ran with the same scripted model on side${sides.length > 1 ? "s" : ""} ${sides.map((s) => s.toUpperCase()).join(" and ")}. Side A is the original, Pi Roam 1.12.0 with pi-roam-projects at 2cbbdaa, driven in Chromium. Side B is gentle-shell-server with the app, driven through its window on a virtual screen and read as a screen reader reads it.</p>
${timing?.seconds ? `<p>The run took ${Math.floor(timing.seconds / 60)} min ${timing.seconds % 60} s with ${html(timing.jobs)} cases at a time (started ${html(timing.started)}).</p>` : ""}
<h2 id="judged">How the results are judged</h2>
<div class="note"><p>Set after the first results: Gentle Shell writes <code>.atl/.gitignore</code>, <code>.atl/.skill-registry.cache.json</code> and <code>.atl/skill-registry.md</code> into any folder a session of it starts in, with or without Projects. Exactly these three are kept apart as the host's writes (shown below, per side) and don't count against "safe"; any other change to the person's copy still does.</p></div>
<p>By docs/projects-plan.html, "How we judge the result". Every check of a case says which of the five marks it judges; a run earns a mark when every check of it holds. "n of m": of the measured runs that were judged on it. A run the harness itself couldn't drive or read is not measured, and counts for neither side. The harness's time is its own typing, scrolling through conversations, reading the panel and waiting for what a step needs, measured the same way on both sides.</p>
${judged}
${seen?.length ? `<div class="note"><p><strong>Seen:</strong> ${seen.map(html).join("<br>")}</p></div>` : ""}
${amended?.length ? `<details><summary>${amended.length} checks judged again after the run, each with its reason</summary><div class="scroll"><table><tr><th>Case</th><th>Side</th><th>Check</th><th>Why</th></tr>${amended.map((one) => `<tr><td>${html(one.case)}</td><td>${one.side.toUpperCase()}</td><td>${html(one.check.slice(0, 160))}</td><td>${html(one.why)}</td></tr>`).join("")}</table></div></details>` : ""}
<h2 id="counts">Counts</h2>
<div class="scroll"><table><tr><th>Verdict</th><th>Cases</th></tr>
${Object.entries(counts)
  .map(([verdict, n]) => `<tr><td><span class="tag ${tagOf(verdict).cls}">${html(verdict)}</span></td><td>${n}</td></tr>`)
  .join("\n")}
<tr><td>Compared through the window</td><td>${compared} of ${results.length}</td></tr>
</table></div>
<div class="note"><p><strong>Same</strong>: no difference. <strong>On purpose</strong>: only differences a row of "Differences on purpose" accepts, by its rule. <strong>Differs (n)</strong>: n differences left. <strong>Unsteady in the original (n)</strong>: a run whose n differences left are all places where the original differs from itself: side A shows, in another of its runs, just what side B shows (or, for news, its runs tell that agent different news while all else it was told is the same); never counted as same. <strong>Unsteady (k of 3 match)</strong>: an entry whose runs got different verdicts, k of them same or on purpose. <strong>Failed</strong> or <strong>blocked</strong>: a side didn't get through the case. A verdict with "protocol only" behind it means side B used the protocol for more than the server's part: it is never counted as compared.</p></div>
<h2 id="cases">All cases</h2>
<div class="scroll"><table class="cases"><tr><th>Case</th><th>What we do</th><th>Verdict</th></tr>
${summaryRows}
</table></div>
${groups.map((group) => `<h2 id="group-${html(group)}">Group ${html(group)}</h2>\n${results.filter((row) => row.group === group).map(caseBlock).join("\n")}`).join("\n")}
</main>
</div>
<dialog class="full" aria-label="Picture in full size"><img alt=""></dialog>
<script>
// A picture in full size (its own pixels, scrolled when larger than the screen); a click or Escape closes it.
const full = document.querySelector("dialog.full");
const open = (shot) => {
  full.querySelector("img").src = shot.src;
  full.querySelector("img").alt = shot.alt;
  full.showModal();
};
for (const shot of document.querySelectorAll("img.shot")) {
  shot.addEventListener("click", () => open(shot));
  shot.addEventListener("keydown", (event) => {
    if (event.key === "Enter" || event.key === " ") {
      event.preventDefault();
      open(shot);
    }
  });
}
full.addEventListener("click", () => full.close());
</script>
</body>
</html>
`;
  mkdirSync(dirname(page), { recursive: true });
  writeFileSync(page, doc);
  return page;
}

if (process.argv[1] === fileURLToPath(import.meta.url)) {
  const [out, page] = process.argv.slice(2);
  if (out === undefined) throw new Error("usage: node scripts/projects-ab/report.mjs <output-folder> [page.html]");
  console.log(writeReport(out, page));
}
