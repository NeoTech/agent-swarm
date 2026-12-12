// The typed operations of the runners route (NeoTech/agent-swarm#304): docs/protocol.md, section 31; docs/decisions/304-runner-enrolment.md, section 13.4 (conditions C1 to C7).
import { type Result, refuse } from "./protocol.js";
import { type RunnerSettings, isLabelList, parseSettings, wholeIn } from "./runner_settings.js";
import { isReason, isTokenAgent } from "./token_rules.js";

/** The largest body of the route: a JIT config of 16 KiB as cipher text in hex, and its wrapped key. */
export const MAX_RUNNER_BYTES = 48 * 1024;
/** The largest cipher text in bytes: 16 KiB and the 16-byte tag of AES-GCM. */
const MAX_CIPHER_BYTES = 16 * 1024 + 16;
export const DEFAULT_TTL_SECONDS = 900;

/** The cipher text of one runner secret and the unlock key wrapped to the host (condition C5). The broker cannot open it. */
export interface SealedSecret {
  /** The static X25519 public key of the creating agent. The host compares its fingerprint with its pin. */
  sender_key: string;
  ephemeral_key: string;
  wrap_nonce: string;
  wrapped_key: string;
  nonce: string;
  ciphertext: string;
}

/** One runner that the creating agent read from GitHub. */
export interface InventoryRunner {
  id: number;
  name: string;
  status: string;
  busy: boolean;
  /** The custom labels. */
  labels: string[];
}

export type LabelChange = "add" | "remove" | "set";

export type RunnerOp =
  | { op: "list" }
  | { op: "enrol"; public_key: string; fingerprint: string }
  | { op: "unenrol" }
  | { op: "request"; labels: string[]; ttl_seconds: number }
  | { op: "status"; id: string }
  | { op: "pickup"; id: string }
  | { op: "finish"; id: string; outcome: "finished" | "failed" }
  | { op: "remove"; name: string }
  | { op: "work" }
  | { op: "put"; id: string; runner_id: number; secret: SealedSecret }
  | { op: "settle"; id: string; outcome: "finished" | "failed" | "lost"; clean: boolean; code: string }
  | { op: "inventory"; runners: InventoryRunner[] }
  | { op: "label_plan"; id: string; old: string[]; new: string[] }
  | { op: "label_done"; id: string; ok: boolean; code: string }
  | { op: "label_status"; id: string }
  | { op: "labels"; runner: string; change: LabelChange; labels: string[] }
  | { op: "config"; set: Partial<RunnerSettings> }
  | { op: "approve"; host: string; fingerprint: string; labels: string[]; max: number | null; days: number }
  | { op: "grant"; host: string; label: string }
  | { op: "revoke"; host: string; reason: string };

type Fields = Record<string, unknown>;
type Name = RunnerOp["op"];

const HEX = /^(?:[0-9a-f]{2})+$/;
const CODE = /^[a-z][a-z_]{0,31}$/;
/** A runner name of GitHub in a plain form. A runner with another name is not in the inventory. */
const RUNNER_NAME = /^[A-Za-z0-9][A-Za-z0-9 ._()-]{0,63}$/;
/** A label as GitHub gives it: any case. */
const GITHUB_LABEL = /^[A-Za-z0-9][A-Za-z0-9 ._:/-]{0,63}$/;

const isHex = (value: unknown, bytes: number): value is string =>
  typeof value === "string" && value.length === bytes * 2 && HEX.test(value);
const isId = (value: unknown): value is string => isHex(value, 16);
const isCode = (value: unknown): value is string => typeof value === "string" && CODE.test(value);
export const isRunnerName = (value: unknown): value is string => typeof value === "string" && RUNNER_NAME.test(value);
const isRunnerId = (value: unknown): value is number => wholeIn(value, 1, Number.MAX_SAFE_INTEGER);
const isOneOf = <T extends string>(value: unknown, ...values: T[]): value is T => values.includes(value as T);
const githubLabels = (value: unknown): value is string[] =>
  Array.isArray(value) &&
  value.length <= 100 &&
  value.every((label) => typeof label === "string" && GITHUB_LABEL.test(label));

function isSealed(value: unknown): value is SealedSecret {
  if (typeof value !== "object" || value === null) return false;
  const row = value as Fields;
  const text = row["ciphertext"];
  return (
    Object.keys(row).length === 6 &&
    isHex(row["sender_key"], 32) &&
    isHex(row["ephemeral_key"], 32) &&
    isHex(row["wrap_nonce"], 12) &&
    // The 32-byte key and its 16-byte tag. A clear key has another length and is refused (condition C7).
    isHex(row["wrapped_key"], 48) &&
    isHex(row["nonce"], 12) &&
    typeof text === "string" &&
    HEX.test(text) &&
    text.length > 32 &&
    text.length <= MAX_CIPHER_BYTES * 2
  );
}

function isInventory(value: unknown): value is InventoryRunner[] {
  return (
    Array.isArray(value) &&
    value.length <= 200 &&
    value.every((item: unknown) => {
      if (typeof item !== "object" || item === null) return false;
      const row = item as Fields;
      return (
        Object.keys(row).length === 5 &&
        isRunnerId(row["id"]) &&
        isRunnerName(row["name"]) &&
        isOneOf(row["status"], "online", "offline") &&
        typeof row["busy"] === "boolean" &&
        githubLabels(row["labels"])
      );
    })
  );
}

/** The fields of each operation, without `op`. Each one is required, except a field with a default below. */
const FIELDS: Record<Name, Record<string, (value: unknown) => boolean>> = {
  list: {},
  enrol: { public_key: (v) => isHex(v, 32), fingerprint: (v) => isHex(v, 32) },
  unenrol: {},
  request: { labels: (v) => isLabelList(v, 1), ttl_seconds: (v) => wholeIn(v, 60, 3600) },
  status: { id: isId },
  pickup: { id: isId },
  finish: { id: isId, outcome: (v) => isOneOf(v, "finished", "failed") },
  remove: { name: isRunnerName },
  work: {},
  put: { id: isId, runner_id: isRunnerId, secret: isSealed },
  settle: {
    id: isId,
    outcome: (v) => isOneOf(v, "finished", "failed", "lost"),
    clean: (v) => typeof v === "boolean",
    code: isCode,
  },
  inventory: { runners: isInventory },
  label_plan: { id: isId, old: githubLabels, new: githubLabels },
  label_done: { id: isId, ok: (v) => typeof v === "boolean", code: isCode },
  label_status: { id: isId },
  labels: {
    runner: isRunnerName,
    change: (v) => isOneOf(v, "add", "remove", "set"),
    labels: (v) => isLabelList(v),
  },
  config: { set: (v) => parseSettings(v) !== null },
  approve: {
    host: isTokenAgent,
    fingerprint: (v) => isHex(v, 32),
    labels: (v) => isLabelList(v),
    max: (v) => v === null || wholeIn(v, 1, 16),
    days: (v) => wholeIn(v, 1, 365),
  },
  grant: { host: isTokenAgent, label: (v) => isLabelList([v], 1) },
  revoke: { host: isTokenAgent, reason: isReason },
};
const DEFAULTS: Partial<Record<Name, Fields>> = {
  request: { ttl_seconds: DEFAULT_TTL_SECONDS },
  approve: { max: null, days: 90, labels: [] },
};

/** The operations that need the action `admin`: an `admin` or `channel-admin` token, or the admin secret. */
export const ADMIN_OPS: ReadonlySet<string> = new Set<Name>([
  "config",
  "approve",
  "grant",
  "revoke",
  "labels",
  "label_status",
]);

/** Check one operation. The Worker and the channel object call it. It never throws and never repeats a client text. */
export function parseRunnerOp(value: unknown): Result<RunnerOp> {
  if (typeof value !== "object" || value === null || Array.isArray(value))
    return refuse(400, "bad_request", "the runners route needs one JSON object");
  const { op, ...given } = value as Fields;
  if (typeof op !== "string" || !Object.hasOwn(FIELDS, op))
    return refuse(400, "bad_request", `op must be one of: ${Object.keys(FIELDS).join(", ")}`);
  const name = op as Name;
  const fields: Fields = { ...DEFAULTS[name], ...given };
  const checks = FIELDS[name];
  for (const key of Object.keys(fields))
    if (!Object.hasOwn(checks, key)) return refuse(400, "bad_request", `the operation ${name} has an unknown field`);
  for (const [key, check] of Object.entries(checks))
    if (!check(fields[key])) return refuse(400, "bad_request", `the operation ${name} needs a good field "${key}"`);
  if (name === "labels" && fields["change"] !== "set" && (fields["labels"] as string[]).length === 0)
    return refuse(400, "bad_request", "name one label or more to add or remove");
  return { ok: true, value: { op: name, ...fields } as unknown as RunnerOp };
}
