// What side A's page shows, read in the browser: functions passed to
// `page.evaluate`, so they must not close over anything.

/** The Threads tab as the person sees it: groups in order, each thread's row. */
export function readPanel() {
  // What a person sees of `element`, as words: only what is drawn. Left out: what isn't rendered or can't be seen
  // (display: none, hidden, no opacity), and what is clipped to nothing (a box of at most one pixel that hides its
  // overflow, `clip: rect(0 0 0 0)`, `clip-path: inset(50%)`: the screen-reader-only pattern). `skip` names parts to
  // leave out too. Blocks stand apart by a space, as innerText puts them on lines of their own. (innerText alone
  // won't do: of an element that isn't rendered it answers all its text, as textContent does.)
  const drawn = (element, skip) => {
    if (!element) return "";
    const out = [];
    const walk = (node) => {
      if (node.nodeType === Node.TEXT_NODE) return void out.push(node.data);
      if (node.nodeType !== Node.ELEMENT_NODE || (skip && node.matches(skip))) return;
      const style = getComputedStyle(node);
      // A box-less wrapper shows its children, each judged on its own.
      if (style.display === "contents") return void [...node.childNodes].forEach(walk);
      if (!node.checkVisibility({ checkOpacity: true, checkVisibilityCSS: true, opacityProperty: true, visibilityProperty: true })) return;
      if (/^rect\(0px,? 0px,? 0px,? 0px\)$/.test(style.clip) || /^inset\((50|100)%\)$/.test(style.clipPath)) return;
      const box = node.getBoundingClientRect();
      if ((box.width <= 1 && style.overflowX !== "visible") || (box.height <= 1 && style.overflowY !== "visible")) return;
      if (node.tagName === "BR") return void out.push(" ");
      const block = !/^inline/.test(style.display);
      if (block) out.push(" ");
      [...node.childNodes].forEach(walk);
      if (block) out.push(" ");
    };
    walk(element);
    return out.join("").replace(/\s+/g, " ").trim();
  };
  const text = (element) => drawn(element);
  const panel = document.querySelector("[data-projects-panel]");
  if (panel === null) return null;
  const groups = [...panel.querySelectorAll("[data-projects-group]")].map((section) => ({
    group: section.getAttribute("data-projects-group"),
    threads: [...section.querySelectorAll("[data-projects-row-of]")].map((row) => {
      const button = row.querySelector("[data-projects-thread]");
      // The plugin's style classes keep their names: `…_threadName`, `…_threadLine`.
      const name = text(button?.querySelector('[class*="_threadName"]'));
      const line = text(button?.querySelector('[class*="_threadLine"]'));
      const asks = [...row.querySelectorAll("[data-projects-ask]")];
      return {
        name,
        line,
        question: asks.length === 0 ? null : text(asks[0].querySelector("[data-projects-ask-words]")) || text(asks[0]),
        questions: asks.length,
        more_questions: text(row.querySelector("[data-projects-asks-more]")) || null,
        unread: row.querySelector("[data-projects-new-activity]") !== null,
        pulls: [...row.querySelectorAll("[data-projects-pull]")].map((pull) => ({
          state: pull.getAttribute("data-projects-pull"),
          label: pull.getAttribute("aria-label") ?? text(pull),
        })),
        machine: text(row.querySelector("[data-projects-machine]")) || null,
        quiet: text(row.querySelector("[data-projects-quiet] > span")) || null,
        stop: row.querySelector("[data-projects-stop]") !== null,
      };
    }),
  }));
  const badge =
    panel.querySelector('[data-projects-tabs] [role="img"][aria-label]')?.getAttribute("aria-label") ??
    [...document.querySelectorAll('[role="tab"]')].find((tab) => tab.textContent.includes("Project"))?.querySelector('[role="img"][aria-label]')?.getAttribute("aria-label");
  const amber = [...document.querySelectorAll("[data-projects-row]")].map((row) => ({
    project: text(row.querySelector("[data-coding-row-name]")) || text(row),
    needs: row.querySelector('[class*="_needsDot"]') !== null,
  }));
  const artifacts = [...panel.querySelectorAll("[data-projects-artifact]")].map((element) => ({
    name: text(element.querySelector('[class*="_artifactName"]')) || element.getAttribute("title"),
    kind: text(element.querySelector('[class*="_artifactKind"]')) || null,
    new: element.querySelector('[class*="_artifactNew"]') !== null,
  }));
  const empty = panel.querySelector("[data-projects-no-threads]") !== null;
  return { groups, badge: badge ?? null, amber, artifacts, empty };
}

/**
 * Everything a person sees in a conversation, in order: the person's messages, the agent's answers, thread lines
 * (work handed to threads, their reports with the words shown under them), tool activity, and any other block
 * ({ kind: "other", text }). `thread` reads a thread's own conversation, in its view; none, the orchestrator's.
 * The conversation draws only the rows in sight: it is scrolled through from its start, and each row kept once by
 * its key.
 */
export async function readChat(thread) {
  // What a person sees of `element`, as words: only what is drawn. Left out: what isn't rendered or can't be seen
  // (display: none, hidden, no opacity), and what is clipped to nothing (a box of at most one pixel that hides its
  // overflow, `clip: rect(0 0 0 0)`, `clip-path: inset(50%)`: the screen-reader-only pattern). `skip` names parts to
  // leave out too. Blocks stand apart by a space, as innerText puts them on lines of their own. (innerText alone
  // won't do: of an element that isn't rendered it answers all its text, as textContent does.)
  const drawn = (element, skip) => {
    if (!element) return "";
    const out = [];
    const walk = (node) => {
      if (node.nodeType === Node.TEXT_NODE) return void out.push(node.data);
      if (node.nodeType !== Node.ELEMENT_NODE || (skip && node.matches(skip))) return;
      const style = getComputedStyle(node);
      // A box-less wrapper shows its children, each judged on its own.
      if (style.display === "contents") return void [...node.childNodes].forEach(walk);
      if (!node.checkVisibility({ checkOpacity: true, checkVisibilityCSS: true, opacityProperty: true, visibilityProperty: true })) return;
      if (/^rect\(0px,? 0px,? 0px,? 0px\)$/.test(style.clip) || /^inset\((50|100)%\)$/.test(style.clipPath)) return;
      const box = node.getBoundingClientRect();
      if ((box.width <= 1 && style.overflowX !== "visible") || (box.height <= 1 && style.overflowY !== "visible")) return;
      if (node.tagName === "BR") return void out.push(" ");
      const block = !/^inline/.test(style.display);
      if (block) out.push(" ");
      [...node.childNodes].forEach(walk);
      if (block) out.push(" ");
    };
    walk(element);
    return out.join("").replace(/\s+/g, " ").trim();
  };
  const text = (element) => drawn(element);
  const view = thread === undefined ? null : document.querySelector("[data-projects-thread-view]");
  const main =
    thread === undefined
      ? [...document.querySelectorAll("[data-coding-session]")].find((element) => element.closest("[data-projects-thread-view]") === null)
      : view?.querySelector("section[data-transcript]");
  if (!main) return [];
  const scroller = [...main.querySelectorAll("[data-transcript-scroller]")].find((element) => thread !== undefined || element.closest("[data-projects-thread-view]") === null) ?? null;
  const rowsNow = () => [...(scroller ?? main).querySelectorAll("[data-row-key]")].filter((row) => thread !== undefined || row.closest("[data-projects-thread-view]") === null);
  const lineOf = (element) => {
    if (element.hasAttribute("data-projects-lines")) {
      // "3 threads · Alpha, …": the count and the first name it shows.
      const first = text(element).split("·")[1]?.split(",")[0]?.trim() ?? null;
      return { kind: "handed", count: Number(element.getAttribute("data-projects-lines")), first };
    }
    return { kind: "handed", names: [element.getAttribute("data-projects-line")] };
  };
  const itemsOf = (row) => {
    if (row.querySelector("[data-transcript-edge]")) return [];
    const report = row.querySelector("[data-projects-report]");
    if (report !== null) {
      const name = report.querySelector("[data-projects-line]")?.getAttribute("data-projects-line");
      return [{ kind: "report", names: [name], outcome: report.getAttribute("data-projects-report"), text: text(row.querySelector("[data-transcript-agent-output]")) }];
    }
    const own = row.querySelector("article[data-transcript-user]");
    if (own !== null) return [{ kind: "person", text: drawn(own, "time") }];
    const answer = row.querySelector("article[data-transcript-answer]");
    if (answer !== null) {
      // An answer that is only calls draws no words: nothing to see.
      const said = text(answer.querySelector("[data-transcript-markdown]"));
      return said ? [{ kind: "agent", text: said }] : [];
    }
    const lines = [...row.querySelectorAll("[data-projects-line], [data-projects-lines]")].filter(
      (element) => element.closest("[data-projects-line], [data-projects-lines]") === element || !element.parentElement.closest("[data-projects-lines]"),
    );
    if (lines.length > 0) return lines.map(lineOf);
    // A tool's activity, or what a call showed ("Started subagent Alpha, Failed"): the host's own way to show work.
    if (row.querySelector("[data-transcript-activity], [data-transcript-shown]")) return [{ kind: "activity" }];
    // A question to the person, with its state and answer: the person's to see.
    const words0 = text(row);
    if (/^Context compacted\b/.test(words0)) return [{ kind: "compaction" }];
    // The host's own word that a turn failed (after a restart: "The answer failed the link closed").
    if (/^The answer failed\b/.test(words0)) return [{ kind: "notice", text: words0 }];
    if (/^Question\b/.test(words0)) return [{ kind: "question", text: words0.replace(/^Question\s*/, "") }];
    const words = text(row);
    return words ? [{ kind: "other", text: words }] : [];
  };
  const seen = new Map();
  const keep = () => {
    for (const row of rowsNow()) if (!seen.has(row.getAttribute("data-row-key"))) seen.set(row.getAttribute("data-row-key"), { top: row.getBoundingClientRect().top + (scroller?.scrollTop ?? 0), items: itemsOf(row) });
  };
  const pause = (ms) => new Promise((done) => setTimeout(done, ms));
  if (scroller === null) keep();
  else {
    // Older rows are loaded once the top is reached: up again until the conversation stops growing.
    for (let n = 0, height = -1; n < 30 && (scroller.scrollHeight !== height || !scroller.querySelector("[data-transcript-edge]")); n++) {
      height = scroller.scrollHeight;
      scroller.scrollTop = 0;
      await pause(300);
      if (scroller.querySelector("[data-transcript-edge=start]") && scroller.scrollHeight === height) break;
    }
    for (let n = 0; n < 400; n++) {
      keep();
      if (scroller.scrollTop + scroller.clientHeight >= scroller.scrollHeight - 2) break;
      scroller.scrollTop += Math.max(100, Math.floor(scroller.clientHeight / 2));
      await pause(150);
    }
    keep();
    scroller.scrollTop = scroller.scrollHeight;
  }
  // Rows in the conversation's order: by their key's entry number where it has one, else where they stood.
  return [...seen.values()].toSorted((a, b) => a.top - b.top).flatMap(({ items }) => items);
}

/** The Context tab: instructions, memory, pinned and listed files. */
export function readContext() {
  // What a person sees of `element`, as words: only what is drawn. Left out: what isn't rendered or can't be seen
  // (display: none, hidden, no opacity), and what is clipped to nothing (a box of at most one pixel that hides its
  // overflow, `clip: rect(0 0 0 0)`, `clip-path: inset(50%)`: the screen-reader-only pattern). `skip` names parts to
  // leave out too. Blocks stand apart by a space, as innerText puts them on lines of their own. (innerText alone
  // won't do: of an element that isn't rendered it answers all its text, as textContent does.)
  const drawn = (element, skip) => {
    if (!element) return "";
    const out = [];
    const walk = (node) => {
      if (node.nodeType === Node.TEXT_NODE) return void out.push(node.data);
      if (node.nodeType !== Node.ELEMENT_NODE || (skip && node.matches(skip))) return;
      const style = getComputedStyle(node);
      // A box-less wrapper shows its children, each judged on its own.
      if (style.display === "contents") return void [...node.childNodes].forEach(walk);
      if (!node.checkVisibility({ checkOpacity: true, checkVisibilityCSS: true, opacityProperty: true, visibilityProperty: true })) return;
      if (/^rect\(0px,? 0px,? 0px,? 0px\)$/.test(style.clip) || /^inset\((50|100)%\)$/.test(style.clipPath)) return;
      const box = node.getBoundingClientRect();
      if ((box.width <= 1 && style.overflowX !== "visible") || (box.height <= 1 && style.overflowY !== "visible")) return;
      if (node.tagName === "BR") return void out.push(" ");
      const block = !/^inline/.test(style.display);
      if (block) out.push(" ");
      [...node.childNodes].forEach(walk);
      if (block) out.push(" ");
    };
    walk(element);
    return out.join("").replace(/\s+/g, " ").trim();
  };
  const text = (element) => drawn(element);
  const field = (name) => document.querySelector(`[data-projects-text="${name}"]`)?.value ?? null;
  const items = (list) =>
    [...document.querySelectorAll(`[data-projects-${list}] [data-projects-item]`)].map((element) => ({
      kind: element.getAttribute("data-projects-item"),
      name: text(element),
    }));
  return { instructions: field("instructions"), memory: field("memory"), pinned: items("pinned"), files: items("files") };
}
