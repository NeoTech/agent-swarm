// The coordinator lease `coordinator:main` gives its holder the coordinator powers (NeoTech/agent-swarm#192, design in NeoTech/agent-swarm#156); the lease table of docs/protocol.md (section 7) and the broker clock only.

import type { LogStorage } from "./log.js";
import { COORDINATOR_KEY } from "./lease_rules.js";
import { type Caller, permits } from "./token_rules.js";

/**
 * True if the caller is the coordinator of the channel: its token can hold a
 * lease (so a `sender`, `reader` or `console` token with the same agent name
 * gets nothing), and its agent holds the live lease `coordinator:main`. An
 * expired row that the alarm did not delete yet does not count.
 */
export function isCoordinator(storage: LogStorage, caller: Caller, now: number): boolean {
  return (
    permits(caller.role, "lease") &&
    storage.sql
      .exec(
        "SELECT key FROM leases WHERE key = ? AND holder = ? AND expires_ms > ?",
        COORDINATOR_KEY,
        caller.agent,
        now,
      )
      .toArray().length > 0
  );
}
