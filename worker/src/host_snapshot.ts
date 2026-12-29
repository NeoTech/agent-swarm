// Host snapshots of NeoTech/agent-swarm#364: a fixed schema of host numbers for each agent, its history, stale and flag rules; Cloudflare Durable Objects SQLite docs, RFC 3339 times, broker clock only (docs/protocol.md, section 29).
import type { LogStorage } from "./log.js";
import { type Result, refuse } from "./protocol.js";

/** A snapshot older than this (broker clock) is stale: three missed heartbeats of `coor monitor`. */
export const HOST_STALE_MS = 15 * 60 * 1000;
/** The broker keeps the snapshots of one agent for this time. */
export const HOST_KEEP_MS = 24 * 60 * 60 * 1000;
/** The most snapshots of one agent in the history: two hours at one heartbeat in five minutes. */
export const HOST_HISTORY = 24;
/** The largest request body of the host route, in bytes. */
export const MAX_HOST_BYTES = 2048;

export const RUNNER_STATES = ["idle", "busy", "none"] as const;
export const CAPACITY_LEVELS = ["none", "review-only", "one-build", "full"] as const;
/** The endpoint states of a local model: the words of the #355 preflight record. */
export const ENDPOINT_STATES = ["up", "down"] as const;
export const USAGE_TOOLS = ["claude", "agy", "codex", "grok"] as const;

/** An opaque host label: lower-case letters, digits and hyphens. It cannot hold a host name with dots, a path or a token. */
export const HOST_LABEL = /^[a-z0-9][a-z0-9-]{0,31}$/;
const RFC3339 = /^\d{4}-\d{2}-\d{2}T\d{2}:\d{2}:\d{2}(?:\.\d{1,9})?(?:Z|[+-]\d{2}:\d{2})$/;
const MAX_COUNT = 1_000_000;
/** 2^40 MB (about 1 EB): a large volume is still a valid value (review of #369). */
const MAX_MB = 2 ** 40;

/** The usage of the agent's own tool, from its last `coor preflight` (#358: its own tool only). */
export interface UsageReading {
  tool: (typeof USAGE_TOOLS)[number];
  percent: number;
  resets_at: string | null;
  measured_at: string;
}

export const USAGE_WINDOWS = ["session_5h", "week", "week_model"] as const;
/** The most windows in one snapshot: three names and a few model families for `week_model` (#374). */
export const MAX_WINDOWS = 6;
const WINDOW_KEYS = ["window", "model", "percent", "resets_at", "measured_at"];
const MODEL_WORD = /^[a-z0-9][a-z0-9._-]{0,31}$/;

/**
 * One usage window of a sub (#374). `percent` is `null` for a window the tool profile has and the agent did not
 * measure; a window that the profile does not have is absent from the list. `model` is for `week_model` only.
 */
export interface UsageWindow {
  window: (typeof USAGE_WINDOWS)[number];
  model: string | null;
  percent: number | null;
  resets_at: string | null;
  measured_at: string;
}

/** The words of `build_limit` that are not a number (#677): no limit, or the limit from the load. */
export const BUILD_LIMIT_WORDS = ["off", "load"] as const;
export type BuildLimit = number | (typeof BUILD_LIMIT_WORDS)[number];

/** One host snapshot as the agent sends it. Each field has a fixed type; there is no free text. */
export interface HostSnapshot {
  host: string;
  measured_at: string;
  load_1m: number | null;
  cores: number;
  memory_free_mb: number | null;
  disk_free_mb: number | null;
  builds: number | null;
  /** The build slot setting of the host (docs/protocol.md, section 30). `null`: this agent has no setting. */
  build_limit: BuildLimit | null;
  /** The builds that the build queue of the host can start now (#679). `null`: this agent did not measure it. */
  free_builds: number | null;
  runner: (typeof RUNNER_STATES)[number] | null;
  usage: UsageReading | null;
  /** The windows of #374: `null` without a reading, `[]` for a local model (no window), else one entry for each window of the profile. */
  windows: UsageWindow[] | null;
  capacity: (typeof CAPACITY_LEVELS)[number] | null;
  endpoint: (typeof ENDPOINT_STATES)[number] | null;
  reply_to: number | null;
}

const KEYS: readonly (keyof HostSnapshot)[] = [
  "host",
  "measured_at",
  "load_1m",
  "cores",
  "memory_free_mb",
  "disk_free_mb",
  "builds",
  "build_limit",
  "free_builds",
  "runner",
  "usage",
  "windows",
  "capacity",
  "endpoint",
  "reply_to",
];
const USAGE_KEYS = ["tool", "percent", "resets_at", "measured_at"];

const isRecord = (value: unknown): value is Record<string, unknown> =>
  typeof value === "object" && value !== null && !Array.isArray(value);
const isTime = (value: unknown): value is string =>
  typeof value === "string" && value.length <= 40 && RFC3339.test(value) && Number.isFinite(Date.parse(value));
const isWhole = (value: unknown, min: number, max: number): value is number =>
  typeof value === "number" && Number.isSafeInteger(value) && value >= min && value <= max;
const oneOf = <T extends string>(list: readonly T[], value: unknown): value is T =>
  typeof value === "string" && (list as readonly string[]).includes(value);

/** One window as the broker keeps it, or `null` when it is damaged. A damaged window never refuses the snapshot. */
function parseWindow(value: unknown): UsageWindow | null {
  if (!isRecord(value) || Object.keys(value).some((key) => !WINDOW_KEYS.includes(key))) return null;
  if (!oneOf(USAGE_WINDOWS, value["window"])) return null;
  const model = value["model"] ?? null;
  const percent = value["percent"] ?? null;
  const resets = value["resets_at"] ?? null;
  if (percent !== null && (typeof percent !== "number" || !Number.isFinite(percent) || percent < 0 || percent > 100))
    return null;
  if (model !== null && (value["window"] !== "week_model" || typeof model !== "string" || !MODEL_WORD.test(model)))
    return null;
  // A model window with a reading names its family; one without a reading may not.
  if (value["window"] === "week_model" && model === null && percent !== null) return null;
  if (resets !== null && !isTime(resets)) return null;
  if (!isTime(value["measured_at"])) return null;
  // `resets_at` is always null without a `percent` (docs/protocol.md, section 29).
  return {
    window: value["window"],
    model,
    percent,
    resets_at: percent === null ? null : resets,
    measured_at: value["measured_at"],
  };
}

/** The windows of a snapshot: a damaged window and a repeated window are dropped alone; the rest stay. */
function parseWindows(list: unknown[]): UsageWindow[] {
  const seen = new Set<string>();
  const kept: UsageWindow[] = [];
  for (const item of list) {
    const window = parseWindow(item);
    if (window === null) continue;
    const key = `${window.window}/${window.model ?? ""}`;
    if (seen.has(key)) continue;
    seen.add(key);
    kept.push(window);
  }
  return kept;
}

const BAD = (message: string): Result<HostSnapshot> => refuse(400, "bad_request", message);

/**
 * Check a host snapshot. An unknown field, a field of the wrong type and a value out of range are refused:
 * the schema is fixed and has no free text (#364, privacy rule). A missing optional field is `null`.
 */
export function parseSnapshot(value: unknown): Result<HostSnapshot> {
  if (!isRecord(value)) return BAD("the host snapshot must be an object");
  const unknown = Object.keys(value).find((key) => !(KEYS as readonly string[]).includes(key));
  if (unknown !== undefined) return BAD(`the host snapshot has an unknown field: ${unknown.slice(0, 32)}`);
  const field = (key: keyof HostSnapshot): unknown => value[key] ?? null;
  if (typeof value["host"] !== "string" || !HOST_LABEL.test(value["host"]))
    return BAD("host must be an opaque label of 1 to 32 characters a-z, 0-9 and -");
  if (!isTime(value["measured_at"])) return BAD("measured_at must be an RFC 3339 time with a time zone");
  if (!isWhole(value["cores"], 1, 65_536)) return BAD("cores must be a whole number from 1 to 65536");
  const load = field("load_1m");
  if (load !== null && (typeof load !== "number" || !Number.isFinite(load) || load < 0 || load > MAX_COUNT))
    return BAD("load_1m must be a number from 0 or null");
  for (const key of ["memory_free_mb", "disk_free_mb", "builds", "free_builds"] as const)
    if (field(key) !== null && !isWhole(field(key), 0, key.endsWith("builds") ? MAX_COUNT : MAX_MB))
      return BAD(`${key} must be a whole number from 0 or null`);
  const limit = field("build_limit");
  if (limit !== null && !oneOf(BUILD_LIMIT_WORDS, limit) && !isWhole(limit, 1, MAX_COUNT))
    return BAD(`build_limit must be a whole number from 1, ${BUILD_LIMIT_WORDS.join(", ")} or null`);
  if (field("runner") !== null && !oneOf(RUNNER_STATES, field("runner")))
    return BAD(`runner must be one of ${RUNNER_STATES.join(", ")} or null`);
  if (field("capacity") !== null && !oneOf(CAPACITY_LEVELS, field("capacity")))
    return BAD(`capacity must be one of ${CAPACITY_LEVELS.join(", ")} or null`);
  if (field("endpoint") !== null && !oneOf(ENDPOINT_STATES, field("endpoint")))
    return BAD(`endpoint must be one of ${ENDPOINT_STATES.join(", ")} or null`);
  if (field("reply_to") !== null && !isWhole(field("reply_to"), 1, Number.MAX_SAFE_INTEGER))
    return BAD("reply_to must be a positive sequence number or null");
  const usage = field("usage");
  if (usage !== null) {
    if (!isRecord(usage) || Object.keys(usage).some((key) => !USAGE_KEYS.includes(key)))
      return BAD("usage takes tool, percent, resets_at and measured_at only");
    if (!oneOf(USAGE_TOOLS, usage["tool"])) return BAD(`usage.tool must be one of ${USAGE_TOOLS.join(", ")}`);
    const percent = usage["percent"];
    if (typeof percent !== "number" || !Number.isFinite(percent) || percent < 0 || percent > 100)
      return BAD("usage.percent must be a number from 0 to 100");
    if ((usage["resets_at"] ?? null) !== null && !isTime(usage["resets_at"]))
      return BAD("usage.resets_at must be an RFC 3339 time or null");
    if (!isTime(usage["measured_at"])) return BAD("usage.measured_at must be an RFC 3339 time");
  }
  const windows = field("windows");
  if (windows !== null && (!Array.isArray(windows) || windows.length > MAX_WINDOWS))
    return BAD(`windows must be a list of at most ${MAX_WINDOWS} windows or null`);
  const snapshot = Object.fromEntries(KEYS.map((key) => [key, field(key)])) as unknown as HostSnapshot;
  if (windows !== null) snapshot.windows = parseWindows(windows as unknown[]);
  if (snapshot.usage !== null) snapshot.usage = { ...snapshot.usage, resets_at: snapshot.usage.resets_at ?? null };
  return { ok: true, value: snapshot };
}

/** The flags of a snapshot. Fixed words only. */
export type HostFlag = "stale" | "overloaded" | "low-memory" | "low-disk" | "usage-near-limit";
/** Load above this many times the core count is an overloaded host (the preflight default limit is 2). */
export const OVERLOAD_FACTOR = 2;
/** The preflight defaults (docs/protocol.md, section 25): 512 MB of memory and 5 GB of disk. */
export const LOW_MEMORY_MB = 512;
export const LOW_DISK_MB = 5000;
/** The preflight review-only level of claude and agy. */
export const NEAR_LIMIT_PERCENT = 85;

/** One stored snapshot as the readers see it: the broker time of the report, its age and its flags. */
export interface HostView extends HostSnapshot {
  agent_id: string;
  at: string;
  age_ms: number;
  stale: boolean;
  flags: HostFlag[];
}

export function hostFlags(snapshot: HostSnapshot, stale: boolean): HostFlag[] {
  const flags: HostFlag[] = [];
  if (stale) flags.push("stale");
  if (snapshot.load_1m !== null && snapshot.load_1m > OVERLOAD_FACTOR * snapshot.cores) flags.push("overloaded");
  if (snapshot.memory_free_mb !== null && snapshot.memory_free_mb < LOW_MEMORY_MB) flags.push("low-memory");
  if (snapshot.disk_free_mb !== null && snapshot.disk_free_mb < LOW_DISK_MB) flags.push("low-disk");
  const top = Math.max(snapshot.usage?.percent ?? 0, ...(snapshot.windows ?? []).map((w) => w.percent ?? 0));
  if (top >= NEAR_LIMIT_PERCENT) flags.push("usage-near-limit");
  return flags;
}

/** One row as a view. Only the broker clock decides on stale. A clock rollback gives an age of zero. */
export function hostView(agent: string, body: string, at: number, now: number): HostView {
  const snapshot = JSON.parse(body) as HostSnapshot;
  // A row kept before #374 has no `windows`.
  snapshot.windows ??= null;
  // A row kept before #679 has no `free_builds`.
  snapshot.free_builds ??= null;
  const age = Math.max(0, now - at);
  const stale = age > HOST_STALE_MS;
  return {
    agent_id: agent,
    ...snapshot,
    at: new Date(at).toISOString(),
    age_ms: age,
    stale,
    flags: hostFlags(snapshot, stale),
  };
}

/** One point of the short history: the numbers that the console draws. */
export interface HostPoint {
  at: string;
  load_1m: number | null;
  memory_free_mb: number | null;
  usage_percent: number | null;
}

/** The agents of one host label, with the newest snapshot of each. */
export interface HostGroup {
  host: string;
  agents: HostView[];
}

export class HostDesk {
  /** The history of each agent that a snapshot asked for (#691). A new report of the agent and the clean-up drop it. */
  private readonly points = new Map<string, { at: number; point: HostPoint }[]>();

  constructor(private readonly storage: LogStorage) {
    storage.sql.exec(
      "CREATE TABLE IF NOT EXISTS host_snapshots (id INTEGER PRIMARY KEY AUTOINCREMENT, agent TEXT NOT NULL, at INTEGER NOT NULL, body TEXT NOT NULL)",
    );
    storage.sql.exec("CREATE INDEX IF NOT EXISTS host_snapshots_agent ON host_snapshots (agent, at)");
  }

  /** Delete the snapshots that are older than the keep time. */
  purge(now: number): void {
    this.storage.sql.exec("DELETE FROM host_snapshots WHERE at < ?", now - HOST_KEEP_MS);
    this.points.clear();
  }

  /** Store a checked snapshot of the caller; keep the newest HOST_HISTORY rows of the agent. */
  store(agent: string, snapshot: HostSnapshot, now: number): HostView {
    const body = JSON.stringify(snapshot);
    this.storage.transactionSync(() => {
      this.storage.sql.exec("INSERT INTO host_snapshots (agent, at, body) VALUES (?, ?, ?)", agent, now, body);
      this.storage.sql.exec(
        "DELETE FROM host_snapshots WHERE agent = ? AND id NOT IN (SELECT id FROM host_snapshots WHERE agent = ? ORDER BY at DESC, id DESC LIMIT ?)",
        agent,
        agent,
        HOST_HISTORY,
      );
    });
    this.points.delete(agent);
    return hostView(agent, body, now, now);
  }

  /**
   * The newest snapshot of each agent, by agent id. One lookup in the index finds each agent and one its newest
   * row; the other rows are not read (#691). A snapshot older than the keep time does not show, also before the clean-up.
   */
  latest(now: number): Map<string, HostView> {
    const rows = this.storage.sql
      .exec(
        "WITH RECURSIVE names(agent) AS (SELECT MIN(agent) FROM host_snapshots UNION ALL SELECT (SELECT MIN(agent) FROM host_snapshots WHERE agent > names.agent) FROM names WHERE names.agent IS NOT NULL) SELECT h.agent, h.at, h.body FROM names CROSS JOIN host_snapshots h ON h.id = (SELECT id FROM host_snapshots WHERE agent = names.agent ORDER BY at DESC, id DESC LIMIT 1) WHERE h.at >= ? ORDER BY h.agent LIMIT 512",
        now - HOST_KEEP_MS,
      )
      .toArray();
    return new Map(
      rows.map((row) => [
        String(row["agent"]),
        hostView(String(row["agent"]), String(row["body"]), Number(row["at"]), now),
      ]),
    );
  }

  /** The short history of one agent, the oldest point first. */
  history(agent: string, now: number): HostPoint[] {
    let points = this.points.get(agent);
    if (points === undefined) {
      points = this.storage.sql
        .exec("SELECT at, body FROM host_snapshots WHERE agent = ? ORDER BY at ASC, id ASC", agent)
        .toArray()
        .map((row) => {
          const snapshot = JSON.parse(String(row["body"])) as HostSnapshot;
          const at = Number(row["at"]);
          return {
            at,
            point: {
              at: new Date(at).toISOString(),
              load_1m: snapshot.load_1m,
              memory_free_mb: snapshot.memory_free_mb,
              usage_percent: snapshot.usage?.percent ?? null,
            },
          };
        });
      this.points.set(agent, points);
    }
    return points.filter(({ at }) => at >= now - HOST_KEEP_MS).map(({ point }) => point);
  }

  /** The kept snapshots of one agent that answer a poll, newest first. */
  answers(agent: string, now: number): HostView[] {
    return this.storage.sql
      .exec(
        "SELECT at, body FROM host_snapshots WHERE agent = ? AND at >= ? AND json_extract(body, '$.reply_to') IS NOT NULL ORDER BY at DESC, id DESC",
        agent,
        now - HOST_KEEP_MS,
      )
      .toArray()
      .map((row) => hostView(agent, String(row["body"]), Number(row["at"]), now));
  }

  /** The agents grouped by their opaque host label. The newest snapshot of a host comes first in its group. */
  groups(now: number, latest = this.latest(now)): HostGroup[] {
    const byHost = new Map<string, HostView[]>();
    for (const view of latest.values()) byHost.set(view.host, [...(byHost.get(view.host) ?? []), view]);
    return [...byHost.entries()]
      .sort(([a], [b]) => (a < b ? -1 : a > b ? 1 : 0))
      .map(([host, agents]) => ({ host, agents: agents.sort((a, b) => a.age_ms - b.age_ms) }));
  }

  /** The read answer: one agent with its history, or each agent grouped by host. */
  read(agent: string | null, now: number): object {
    if (agent !== null) {
      const view = this.latest(now).get(agent) ?? null;
      // The kept poll answers too, newest first, so that a later heartbeat does not hide an answer (review of #369).
      return {
        snapshot: view,
        history: view === null ? [] : this.history(agent, now),
        answers: this.answers(agent, now),
      };
    }
    return { broker_time: new Date(now).toISOString(), hosts: this.groups(now) };
  }

  /** The `/metrics` gauges: the newest values of each agent, with its host label and stale mark. */
  gauges(now: number, latest = this.latest(now)): Record<string, object> {
    const gauges: Record<string, object> = {};
    for (const [agent, view] of latest)
      gauges[agent] = {
        host: view.host,
        age_ms: view.age_ms,
        stale: view.stale,
        load_1m: view.load_1m,
        cores: view.cores,
        memory_free_mb: view.memory_free_mb,
        disk_free_mb: view.disk_free_mb,
        builds: view.builds,
        build_limit: view.build_limit,
        free_builds: view.free_builds,
        runner_busy: view.runner === null ? null : view.runner === "busy",
        usage_percent: view.usage?.percent ?? null,
        capacity: view.capacity,
        endpoint_up: view.endpoint === null ? null : view.endpoint === "up",
      };
    return gauges;
  }
}
