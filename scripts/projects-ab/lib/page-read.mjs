// What side A's page shows, read in the browser: functions passed to
// `page.evaluate`, so they must not close over anything.

/** The Threads tab as the person sees it: groups in order, each thread's row. */
export function readPanel() {
  const text = (element) => (element?.textContent ?? "").replace(/\s+/g, " ").trim();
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

/** The lines of the orchestrator's conversation that name threads: work handed to them, and their reports. */
export function readChat() {
  const text = (element) => (element?.textContent ?? "").replace(/\s+/g, " ").trim();
  const main = [...document.querySelectorAll("[data-coding-session]")].find(
    (element) => element.closest("[data-projects-thread-view]") === null,
  );
  if (main === undefined) return [];
  return [...main.querySelectorAll("[data-projects-line], [data-projects-lines]")]
    .filter((element) => element.closest("[data-projects-thread-view]") === null)
    .filter((element) => element.closest("[data-projects-line], [data-projects-lines]") === element || !element.parentElement.closest("[data-projects-lines]"))
    .map((element) => {
      const report = element.closest("[data-projects-report]");
      if (report !== null) return { kind: "report", names: [element.getAttribute("data-projects-line")], outcome: report.getAttribute("data-projects-report") };
      if (element.hasAttribute("data-projects-lines")) {
        // "3 threads · Alpha, …": the count and the first name it shows.
        const first = text(element).split("·")[1]?.split(",")[0]?.trim() ?? null;
        return { kind: "handed", count: Number(element.getAttribute("data-projects-lines")), first };
      }
      return { kind: "handed", names: [element.getAttribute("data-projects-line")] };
    });
}

/** The Context tab: instructions, memory, pinned and listed files. */
export function readContext() {
  const text = (element) => (element?.textContent ?? "").replace(/\s+/g, " ").trim();
  const field = (name) => document.querySelector(`[data-projects-text="${name}"]`)?.value ?? null;
  const items = (list) =>
    [...document.querySelectorAll(`[data-projects-${list}] [data-projects-item]`)].map((element) => ({
      kind: element.getAttribute("data-projects-item"),
      name: text(element),
    }));
  return { instructions: field("instructions"), memory: field("memory"), pinned: items("pinned"), files: items("files") };
}
