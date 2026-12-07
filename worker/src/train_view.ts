// The merge trains in the `list` answer of the queue (NeoTech/agent-swarm#349, docs/decisions/349-merge-train.md section 5): shown only while train mode is on or a train is live.
import type { Train } from "./train_state.js";
import type { State } from "./workflow_state.js";

/** `{ trains }` while the rule is on or a train is live; else nothing, so a classic channel answers as before. */
export function liveTrains(s: State): { trains?: Train[] } {
  const live = s.train?.live ?? [];
  return s.rules.train === true || live.length > 0 ? { trains: live } : {};
}
