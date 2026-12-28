// The build slot limit of a host for NeoTech/agent-swarm#389, #668, #677 and #679: the setting of the host (off, a fixed number, or load), a pure step rule for the load and its stored value; the rule is the proposal of those issues, no outside source.

import type { LogStorage } from "./log.js";
import type { BuildLimit, HostGroup, HostView } from "./host_snapshot.js";

/** The number that the build queue of a host reported, and the broker time of that report in ms. */
export interface FreeBuilds {
  builds: number;
  at: number;
}

/** One host as the build queue sees it. */
export interface BuildHost {
  host: string;
  /** `off`: a slot is a record only. `fixed`: the number of the host. `load`: the broker steps the limit. */
  mode: "off" | "fixed" | "load";
  /** The slots that the host gives now. With `off` it is `MAX_SLOTS`, the highest slot number. */
  limit: number;
  /** The highest value of `limit` in this mode. */
  max: number;
  /** The slots that the host can probably run now. It ranks the hosts for `any` and never refuses a slot. */
  guess: number;
  /** The builds that the host said it can start (NeoTech/agent-swarm#679). With it the broker does not use `guess`. */
  free: FreeBuilds | null;
  stale: boolean;
  load_1m: number | null;
  cores: number;
}

/** The highest slot number: the slot key allows `n` from 1 to 999 (`build_rules.ts`). */
export const MAX_SLOTS = 999;

const slots = (n: number): number => Math.min(MAX_SLOTS, Math.max(1, n));

/**
 * The setting of a host: the one of the newest snapshot that has one, else `off` (NeoTech/agent-swarm#677). The agents of
 * one host have their own settings folders. Thus an agent with no setting does not end the setting of a different agent.
 */
export function buildSetting(agents: readonly Pick<HostView, "build_limit">[]): BuildLimit {
  return agents.find((view) => view.build_limit !== null)?.build_limit ?? "off";
}

/**
 * The free builds of a host: from the newest snapshot that has the number and is not stale, else `null`. As for the
 * setting, an agent that does not send the number does not end the number of a different agent of the host.
 */
export function freeBuilds(agents: readonly Pick<HostView, "free_builds" | "stale" | "at">[]): FreeBuilds | null {
  for (const view of agents)
    if (typeof view.free_builds === "number" && !view.stale)
      return { builds: view.free_builds, at: Date.parse(view.at) };
  return null;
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

/** The stored load limit of each host and the broker time of the snapshot that set it. */
export class BuildLimits {
  constructor(private readonly storage: LogStorage) {
    storage.sql.exec(
      "CREATE TABLE IF NOT EXISTS build_limits (host TEXT PRIMARY KEY, slots INTEGER NOT NULL, seen_ms INTEGER NOT NULL)",
    );
  }

  /** The limit from the load of a host, between `minLimit` and its cores. A newer fresh snapshot steps it once. */
  private loadLimit(host: string, view: HostView, waited: boolean): number {
    const max = slots(view.cores);
    const at = Date.parse(view.at);
    const row = this.storage.sql.exec("SELECT slots, seen_ms FROM build_limits WHERE host = ?", host).toArray()[0];
    const kept = row === undefined ? max : clamp(Number(row["slots"]), max, view.cores);
    if (view.stale || (row !== undefined && at <= Number(row["seen_ms"]))) return kept;
    const limit = stepLimit(kept, max, view.load_1m, view.cores, waited);
    this.storage.sql.exec(
      "INSERT INTO build_limits (host, slots, seen_ms) VALUES (?, ?, ?) ON CONFLICT(host) DO UPDATE SET slots = excluded.slots, seen_ms = excluded.seen_ms",
      host,
      limit,
      at,
    );
    return limit;
  }

  /**
   * The hosts with their limits now. A fixed number is the limit. With `load` the newest snapshot of a host steps the
   * limit once, when it is newer than the one that set the stored limit. Snapshots between two calls count once. A stale
   * snapshot does not step the limit, but the lowest limit and the maximum also apply then. With `off` the same value is
   * only the guess that ranks the host. The broker clock decides on stale and on newer. `waited` says whether an agent in
   * the waiting line can use the host.
   */
  resolve(groups: readonly HostGroup[], waited: (host: string) => boolean): BuildHost[] {
    return this.storage.transactionSync(() =>
      groups.flatMap((group): BuildHost[] => {
        const view = group.agents[0];
        if (view === undefined) return [];
        const free = freeBuilds(group.agents);
        const about = { host: group.host, free, stale: view.stale, load_1m: view.load_1m, cores: view.cores };
        const setting = buildSetting(group.agents);
        if (typeof setting === "number") {
          const limit = slots(setting);
          return [{ ...about, mode: "fixed", limit, max: limit, guess: limit }];
        }
        const guess = this.loadLimit(group.host, view, waited(group.host));
        if (setting === "load") return [{ ...about, mode: "load", limit: guess, max: slots(view.cores), guess }];
        return [{ ...about, mode: "off", limit: MAX_SLOTS, max: MAX_SLOTS, guess }];
      }),
    );
  }
}
