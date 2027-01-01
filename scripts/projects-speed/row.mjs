// One run's row of the table, from its result.json.
/** One run's row. */
export function row(r) {
  const f = r.files ?? {};
  return {
    run: r.name, scenario: r.scenario, policy: r.policy, repeat: r.repeat, measured: r.measured,
    right: r.right?.after ?? null, rested: f.rested ?? null, restedWithoutWaits: f.restedWithoutWaits ?? null, waitedOnRunner: f.waitedOnRunner ?? null,
    firstWord: f.firstWord ?? null, quickWait: f.quick?.wait ?? null,
    hidden: r.verdict ? `${r.verdict.hidden.pass}/${r.verdict.hidden.tests}` : null, copyUntouched: r.verdict?.copyUntouched ?? null,
    threads: f.threadsStarted ?? null, main: r.placed?.main ?? null, fitsRule: r.placed?.fitsRule ?? null,
    costMain: +(r.cost?.main ?? 0).toFixed(3), costThreads: +(r.cost?.threads ?? 0).toFixed(3), tokensMain: r.cost?.tokensMain ?? 0, tokensThreads: r.cost?.tokensThreads ?? 0,
    subagents: f.subagents?.count ?? 0, answers: r.answers?.length ?? 0, load: `${r.loadStart} → ${r.loadEnd}`, failure: r.failures?.[0]?.split("\n")[0] ?? null,
  };
}
