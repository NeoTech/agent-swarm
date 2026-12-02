// Input rules of the GitHub bridge route (NeoTech/agent-swarm#202, docs/protocol.md section 24): a `bridge` token holds `issue:<N>` leases for `github:<login>` agents only; login form: GitHub user names of 1 to 39 characters `a-z 0-9 -` that start with a letter or digit (the GitHub docs rule of single inner hyphens, widened for the legacy logins `old-user-` and `a--b`). The CLI mirrors these rules in cli/src/bridge_rules.rs; schema/bridge-values.json holds the cases that both test.

import { type Result, refuse } from "./protocol.js";
import { isBranch, isPrNumber, keyFamily } from "./lease_rules.js";
import { isReason } from "./token_rules.js";
import { parseObject } from "./validate.js";

/** The agent name prefix of a GitHub-only contributor. No token can have it: an agent id has no `:`. */
export const BRIDGE_PREFIX = "github:";
const LOGIN_RE = /^[a-z0-9][a-z0-9-]{0,38}$/;

/** True for `github:<login>`, the login in lower case. */
export function isBridgeHolder(value: unknown): value is string {
  return (
    typeof value === "string" && value.startsWith(BRIDGE_PREFIX) && LOGIN_RE.test(value.slice(BRIDGE_PREFIX.length))
  );
}

/** True for the key of a bridge lease: `issue:<N>` only. */
export function isBridgeKey(key: unknown): key is string {
  return typeof key === "string" && keyFamily(key) === "issue";
}

/** The take of a bridge lease: a `work` lease of `issue:<N>` with no modules, no lane and no pick. */
export function bridgeTake(key: string, pr: number | null, branch: string | null) {
  return { key, kind: "work" as const, modules: [] as string[], pr, branch };
}

/**
 * True if a lease has the form of `bridgeTake`: only such a lease can have a `github:<login>` holder.
 * `modules` is the list; `lane` and `pick` are absent or null.
 */
export function isBridgeLease(lease: {
  key: unknown;
  kind: unknown;
  modules: unknown;
  lane?: unknown;
  pick?: unknown;
}) {
  return (
    isBridgeKey(lease.key) &&
    lease.kind === "work" &&
    Array.isArray(lease.modules) &&
    lease.modules.length === 0 &&
    (lease.lane ?? null) === null &&
    (lease.pick ?? null) === null
  );
}

/** One validated bridge request. */
export type BridgeInput =
  | { op: "take"; key: string; holder: string; pr: number | null; branch: string | null }
  | { op: "release"; key: string; holder: string; reason: string | null };

const FIELDS = { take: ["op", "key", "holder", "pr", "branch"], release: ["op", "key", "holder", "reason"] };

/** Validate the JSON text of `POST .../bridge/leases`. It never throws. */
export function parseBridgeBody(text: string): Result<BridgeInput> {
  const object = parseObject(text);
  if (!object.ok) return object;
  const input = object.value;
  const op = input["op"];
  if (op !== "take" && op !== "release")
    return refuse(400, "bad_request", 'the field "op" must be "take" or "release"');
  if (Object.keys(input).some((name) => !FIELDS[op].includes(name)))
    return refuse(400, "bad_request", "the request has an unknown field");
  const key = input["key"];
  if (!isBridgeKey(key)) return refuse(400, "bad_request", 'a bridge lease has the key "issue:<N>" only');
  const holder = input["holder"];
  if (!isBridgeHolder(holder))
    return refuse(400, "bad_request", 'the field "holder" must be "github:<login>", the login in lower case');
  // An optional field can be absent or null: both mean "no value". A bridge take sets the full link, so no value clears it.
  if (op === "release") {
    const reason = input["reason"] ?? null;
    if (reason !== null && !isReason(reason))
      return refuse(400, "bad_request", 'the field "reason" must be one line of 1 to 200 characters with no token');
    return { ok: true, value: { op, key, holder, reason } };
  }
  const pr = input["pr"] ?? null;
  if (pr !== null && !isPrNumber(pr))
    return refuse(400, "bad_request", 'the field "pr" must be the number of a pull request');
  const branch = input["branch"] ?? null;
  if (branch !== null && !isBranch(branch))
    return refuse(400, "bad_request", 'the field "branch" must be a branch name');
  return { ok: true, value: { op, key, holder, pr, branch } };
}
