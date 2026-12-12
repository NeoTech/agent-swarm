// The per-channel settings of runner enrolment (NeoTech/agent-swarm#304): docs/decisions/304-runner-enrolment.md, sections 5 and 13; docs/protocol.md, section 31.
import type { LogStorage } from "./log.js";
import { isTokenAgent } from "./token_rules.js";

export type Sql = LogStorage["sql"];

export interface RunnerSettings {
  /** The agent id that makes each runner with its own GitHub token. Null: the service is off. */
  creator: string | null;
  /** The custom labels that a runner of this channel can have. */
  labels: string[];
  /** The labels that need a second approval: a subset of `labels`. */
  protected_labels: string[];
  /** The workflow events that a job for these runners can have. */
  label_events: string[];
  max_per_host: number;
  max_per_channel: number;
  creates_per_hour: number;
  /** True: the owner accepted that a personal account needs the repository permission Administration (write). */
  wide_permission: boolean;
  /** The runner group of an organization. A personal account has the default group 1 only. */
  runner_group_id: number;
}

export const DEFAULT_SETTINGS: Readonly<RunnerSettings> = Object.freeze({
  creator: null,
  labels: [],
  protected_labels: [],
  label_events: ["workflow_dispatch"],
  max_per_host: 2,
  max_per_channel: 8,
  creates_per_hour: 30,
  wide_permission: false,
  runner_group_id: 1,
});

/** GitHub compares labels without case, so the settings and each request use lower case. */
const LABEL = /^[a-z0-9][a-z0-9._-]{0,63}$/;
export const MAX_LABELS = 32;
/**
 * The events that an admin can permit. A person with write access starts each
 * of them. `pull_request`, `pull_request_target`, `issue_comment` and
 * `workflow_run` are not here: code of a fork can be behind them (decision D2).
 */
export const PERMITTED_EVENTS: readonly string[] = [
  "workflow_dispatch",
  "push",
  "schedule",
  "repository_dispatch",
  "release",
];

/** A label of this service. `self-hosted` is refused: the creating CLI adds it to each runner. */
export function isLabel(value: unknown): value is string {
  return typeof value === "string" && LABEL.test(value) && value !== "self-hosted";
}

/** A list of different labels, `min` to 32 of them. */
export function isLabelList(value: unknown, min = 0): value is string[] {
  return (
    Array.isArray(value) &&
    value.length >= min &&
    value.length <= MAX_LABELS &&
    value.every(isLabel) &&
    new Set(value).size === value.length
  );
}

export function wholeIn(value: unknown, min: number, max: number): value is number {
  return typeof value === "number" && Number.isSafeInteger(value) && value >= min && value <= max;
}

const CHECKS: { [K in keyof RunnerSettings]: (value: unknown) => value is RunnerSettings[K] } = {
  creator: (value): value is string | null => value === null || isTokenAgent(value),
  labels: (value): value is string[] => isLabelList(value),
  protected_labels: (value): value is string[] => isLabelList(value),
  label_events: (value): value is string[] =>
    Array.isArray(value) &&
    value.length > 0 &&
    new Set(value).size === value.length &&
    value.every((event) => PERMITTED_EVENTS.includes(event as string)),
  max_per_host: (value): value is number => wholeIn(value, 1, 16),
  max_per_channel: (value): value is number => wholeIn(value, 1, 64),
  creates_per_hour: (value): value is number => wholeIn(value, 1, 600),
  wide_permission: (value): value is boolean => typeof value === "boolean",
  runner_group_id: (value): value is number => wholeIn(value, 1, Number.MAX_SAFE_INTEGER),
};

/** The fields that only an `admin` token or the admin secret can change (decisions D3 and D6). */
export const ADMIN_FIELDS: readonly (keyof RunnerSettings)[] = ["protected_labels", "wide_permission"];

/** The fields of a settings change, or null for an unknown field or a bad value. */
export function parseSettings(value: unknown): Partial<RunnerSettings> | null {
  if (typeof value !== "object" || value === null || Array.isArray(value)) return null;
  const entries = Object.entries(value);
  if (entries.length === 0) return null;
  for (const [key, field] of entries)
    if (!Object.hasOwn(CHECKS, key) || !CHECKS[key as keyof RunnerSettings](field)) return null;
  return value;
}

export function ensureSettings(sql: Sql): void {
  sql.exec("CREATE TABLE IF NOT EXISTS runner_settings (id INTEGER PRIMARY KEY, value TEXT NOT NULL)");
}

export function readSettings(sql: Sql): RunnerSettings {
  const text = sql.exec("SELECT value FROM runner_settings WHERE id = 1").toArray()[0]?.["value"];
  // The broker wrote the row itself. A field of a newer version keeps its default.
  return typeof text === "string"
    ? { ...DEFAULT_SETTINGS, ...(JSON.parse(text) as Partial<RunnerSettings>) }
    : { ...DEFAULT_SETTINGS };
}

export function writeSettings(sql: Sql, settings: RunnerSettings): void {
  sql.exec(
    "INSERT INTO runner_settings VALUES (1, ?) ON CONFLICT(id) DO UPDATE SET value = excluded.value",
    JSON.stringify(settings),
  );
}

/** The creating agent of a channel that was turned off. It can still delete the old runners on GitHub. */
export function previousCreator(sql: Sql): string | null {
  const text = sql.exec("SELECT value FROM runner_settings WHERE id = 2").toArray()[0]?.["value"];
  return typeof text === "string" ? text : null;
}

export function keepCreator(sql: Sql, creator: string): void {
  sql.exec("INSERT INTO runner_settings VALUES (2, ?) ON CONFLICT(id) DO UPDATE SET value = excluded.value", creator);
}

/** The changed fields as one audit text: `labels a -> a,b; max_per_host 2 -> 4`. */
export function settingsChange(before: RunnerSettings, after: RunnerSettings): string[] {
  const show = (value: RunnerSettings[keyof RunnerSettings]): string =>
    Array.isArray(value) ? value.join(",") || "none" : value === null ? "none" : String(value);
  return (Object.keys(CHECKS) as (keyof RunnerSettings)[])
    .filter((key) => show(before[key]) !== show(after[key]))
    .map((key) => `${key} ${show(before[key])} -> ${show(after[key])}`);
}
