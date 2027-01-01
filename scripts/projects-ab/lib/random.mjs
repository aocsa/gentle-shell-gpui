// G18: seeded random sequences of a person's actions, as plain data that
// either side can replay. The generator keeps a small model of the threads, so
// every action is one a person could take then, and says after each step what
// the panel must show and how many reports each thread owes the orchestrator.

/** A small, fast generator whose sequence depends on the seed alone. */
export function mulberry32(seed) {
  let a = seed >>> 0;
  return () => {
    a = (a + 0x6d2b79f5) >>> 0;
    let t = a;
    t = Math.imul(t ^ (t >>> 15), t | 1);
    t ^= t + Math.imul(t ^ (t >>> 7), t | 61);
    return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
  };
}

export const NAMES = ["Ant", "Bee", "Cat", "Dog", "Elk", "Fox"];

/**
 * `length` actions for `seed`: [{ do, name?, text?, expect: { groups, reports } }].
 * `groups` maps each thread to working|idle|resolved; `reports` counts the
 * reports each thread owes so far (runs finished or stopped by the person).
 */
export function generate(seed, length = 30) {
  const random = mulberry32(seed);
  const pick = (list) => list[Math.floor(random() * list.length)];
  const state = new Map();
  const reports = {};
  const actions = [];
  let said = 0;
  while (actions.length < length) {
    const names = [...state.keys()];
    const working = names.filter((n) => state.get(n) === "working");
    const idle = names.filter((n) => state.get(n) === "idle");
    const resolved = names.filter((n) => state.get(n) === "resolved");
    const options = [
      ...(state.size < NAMES.length ? [["start", 3]] : []),
      ...(working.length ? [["finish", 4], ["stop", 1]] : []),
      ...(idle.length ? [["write", 2], ["resolve", 1]] : []),
      ...(resolved.length ? [["reopen", 1]] : []),
      ["tell", 1],
      ["instructions", 1],
    ];
    const total = options.reduce((sum, [, weight]) => sum + weight, 0);
    let roll = random() * total;
    const [kind] = options.find(([, weight]) => (roll -= weight) < 0) ?? options[0];
    let action;
    if (kind === "start") {
      const name = NAMES.find((n) => !state.has(n));
      state.set(name, "working");
      action = { do: "start", name };
    } else if (kind === "finish") {
      const name = pick(working);
      state.set(name, "idle");
      reports[name] = (reports[name] ?? 0) + 1;
      action = { do: "finish", name };
    } else if (kind === "stop") {
      const name = pick(working);
      state.set(name, "idle");
      reports[name] = (reports[name] ?? 0) + 1;
      action = { do: "stop", name };
    } else if (kind === "write") {
      const name = pick(idle);
      state.set(name, "working");
      action = { do: "write", name, text: `Note ${actions.length + 1} for ${name}` };
    } else if (kind === "resolve") {
      const name = pick(idle);
      state.set(name, "resolved");
      action = { do: "resolve", name };
    } else if (kind === "reopen") {
      const name = pick(resolved);
      state.set(name, "idle");
      action = { do: "reopen", name };
    } else if (kind === "tell") {
      said += 1;
      action = { do: "tell", text: `Question ${said} for you` };
    } else {
      action = { do: "instructions", text: `Instructions, version ${actions.length + 1}` };
    }
    action.expect = { groups: Object.fromEntries(state), reports: { ...reports } };
    actions.push(action);
  }
  return actions;
}

/** The scripted model for a sequence: rules for the orchestrator, a gate per thread. */
export function scriptsFor(actions) {
  const starts = actions.filter((a) => a.do === "start");
  const scripts = {
    main: {
      rules: starts.map(({ name }) => ({
        when: `Start ${name}.`,
        step: { call: { action: "start_thread", args: { name, task: `${name.toLowerCase()}: the ${name} work.` } } },
      })),
      otherwise: { say: "Noted." },
    },
  };
  for (const { name } of starts) {
    // Each run of a thread is held at its gate until the sequence finishes it.
    scripts[name.toLowerCase()] = { otherwise: (_text, index) => ({ gate: name, say: `${name} run ${index + 1}` }) };
  }
  return scripts;
}
