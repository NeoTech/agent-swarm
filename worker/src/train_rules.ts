// The train rules of the merge queue (NeoTech/agent-swarm#349, docs/decisions/349-merge-train.md section 5): validation, store, the rules in force and the two refusals; broker state only.
import type { WorkflowInput } from "./workflow_rules.js";

/** The train rules of a channel. Each one is stored only when an admin sets it: an absent rule is its default. */
export interface TrainRules {
  /** Train mode for the merge kind. Stored only when on. */
  train?: true;
  train_max?: number;
  train_split?: "bisect" | "prefixes";
  train_start_min?: number;
  train_timeout_min?: number;
  train_job_min?: number;
  train_solo_paths?: string[];
}

/** The defaults of section 5 of the record. */
export const TRAIN_DEFAULTS = {
  train_max: 4,
  train_split: "bisect" as "bisect" | "prefixes",
  train_start_min: 60,
  train_timeout_min: 120,
  train_job_min: 90,
  train_solo_paths: [".github/"],
};
/** The number rules and their bounds. */
export const TRAIN_NUMBERS = {
  train_max: [2, 8],
  train_start_min: [10, 240],
  train_timeout_min: [10, 240],
  train_job_min: [5, 225],
} as const;
/** The most path prefixes of `train_solo_paths`. */
export const MAX_SOLO_PATHS = 20;
/** The gap between the gate job timeout and the broker timeout (minutes). */
export const TIMEOUT_GAP_MIN = 15;
export const TRAIN_RULE_KEYS = ["train", ...Object.keys(TRAIN_NUMBERS), "train_split", "train_solo_paths"] as const;

/** A path prefix: a relative repository path, no `..`, no leading `/`, no space or control character. */
export function isSoloPath(value: unknown): value is string {
  return (
    typeof value === "string" &&
    /^[A-Za-z0-9._-][A-Za-z0-9._/-]{0,199}$/.test(value) &&
    !value.split("/").includes("..") &&
    !value.includes("//")
  );
}

/** True if `value` is a valid value of the train rule `key`. */
export function isTrainRule(key: string, value: unknown): boolean {
  if (key === "train") return typeof value === "boolean";
  if (key === "train_split") return value === "bisect" || value === "prefixes";
  if (key === "train_solo_paths")
    return (
      Array.isArray(value) &&
      value.length >= 1 &&
      value.length <= MAX_SOLO_PATHS &&
      value.every(isSoloPath) &&
      new Set(value).size === value.length
    );
  const bounds = (TRAIN_NUMBERS as Record<string, readonly [number, number]>)[key];
  return (
    bounds !== undefined &&
    typeof value === "number" &&
    Number.isInteger(value) &&
    value >= bounds[0] &&
    value <= bounds[1]
  );
}

/** The train rules in force: each stored rule, else its default. */
export function trainInForce(rules: TrainRules) {
  return {
    train: rules.train === true,
    train_max: rules.train_max ?? TRAIN_DEFAULTS.train_max,
    train_split: rules.train_split ?? TRAIN_DEFAULTS.train_split,
    train_start_min: rules.train_start_min ?? TRAIN_DEFAULTS.train_start_min,
    train_timeout_min: rules.train_timeout_min ?? TRAIN_DEFAULTS.train_timeout_min,
    train_job_min: rules.train_job_min ?? TRAIN_DEFAULTS.train_job_min,
    train_solo_paths: rules.train_solo_paths ?? TRAIN_DEFAULTS.train_solo_paths,
  };
}

/**
 * The refusal of a `rules` command that breaks a train rule, or null. `train: true` needs
 * `require_clean_review: true` (409 `train_needs_review`), and the broker timeout must be at least the gate job
 * timeout + 15 minutes (409 `train_timeout_short`). Both are checked on the rules after the change. While a train is
 * live (`live`), `require_clean_review: false` is refused whatever `train` says (409 `train_live`): the live train
 * still needs the review rule (section 5).
 */
export function trainRulesRefusal(
  rules: TrainRules & { require_clean_review?: true },
  i: WorkflowInput,
  live = false,
): { code: string; message: string } | null {
  if (live && i.require_clean_review === false)
    return { code: "train_live", message: "a train is live: require_clean_review stays on until it ends" };
  const train = i.train ?? rules.train === true;
  const review = i.require_clean_review ?? rules.require_clean_review === true;
  if (train && !review)
    return {
      code: "train_needs_review",
      message: "train mode needs require_clean_review: true (and it stays on while train is on)",
    };
  const timeout = i.train_timeout_min ?? rules.train_timeout_min ?? TRAIN_DEFAULTS.train_timeout_min;
  const job = i.train_job_min ?? rules.train_job_min ?? TRAIN_DEFAULTS.train_job_min;
  if (timeout < job + TIMEOUT_GAP_MIN)
    return {
      code: "train_timeout_short",
      message: `train_timeout_min (${timeout}) must be at least train_job_min (${job}) + ${TIMEOUT_GAP_MIN}`,
    };
  return null;
}

/** Store the train rules of one `rules` command. The answer is the changed rules for the audit text. */
export function applyTrainRules(rules: TrainRules, i: WorkflowInput): string[] {
  const changed: string[] = [];
  if (i.train === true) rules.train = true;
  if (i.train === false) delete rules.train;
  if (i.train !== undefined) changed.push(`train ${i.train}`);
  for (const key of ["train_max", "train_start_min", "train_timeout_min", "train_job_min"] as const)
    if (i[key] !== undefined) {
      rules[key] = i[key];
      changed.push(`${key} ${i[key]}`);
    }
  if (i.train_split !== undefined) {
    rules.train_split = i.train_split;
    changed.push(`train_split ${i.train_split}`);
  }
  if (i.train_solo_paths !== undefined) {
    rules.train_solo_paths = [...i.train_solo_paths];
    changed.push(`train_solo_paths ${i.train_solo_paths.join(",")}`);
  }
  return changed;
}

/** The train rules for an answer: all rules in force while train is on, else none (the mode off adds no field). */
export function trainRulesView(rules: TrainRules): TrainRules {
  if (rules.train !== true) return {};
  const force = trainInForce(rules);
  return { ...force, train: true };
}
