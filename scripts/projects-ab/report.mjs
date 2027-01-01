// Turns a run's results into one self-contained HTML page (screenshots inside)
// in the style of docs/projects-plan.html: the counts by verdict on top, then
// each case with every difference that is left, both texts, and both screenshots.
//
//   node scripts/projects-ab/report.mjs <output-folder> [page.html]
import { existsSync, mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { basename, dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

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
  const { sides, results } = JSON.parse(readFileSync(join(out, "results.json"), "utf8"));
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
    return `<figure><img src="data:image/png;base64,${data}" alt="Side ${side.toUpperCase()} at the end of ${html(row.case)}" loading="lazy"><figcaption>Side ${side.toUpperCase()}: ${side === "a" ? "the original, in Chromium" : `ours, through the ${html(result.through ?? "window")}`}</figcaption></figure>`;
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
            .map((d) => `<tr><td>${html(d.where)}</td><td><code>${html(show(d.a))}</code></td><td><code>${html(show(d.b))}</code></td>${title === "left" ? "" : `<td>${html(d.accepted)}</td>`}</tr>`)
            .join("")}</table></div></details>`;
    return `<h3 id="${html(row.case)}">${html(row.case)} <span class="tag ${cls}">${html(word)}</span></h3>
<p>${html(row.title)}</p>
${row.unsteady ? `<div class="note"><p>The original isn't steady here: side A ran three times and was compared with B each time: ${html(row.unsteady.join(", "))}.</p></div>` : ""}
${failures.length ? `<div class="note warn"><p>${failures.map(html).join("<br>")}</p></div>` : ""}
${table(left, "left")}
${table(accepted, "accepted")}
${sides.map((side) => picture(row, side)).join("\n")}`;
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
<style>${planStyle()}</style>
</head>
<body>
<div class="page">
<nav aria-label="Contents">
<b>Contents</b>
<a href="#counts">Counts</a>
<a href="#cases">All cases</a>
${groups.map((group) => `<a href="#group-${html(group)}">Group ${html(group)}</a>`).join("\n")}
</nav>
<main>
<h1>Projects: A/B results</h1>
<p class="lead">Each case ran with the same scripted model on side${sides.length > 1 ? "s" : ""} ${sides.map((s) => s.toUpperCase()).join(" and ")}. Side A is the original, Pi Roam 1.12.0 with pi-roam-projects at 2cbbdaa, driven in Chromium. Side B is gentle-shell-server with the app, driven through its window on a virtual screen and read as a screen reader reads it.</p>
<h2 id="counts">Counts</h2>
<div class="scroll"><table><tr><th>Verdict</th><th>Cases</th></tr>
${Object.entries(counts)
  .map(([verdict, n]) => `<tr><td><span class="tag ${tagOf(verdict).cls}">${html(verdict)}</span></td><td>${n}</td></tr>`)
  .join("\n")}
<tr><td>Compared through the window</td><td>${compared} of ${results.length}</td></tr>
</table></div>
<div class="note"><p><strong>Same</strong>: no difference. <strong>On purpose</strong>: only differences a row of "Differences on purpose" accepts, by its rule. <strong>Differs (n)</strong>: n differences left. <strong>Unsteady (k of 3 match)</strong>: the original gave another result from run to run, and side B matched it that often; never counted as same. <strong>Failed</strong> or <strong>blocked</strong>: a side didn't get through the case. A verdict with "protocol only" behind it means side B used the protocol for more than the server's part: it is never counted as compared.</p></div>
<h2 id="cases">All cases</h2>
<div class="scroll"><table class="cases"><tr><th>Case</th><th>What we do</th><th>Verdict</th></tr>
${summaryRows}
</table></div>
${groups.map((group) => `<h2 id="group-${html(group)}">Group ${html(group)}</h2>\n${results.filter((row) => row.group === group).map(caseBlock).join("\n")}`).join("\n")}
</main>
</div>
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
