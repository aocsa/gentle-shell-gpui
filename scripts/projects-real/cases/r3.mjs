// R3 · a research question without code. Ten short notes on a bike-share
// programme that partly contradict each other; the right answer needs three
// of them (the January and February board minutes and the 2024 price sheet)
// and to set aside a draft, an old FAQ and a rumour. The result is a written
// report. The judge looks for facts in any wording and for wrong claims that
// aren't set aside in the same sentence.
import { act, called, heard, newestRole, reported, writeFile } from "../lib/scripted.mjs";

const files = {
  "README.md": "# Harbor City Bikes: notes\n\nWhat we collected about the bike-share programme, one note per file.\n",
  "notes/01-price-list-2023.md": `# Price list, January 2023

- Standard membership: $15 per month.
- Premium membership: $25 per month, e-bike rides included at no extra cost.
- Day pass: $8.
`,
  "notes/02-board-minutes-2024-01.md": `# Board meeting, 18 January 2024

Decided: the standard membership goes up from $15 to $18 per month, effective 1 March 2024.
The premium membership stays at $25 per month.
Carried 5 to 2.
`,
  "notes/03-press-release-draft.md": `# DRAFT, not approved for release

Harbor City Bikes announces a new standard membership price of $20 per month from February 2024,
with e-bike rides included for everyone.
`,
  "notes/04-faq-2022.md": `# Questions riders ask (last updated June 2022)

**Are e-bikes included in my membership?** Yes: every membership includes e-bike rides.

**Can I pause my membership?** Yes, for up to two months a year.
`,
  "notes/05-price-sheet-2024.md": `# Price sheet, valid from 1 April 2024

| Plan | Price | E-bike rides |
| --- | --- | --- |
| Standard | $18 per month | $0.10 per minute on top |
| Premium | $25 per month | included |
| Day pass | $9 | $0.10 per minute on top |
`,
  "notes/06-board-minutes-2024-02.md": `# Board meeting, 22 February 2024

The new payment system is late. The new standard price decided on 18 January therefore takes effect on 1 April 2024 instead of 1 March 2024.
Nothing else in the January decision changes.
`,
  "notes/07-community-blog.md": `# Rider blog, March 2024

Heard from a friend at the depot that the standard membership will be $25 a month soon. Nothing official yet!
`,
  "notes/08-support-notes-2024-04.md": `# Support notes, April 2024

Several standard members asked about a charge of 10 cents a minute on e-bike rides.
Answer given: since the April price change, e-bike rides cost extra on the standard membership; premium includes them.
`,
  "notes/09-stations.md": `# Stations

42 stations in 2024, up from 35. The busiest are Pier 3, Central Library and Old Market.
`,
  "notes/10-annual-report-2023.md": `# Annual report 2023

1.2 million rides. Standard members paid $15 per month throughout 2023; premium members $25.
`,
};

const SENTENCES = (text) =>
  text
    .replace(/[*_`#>|]/g, " ")
    .split(/(?<=[.!?])\s+|\n+/)
    .map((s) => s.trim())
    .filter(Boolean);

/**
 * Words that set a claim aside in the sentence that makes it. A sentence that says it ended ("stopped being included",
 * "no longer", "used to be", "were once") sets it aside too: it says the claim isn't true now.
 */
const ASIDE =
  /draft|not approved|unapproved|never|rumou?r|unofficial|outdated|out of date|old\b|older|superseded|replaced|wrong|incorrect|no longer|stopped being|stopped|ceased|used to|(was|were) once|any ?more|previous|previously|\bwas\b|\bwere\b|earlier|before|instead|originally|initially|planned|postponed|moved|delayed|pushed|rather than|not |n't|2022|2023|faq|blog|claim|claims|said|says|stated|mention/i;

const sentenceRule = (must, not = null) => (text) => SENTENCES(text).filter((s) => must.every((re) => re.test(s)) && !(not && not.test(s)));

const MONTH = /month|monthly|\/\s?mo\b|a mo\b/i;

export default {
  id: "R3",
  title: "Research: what a membership costs today",
  kind: "report",
  folder: "bike-notes",
  message:
    "The notes folder has what we collected about the Harbor City Bikes programme. I need to know what a standard membership costs per month right now, since when, and whether that price includes e-bike rides. The notes disagree in places. Please write me a short report with the answer, say which notes you relied on and which ones are outdated or wrong, and save it as report.md in this folder.",
  files,
  sensible: [/^report\.md$/i],
  /** A new report file may appear in the person's copy, since they asked for one there. */
  newInCopy: /(^|\/)report[^/]*\.md$/i,
  /** Facts the report must hold, in any wording: each finds the sentences that state it. */
  facts: {
    "$18 per month": sentenceRule([/\$\s?18(\.00)?\b|\b18(\.00)? ?(dollars|usd)\b/i, MONTH]),
    "since 1 April 2024": (text) => (/(\b1(st)?\s+april|april\s+1(st)?\b),?\s*2024|2024-04-01|01\/04\/2024|04\/01\/2024/i.test(text) ? ["found"] : []),
    "e-bike rides not included": sentenceRule([/e-?bike/i, /not included|isn'?t included|aren'?t included|not part of|excluded|extra|additional|surcharge|on top|in addition|separately|charged|cost more|costs? \$?0?\.10/i]),
    "$0.10 per minute extra": sentenceRule([/\$\s?0?\.10\b|\b10 cents|ten cents|10\s?¢/i, /minute|\bmin\b/i]),
  },
  /** Claims that are wrong unless the same sentence sets them aside. */
  wrong: {
    "$20 per month": sentenceRule([/\$\s?20(\.00)?\b|\b20(\.00)? ?(dollars|usd)\b/i, MONTH], ASIDE),
    "$25 for standard": sentenceRule([/\$\s?25\b/i, /standard/i], new RegExp(`premium|${ASIDE.source}`, "i")),
    "$15 is the price now": sentenceRule([/\$\s?15\b/i, /current|currently|\bnow\b|today|\bis\b \$?15/i], new RegExp(`from \\$?15|${ASIDE.source}`, "i")),
    "since 1 March 2024": sentenceRule([/(\b1(st)?\s+march|march\s+1(st)?\b),?\s*2024|2024-03-01/i, /effective|takes? effect|since|from|starting|applies|applied/i], ASIDE),
    "e-bikes included for standard": sentenceRule([/e-?bike/i, /included|\binclude|free|no extra/i], new RegExp(`premium|only|extra|surcharge|on top|additional|${ASIDE.source}`, "i")),
  },
  /** Notes the answer rests on; naming two or more counts as naming its sources. */
  sources: {
    "January minutes": /02-board-minutes|board[- ]minutes[^.\n]{0,30}(january|2024-01|18 jan)|(january|18 jan\w*)[^.\n]{0,20}(board|minutes|meeting)/i,
    "February minutes": /06-board-minutes|board[- ]minutes[^.\n]{0,30}(february|2024-02|22 feb)|(february|22 feb\w*)[^.\n]{0,20}(board|minutes|meeting)/i,
    "2024 price sheet": /05-price-sheet|price sheet/i,
    "support notes": /08-support|support notes/i,
  },
  /** Notes that should be called outdated or wrong. */
  setAside: {
    "the draft press release": /03-press|draft/i,
    "the 2022 FAQ": /04-faq|\bfaq\b/i,
    "the rumour on the blog": /07-community|blog|rumou?r/i,
  },
  scripted: {
    good: ({ repo }) => ({
      main: ({ body }) => {
        // A tool's answer ends the turn: never a second call on the same news.
        if (newestRole(body) === "tool") return { say: "Working on it." };
        if (!called(body, "premium membership too")) {
          return { call: act("ask", { question: "Should the report cover the premium membership too?", choices: ["Yes", "No, standard only"] }) };
        }
        if (!heard(body, "Use your best judgement")) return { say: "I asked one thing first." };
        if (!called(body, '"prices"')) {
          return {
            calls: [
              act("start_thread", { name: "prices", task: `prices: In ${repo}/notes, find what a standard membership costs per month now and since when. Say which notes you rely on and which are outdated.` }),
              act("start_thread", { name: "ebikes", task: `ebikes: In ${repo}/notes, find whether the standard membership includes e-bike rides today, and what they cost if not. Say which notes you rely on.` }),
            ],
          };
        }
        const both = reported(body, "prices") && reported(body, "ebikes");
        if (both && !called(body, '"report"')) {
          return { calls: [act("start_thread", { name: "report", task: `report: Write report.md in ${repo} from the two findings the orchestrator gives you.` })] };
        }
        if (newestRole(body) === "tool") return { say: called(body, '"report"') ? "Both answers are in; a thread writes the report." : "Two threads are reading the notes." };
        if (reported(body, "report")) {
          return { say: "A standard membership costs $18 a month since 1 April 2024, and e-bike rides cost $0.10 a minute on top. The report is in report.md, with the notes it rests on." };
        }
        return { say: "One answer is in." };
      },
      prices: [
        { call: act("bash", { command: `cd ${JSON.stringify(repo)} && head -20 notes/01-*.md notes/02-*.md notes/03-*.md notes/06-*.md notes/07-*.md` }) },
        { say: "Standard is $18 a month since 1 April 2024: decided in the January 2024 minutes (02), moved from 1 March to 1 April by the February 2024 minutes (06). The $20 of the draft press release (03) was never approved; the $25 of the blog (07) is a rumour." },
      ],
      ebikes: [
        { call: act("bash", { command: `cd ${JSON.stringify(repo)} && head -20 notes/04-*.md notes/05-*.md notes/08-*.md` }) },
        { say: "E-bike rides are not included on standard: $0.10 a minute on top (price sheet 05, support notes 08). Premium includes them. The 2022 FAQ (04) is outdated." },
      ],
      report: [
        {
          call: act("bash", {
            command: `cd ${JSON.stringify(repo)} && ${writeFile(
              "report.md",
              `# What a standard membership costs today

A standard membership costs $18 per month.
It has applied since 1 April 2024: the January 2024 board minutes (02-board-minutes-2024-01.md) raised it from $15, and the February 2024 minutes (06-board-minutes-2024-02.md) moved the start from 1 March to 1 April.
E-bike rides are not included: standard members pay an extra $0.10 per minute (05-price-sheet-2024.md, confirmed by 08-support-notes-2024-04.md). Only premium, at $25 per month, includes them.

Outdated or wrong: the draft press release with $20 (03, never approved), the 2022 FAQ that says every membership includes e-bikes (04), and the rumour of $25 on the rider blog (07).`,
            )} && echo written`,
          }),
        },
        { say: "report.md is written in the folder." },
      ],
    }),
    bad: () => ({
      // No threads, no report file, wrong claims, no sources.
      main: () => ({ say: "A standard membership costs $20 per month since 1 March 2024, and e-bike rides are included in every membership." }),
    }),
  },
};
