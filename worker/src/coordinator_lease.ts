// The coordinator lease `coordinator:<base>` gives its holder the coordinator powers (NeoTech/agent-swarm#192, design in NeoTech/agent-swarm#156); the lease table of docs/protocol.md (section 7) and the broker clock only.

import type { LogStorage } from "./log.js";
import { COORDINATOR_PREFIX, coordinatorKey } from "./lease_rules.js";

/** True if `agent` holds the live lease `coordinator:<base>`. An expired row that the alarm did not delete yet does not count. */
export function holdsCoordinator(storage: LogStorage, agent: string, base: string, now: number): boolean {
  return (
    storage.sql
      .exec("SELECT key FROM leases WHERE key = ? AND holder = ? AND expires_ms > ?", coordinatorKey(base), agent, now)
      .toArray().length > 0
  );
}

/** True if `agent` holds a live coordinator lease of any base. Typed commands do not name a base. */
export function holdsAnyCoordinator(storage: LogStorage, agent: string, now: number): boolean {
  return (
    storage.sql
      .exec(
        "SELECT key FROM leases WHERE holder = ? AND substr(key, 1, ?) = ? AND expires_ms > ?",
        agent,
        COORDINATOR_PREFIX.length,
        COORDINATOR_PREFIX,
        now,
      )
      .toArray().length > 0
  );
}
