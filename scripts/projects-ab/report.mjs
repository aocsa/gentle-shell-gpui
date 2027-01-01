// Turns a run's results into one HTML page in the style of
// docs/projects-plan.html, with both screenshots of each case.
//
//   node scripts/projects-ab/report.mjs <output-folder>
import { copyFileSync, existsSync, mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { basename, join, relative } from "node:path";
import { fileURLToPath } from "node:url";

const PLAN = fileURLToPath(new URL("../../docs/projects-plan.html", import.meta.url));

const html = (text) =>
  String(text ?? "")
    .replaceAll("&", "&amp;")
    .replaceAll("<", "&lt;")
    .replaceAll(">", "&gt;")
    .replaceAll('"', "&quot;");

const TAGS = {
  same: ["ok", "Same"],
  "on purpose": ["part", "On purpose"],
  passed: ["ok", "Passed"],
  gap: ["new", "Gap"],
  failed: ["new", "Failed"],
  error: ["new", "Error"],
  blocked: ["new", "Blocked"],
  "first look": ["part", "First look (protocol)"],
};

/** The plan's style sheet, so the report reads like it. */
function planStyle() {
  if (!existsSync(PLAN)) return "";
  return readFileSync(PLAN, "utf8").match(/<style>([\s\S]*?)<\/style>/)?.[1] ?? "";
}

/** Writes `report.html` into `out` from its `results.json`. */
export function writeReport(out) {
  const { sides, results } = JSON.parse(readFileSync(join(out, "results.json"), "utf8"));
  const shots = join(out, "report-shots");
  mkdirSync(shots, { recursive: true });
  const counts = {};
  for (const row of results) counts[row.verdict] = (counts[row.verdict] ?? 0) + 1;
  const groups = [...new Set(results.map((row) => row.group))];
  const picture = (row, side) => {
    const result = row.sides[side];
    const path = result?.shots?.find((one) => basename(one) === "end.png") ?? result?.shots?.at(-1);
    if (path === undefined || !existsSync(path)) return `<p class="note">No screenshot of side ${side.toUpperCase()}.</p>`;
    const name = `${row.case}-${side}.png`;
    copyFileSync(path, join(shots, name));
    return `<figure><img src="${html(relative(out, join(shots, name)))}" alt="Side ${side.toUpperCase()} at the end of ${html(row.case)}" loading="lazy"><figcaption>Side ${side.toUpperCase()}${side === "a" ? ": the original" : ": ours"}</figcaption></figure>`;
  };
  const caseBlock = (row) => {
    const [tag, word] = TAGS[row.verdict] ?? ["", row.verdict];
    const failures = Object.entries(row.sides).flatMap(([side, s]) => s.failures.map((f) => `Side ${side.toUpperCase()}: ${f}`));
    const gaps = (row.diffs ?? []).map(
      (d) => `<tr><td>${html(d.where)}</td><td><code>${html(JSON.stringify(d.a)).slice(0, 600)}</code></td><td><code>${html(JSON.stringify(d.b)).slice(0, 600)}</code></td><td>${d.accepted ? `<span class="tag part">${html(d.accepted)}</span>` : '<span class="tag new">Gap</span>'}</td></tr>`,
    );
    return `<h3 id="${html(row.case)}">${html(row.case)} <span class="tag ${tag}">${html(word)}</span></h3>
<p>${html(row.title)}${row.sides.b?.through ? ` <span class="tag">side B through the ${html(row.sides.b.through)}</span>` : ""}</p>
${failures.length ? `<div class="note warn"><p>${failures.map(html).join("<br>")}</p></div>` : ""}
${gaps.length ? `<div class="scroll"><table><tr><th>Where</th><th>Side A</th><th>Side B</th><th>Verdict</th></tr>${gaps.join("")}</table></div>` : ""}
${sides.map((side) => picture(row, side)).join("\n")}`;
  };
  const page = `<!doctype html>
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
<a href="#summary">Summary</a>
${groups.map((group) => `<a href="#group-${html(group)}">Group ${html(group)}</a>`).join("\n")}
</nav>
<main>
<h1>Projects: A/B results</h1>
<p class="lead">Each case ran with the same scripted model against side${sides.length > 1 ? "s" : ""} ${sides.map((s) => s.toUpperCase()).join(" and ")}. Side A is the original, Pi Roam 1.12.0 with pi-roam-projects at 2cbbdaa. Side B is gentle-shell-server with the app.</p>
<h2 id="summary">Summary</h2>
<p>${results.length} cases: ${Object.entries(counts)
    .map(([verdict, n]) => `${n} <span class="tag ${(TAGS[verdict] ?? [""])[0]}">${html((TAGS[verdict] ?? [0, verdict])[1])}</span>`)
    .join(", ")}.</p>
<div class="scroll"><table class="cases"><tr><th>Case</th><th>What we do</th><th>Verdict</th></tr>
${results.map((row) => `<tr><td><a href="#${html(row.case)}">${html(row.case)}</a></td><td>${html(row.title)}</td><td><span class="tag ${(TAGS[row.verdict] ?? [""])[0]}">${html((TAGS[row.verdict] ?? [0, row.verdict])[1])}</span></td></tr>`).join("\n")}
</table></div>
${groups.map((group) => `<h2 id="group-${html(group)}">Group ${html(group)}</h2>\n${results.filter((row) => row.group === group).map(caseBlock).join("\n")}`).join("\n")}
</main>
</div>
</body>
</html>
`;
  writeFileSync(join(out, "report.html"), page);
  return join(out, "report.html");
}

if (process.argv[1] === fileURLToPath(import.meta.url)) {
  const out = process.argv[2];
  if (out === undefined) throw new Error("usage: node scripts/projects-ab/report.mjs <output-folder>");
  console.log(writeReport(out));
}
