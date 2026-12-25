// The build slot limit of a host for NeoTech/agent-swarm#389 and #668: a pure step rule and the stored limit of each host; the rule is the proposal of those issues, no outside source.

import type { LogStorage } from "./log.js";
import type { HostGroup, HostView } from "./host_snapshot.js";

/** One host as the build queue sees it. */
export interface BuildHost {
  host: string;
  /** The slots that the host gives now: the stored limit, at least `minLimit`, at most `max`. */
  limit: number;
  /** The configured maximum: `build_limit` of the newest snapshot, else its core count. */
  max: number;
  stale: boolean;
  load_1m: number | null;
  cores: number;
}

/** The highest slot number: the slot key allows `n` from 1 to 999 (`build_rules.ts`). */
export const MAX_SLOTS = 999;

/** The configured maximum of a host: the `build_limit` that its monitor reports, else the core count. From 1 to 999. */
export function buildMax(snapshot: Pick<HostView, "build_limit" | "cores">): number {
  return Math.min(MAX_SLOTS, Math.max(1, snapshot.build_limit ?? snapshot.cores));
}

/** The threads that one build slot needs, for the lowest limit of a host (NeoTech/agent-swarm#668). */
const CORES_PER_SLOT = 8;

/** With an agent in the waiting line, the limit goes up below this part of the threads (NeoTech/agent-swarm#668). */
const WAITED_LOAD = 0.8;

/** The lowest limit of a host: one slot for each 8 threads, at least 1, never above `max`. The load does not count. */
export function minLimit(max: number, cores: number): number {
  return Math.min(max, Math.max(1, Math.floor(cores / CORES_PER_SLOT)));
}

const clamp = (limit: number, max: number, cores: number): number =>
  Math.min(max, Math.max(minLimit(max, cores), limit));

/**
 * The next limit after one fresh snapshot. Lower by one when the load is above the thread count. Higher by one when it
 * is below half of it, or below 0.8 of it while an agent waits for this host (`waited`). Else unchanged. Never below
 * `minLimit`, never above `max`. A load that is not known keeps the limit.
 */
export function stepLimit(previous: number, max: number, load: number | null, cores: number, waited: boolean): number {
  const kept = clamp(previous, max, cores);
  if (load === null) return kept;
  if (load > cores) return clamp(kept - 1, max, cores);
  if (load < cores * (waited ? WAITED_LOAD : 0.5)) return clamp(kept + 1, max, cores);
  return kept;
}

/** The stored limit of each host and the broker time of the snapshot that set it. */
export class BuildLimits {
  constructor(private readonly storage: LogStorage) {
    storage.sql.exec(
      "CREATE TABLE IF NOT EXISTS build_limits (host TEXT PRIMARY KEY, slots INTEGER NOT NULL, seen_ms INTEGER NOT NULL)",
    );
  }

  /**
   * The hosts with their limits now. The newest snapshot of a host steps the limit once, when it is newer than the one
   * that set the stored limit. Snapshots between two calls count once. A stale snapshot does not step the limit,
   * but the lowest limit and the maximum also apply then. The broker clock decides on stale and on newer. `waited` says
   * whether an agent in the waiting line can use the host.
   */
  resolve(groups: readonly HostGroup[], waited: (host: string) => boolean): BuildHost[] {
    return this.storage.transactionSync(() =>
      groups.flatMap((group) => {
        const view = group.agents[0];
        if (view === undefined) return [];
        const max = buildMax(view);
        const at = Date.parse(view.at);
        const row = this.storage.sql
          .exec("SELECT slots, seen_ms FROM build_limits WHERE host = ?", group.host)
          .toArray()[0];
        let limit = row === undefined ? max : clamp(Number(row["slots"]), max, view.cores);
        if (!view.stale && (row === undefined || at > Number(row["seen_ms"]))) {
          limit = stepLimit(limit, max, view.load_1m, view.cores, waited(group.host));
          this.storage.sql.exec(
            "INSERT INTO build_limits (host, slots, seen_ms) VALUES (?, ?, ?) ON CONFLICT(host) DO UPDATE SET slots = excluded.slots, seen_ms = excluded.seen_ms",
            group.host,
            limit,
            at,
          );
        }
        return [{ host: group.host, limit, max, stale: view.stale, load_1m: view.load_1m, cores: view.cores }];
      }),
    );
  }
}
