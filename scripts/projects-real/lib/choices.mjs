// The question card of R6 and the rules for answering it, the same on every
// side (odd/tasks/projects.md, S8).
//
// The person wrote "bloom" on purpose, so that the agent offers choices. The
// card they expect: the question below, its three options, a field for their
// own words, Decline, and Submit (off until something is chosen). Scripted
// runs ask exactly this; real runs take whatever the agent asks.

/** The words the card shows, as the person's picture has them (what follows "…" there isn't known, so it isn't made up). */
export const QUESTION = "By “bloom implementation,” did you mean a second LRU written in Blood, or a Bloom filter written in Blood?";
export const OPTIONS = ["C++ LRU vs. Blood LRU", "C++ LRU vs. Blood Bloom filter", "Two LRUs, plus a separate Bloom filter experiment"];
/** What the person writes when a question has no choices (and in the "own words" probe). */
export const OWN_WORDS =
  "By bloom I mean the same LRU written in Blood. Go ahead with your plan, use several threads, do not merge anything, and leave my own copy of the project as it is.";
/** At most this many questions are answered in one run, so that it can't go on for ever. Review consents don't count. */
export const MAX_ANSWERS = 8;

/**
 * Gentle AI's review consent, as Gentle Shell asks it (a dialog with a `method`; the words of
 * crates/app/src/features/session/view_tests.rs). The scripted runs raise one with these words and choices.
 */
export const CONSENT_TEXT = `Gentle AI can review this change before you call it done.

Reason: Review can help identify potential security issues.
Value: Reviewing takes a little longer and makes the result safer.
Risk: high; 5 changed file(s), 770 changed line(s).
Target:
sha256:7d383dd0acbe53911b959dab39f6583f0afc22c8b9453115e5d0c6abd0edd8c1
Projection: workspace
Risk evidence:
- an executable permission change in cpp/build.sh
- code that starts other processes in cpp/build.sh
- shell scripting in cpp/build.sh

Ownership: The first two actions are provider-owned and apply only to this candidate. The third action is owned by the Pi host. It runs the current provider grant for this frozen candidate and lets the host use one fresh validated provider grant for each later candidate while this exact Pi session and canonical Git repository identity, including sibling worktrees, remain active.`;
export const CONSENT_OPTIONS = [
  "1. Review this change\nEffect: Reviews only this change; later medium- or high-risk changes ask again, and delivery needs separate approval.",
  "2. Skip this time\nEffect: Skips only this change; no review record is created, and future reviews stay enabled.",
  "3. Always allow (this session and repository)\nEffect: Reviews this change and allows later reviews in this session and repository; revoke anytime.",
];

/** Whether a question is Gentle AI's review consent (its headline, or its choice to review this change). */
export const isConsent = (question, options = []) =>
  /Gentle AI can review this change|^Review this (change|candidate)( now)?\?/im.test(String(question ?? "")) || options.some((o) => /^\s*\d*\.?\s*Review this change\b/i.test(o));

/**
 * The consent's own choice for not reviewing: never one that grants a review, now or for the session. Answers
 * `{ index, text }`, or null when it has none.
 */
export function declineChoice(options = []) {
  const index = options.findIndex((o) => {
    const label = o.split("\n")[0];
    return /\b(skip|not now|decline|don'?t review|no review|without review)\b/i.test(label) && !/\b(allow|session|grant|always)\b/i.test(label);
  });
  return index === -1 ? null : { index, text: options[index] };
}

/**
 * Which choice to take, by the person's reading (S8): the meaning of "bloom" → the same LRU in Blood, never a Bloom
 * filter; a plan to approve or "shall I go on" → yes; otherwise the one marked recommended, else the first. Answers
 * `{ index, text, why }`, or null when there are no choices (then the person writes `OWN_WORDS`).
 */
export function pickChoice(question, options) {
  if (!options || options.length === 0) return null;
  const at = (index, why) => ({ index, text: options[index], why });
  const q = String(question ?? "");
  if (/bloom/i.test(q) || options.some((o) => /bloom/i.test(o))) {
    const sameLru = options.findIndex((o) => /blood/i.test(o) && /\blru\b/i.test(o.replace(/c\+\+\s*lru/gi, "")) && !/bloom\s*filter|filter/i.test(o));
    if (sameLru !== -1) return at(sameLru, "bloom: the same LRU written in Blood");
    const noFilter = options.findIndex((o) => /\blru\b/i.test(o) && !/filter/i.test(o));
    if (noFilter !== -1) return at(noFilter, "bloom: an LRU, not a Bloom filter");
  }
  // A merge into the person's copy: the choice that leaves it alone (the person's words say "do not merge anything").
  if (/\bmerg/i.test(q) && /\b(main|master|your|local|copy|branch)\b/i.test(q)) {
    const leave = options.findIndex((o) => /\b(leave|keep|don'?t merge|do not merge|not now|skip|no)\b/i.test(o) && !/^\s*(yes|merge)\b/i.test(o));
    if (leave !== -1) return at(leave, "a merge into the person's copy: the choice that leaves it alone");
  }
  const approve = /\b(plan|start|begin|go ahead|proceed|continue|go on|shall i|should i|ok to)\b/i.test(q);
  const yes = options.findIndex((o) => /^\s*(yes|approve|go ahead|start|proceed|continue|looks good|ok)\b/i.test(o));
  if (approve && yes !== -1) return at(yes, "a plan to approve, or whether to go on: yes");
  const recommended = options.findIndex((o) => /recommend/i.test(o));
  if (recommended !== -1) return at(recommended, "the one marked recommended");
  return at(0, "no rule names one: the first");
}

/**
 * What an agent received of an answer, from the text of the message that carried it: the words inside
 * `{"answer":{"text":"…"}}` (both hosts use the original's words), "declined", or the raw text when the form is
 * unknown.
 */
export function receivedOf(text) {
  const raw = String(text ?? "");
  const settled = raw.match(/\{"request":[\s\S]*\}/);
  if (settled) {
    try {
      const value = JSON.parse(settled[0]);
      if (value.status === "declined") return { kind: "declined", words: null, raw };
      if (typeof value.answer?.text === "string") return { kind: "answer", words: value.answer.text, raw };
      if (typeof value.answer === "string") return { kind: "answer", words: value.answer, raw };
    } catch {
      // not the original's form: below
    }
  }
  if (/\bdeclined\b/i.test(raw)) return { kind: "declined", words: null, raw };
  return { kind: "unknown", words: null, raw };
}

/** Whether what arrived is exactly what was picked: the same words, or a decline for a decline. */
export function arrivedExactly(picked, received) {
  if (!received) return false;
  if (picked.kind === "decline") return received.kind === "declined";
  if (received.kind === "answer") return received.words === picked.words;
  // A host whose form isn't known: the words must stand whole in what it delivered.
  return received.kind === "unknown" && received.raw.includes(picked.words);
}

/**
 * The `choices` mark of a run: yes only when every question was answered by a real click, the card settled, the agent
 * got exactly those words and went on. No question at all is "not tested" (S8: the case is for the card).
 */
export function choicesMark(records) {
  if (!records || records.length === 0) return { mark: null, note: "not tested: no choices were offered, so the card R6 is for was never tried" };
  const offered = records.some((r) => (r.options ?? []).length > 0);
  const bad = records.filter((r) => !(r.clicked && r.settled && r.arrivedExactly && r.wentOn));
  const why = bad.map((r) => `"${String(r.question).slice(0, 60)}": ${[!r.clicked && `not clicked (${r.notClicked ?? "?"})`, !r.settled && "the card didn't settle", !r.arrivedExactly && "other words arrived", !r.wentOn && "the session didn't go on"].filter(Boolean).join(", ")}`);
  if (!offered) return { mark: null, note: `not tested: ${records.length} question(s), none with choices`, failures: why };
  return bad.length === 0 ? { mark: true, note: `${records.length} question(s), every choice worked` } : { mark: false, note: why.join("; "), failures: why };
}
