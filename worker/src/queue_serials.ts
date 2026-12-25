// The limit of the serials of the queue (NeoTech/agent-swarm#642): an entry id, a train id and a candidate number stay exact integers; the state is that of worker/src/workflow_state.ts, ECMAScript Number.MAX_SAFE_INTEGER.

import { MAX_COUNTER } from "./log_limits.js";
import type { State } from "./workflow_state.js";

type Serials = Pick<State, "entries" | "serial" | "train">;

/**
 * Give the entries, the trains and the candidates new numbers from 1 when
 * their serial is past MAX_COUNTER (a snapshot that an older broker
 * restored). The order stays. It changes and returns `state`.
 */
export function repairSerials<T extends Serials>(state: T): T {
  const trains = state.train?.live ?? [];
  if (state.serial > MAX_COUNTER) {
    const old = new Map(state.entries.map((e) => [e, e.id]));
    // A sort on equal numbers keeps the place in the list.
    [...state.entries].sort((a, b) => a.id - b.id).forEach((e, i) => (e.id = i + 1));
    for (const m of trains.flatMap((t) => t.members)) {
      const mine = state.entries.find((e) => e.kind === "merge" && e.pr === m.pr && old.get(e) === m.entry);
      if (mine !== undefined) m.entry = mine.id;
    }
    state.serial = state.entries.length;
  }
  if (state.train !== undefined && state.train.serial > MAX_COUNTER) {
    [...trains]
      .sort((a, b) => a.id - b.id)
      .forEach((t, i) => {
        t.id = i + 1;
        for (const e of state.entries) if (t.members.some((m) => m.entry === e.id)) e.train = t.id;
      });
    state.train.serial = trains.length;
  }
  for (const t of trains) {
    if (t.serial <= MAX_COUNTER) continue;
    [...t.candidates].sort((a, b) => a.n - b.n).forEach((c, i) => (c.n = i + 1));
    t.serial = t.candidates.length;
  }
  return state;
}
