// Input rules of the dispatcher route `POST .../next` (docs/protocol.md, section 14): an ordered candidate list, lane limits and a retry key; design from NeoTech/agent-swarm#11 (Research 7/7) and NeoTech/agent-swarm#9.

import { MAX_CANDIDATES, MAX_LANE_COUNT, type Result, refuse } from "./protocol.js";
import { parseObject } from "./validate.js";

const LANE_RE = /^[a-z][a-z0-9-]{0,31}$/;
const NONCE_RE = /^[A-Za-z0-9_-]{8,64}$/;
/** The largest issue number: 10 digits, as in a lease key. */
const MAX_ISSUE = 9_999_999_999;
const NEXT_FIELDS = new Set(["candidates", "limits", "used", "nonce"]);
const CANDIDATE_FIELDS = new Set(["issue", "lane"]);

export interface Candidate {
  issue: number;
  lane: string;
}

/** A validated dispatcher request of a client. The order of `candidates` is the pick order. */
export interface NextInput {
  candidates: Candidate[];
  /** The most live leases of a lane. A lane with no entry has no limit. */
  limits: Record<string, number>;
  /** The slots of a lane that the caller found in use on GitHub, with no lane lease. */
  used: Record<string, number>;
  nonce: string;
}

export function isLane(value: unknown): value is string {
  return typeof value === "string" && LANE_RE.test(value);
}

function isRecord(value: unknown): value is Record<string, unknown> {
  return typeof value === "object" && value !== null && !Array.isArray(value);
}

/** Read a map from a lane name to a whole number from `min` to MAX_LANE_COUNT. */
function parseCounts(value: unknown, field: string, min: number): Result<Record<string, number>> {
  // A map with no prototype: a lane name such as "constructor" is only a key.
  const counts: Record<string, number> = Object.create(null) as Record<string, number>;
  if (value === undefined) return { ok: true, value: counts };
  const bad = refuse(
    400,
    "bad_request",
    `the field "${field}" must be an object: lane name to a whole number from ${min} to ${MAX_LANE_COUNT}`,
  );
  if (!isRecord(value)) return bad;
  const names = Object.keys(value);
  if (names.length > MAX_CANDIDATES) return bad;
  for (const name of names) {
    const count = value[name];
    if (
      !isLane(name) ||
      typeof count !== "number" ||
      !Number.isSafeInteger(count) ||
      count < min ||
      count > MAX_LANE_COUNT
    )
      return bad;
    counts[name] = count;
  }
  return { ok: true, value: counts };
}

/** Validate the JSON text of `POST .../next`. It never throws. */
export function parseNextBody(text: string): Result<NextInput> {
  const object = parseObject(text);
  if (!object.ok) return object;
  const input = object.value;
  for (const name of Object.keys(input)) {
    if (!NEXT_FIELDS.has(name)) return refuse(400, "bad_request", "the request has an unknown field");
  }
  const nonce = input["nonce"];
  if (typeof nonce !== "string" || !NONCE_RE.test(nonce)) {
    return refuse(400, "bad_request", 'the field "nonce" is necessary: 8 to 64 characters of A-Z a-z 0-9 _ -');
  }
  const list = input["candidates"];
  // An empty list is permitted: it asks only for the lease of an earlier request with the same retry key.
  if (!Array.isArray(list)) {
    return refuse(400, "bad_request", 'the field "candidates" must be a list of {"issue": <N>, "lane": "<name>"}');
  }
  if (list.length > MAX_CANDIDATES)
    return refuse(413, "too_large", `a request has at most ${MAX_CANDIDATES} candidates`);
  const candidates: Candidate[] = [];
  const seen = new Set<number>();
  for (const item of list as unknown[]) {
    const fieldsOk = isRecord(item) && Object.keys(item).every((name) => CANDIDATE_FIELDS.has(name));
    const issue = fieldsOk ? item["issue"] : undefined;
    const lane = fieldsOk ? item["lane"] : undefined;
    if (typeof issue !== "number" || !Number.isSafeInteger(issue) || issue < 1 || issue > MAX_ISSUE || !isLane(lane)) {
      return refuse(
        400,
        "bad_request",
        'a candidate must be {"issue": <number from 1>, "lane": "<a-z, 0-9 and -, at most 32 characters>"}',
      );
    }
    if (seen.has(issue)) return refuse(400, "bad_request", "an issue is in the candidate list two times");
    seen.add(issue);
    candidates.push({ issue, lane });
  }
  const limits = parseCounts(input["limits"], "limits", 1);
  if (!limits.ok) return limits;
  const used = parseCounts(input["used"], "used", 0);
  if (!used.ok) return used;
  return { ok: true, value: { candidates, limits: limits.value, used: used.value, nonce } };
}
