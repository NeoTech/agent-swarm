// Input rules and keys of the build slot route `POST .../build` for NeoTech/agent-swarm#389 (docs/protocol.md, section 30); a slot is the lease `file:build/<host>/<n>`.

import { HOST_LABEL } from "./host_snapshot.js";
import { type Result, refuse } from "./protocol.js";
import { parseObject } from "./validate.js";

const SLOT_KEY = /^file:build\/([a-z0-9][a-z0-9-]{0,31})\/([1-9][0-9]{0,2})$/;

/** A validated `take` request. No `host` means any host. */
export interface BuildInput {
  host: string | null;
  /** True: a full fleet puts the agent in the waiting line (`202`) instead of `409 build_full`. */
  wait: boolean;
}

/** The lease key of slot `n` of a host. */
export const slotKey = (host: string, n: number): string => `file:build/${host}/${n}`;

/** The host and the slot number of a lease key, or null for a key that is not a build slot. */
export function parseSlotKey(key: string): { host: string; n: number } | null {
  const match = SLOT_KEY.exec(key);
  return match === null ? null : { host: match[1] ?? "", n: Number(match[2]) };
}

/** Validate the JSON text of `POST .../build`: an object with `host` (a label) or `any` (true), and optional `wait` (boolean), or an empty object. It never throws. */
export function parseBuildBody(text: string): Result<BuildInput> {
  const object = parseObject(text);
  if (!object.ok) return object;
  for (const name of Object.keys(object.value))
    if (name !== "host" && name !== "any" && name !== "wait")
      return refuse(400, "bad_request", "the request has an unknown field");
  const { host, any, wait } = object.value;
  if (any !== undefined && any !== true) return refuse(400, "bad_request", 'the field "any" can only be true');
  if (wait !== undefined && typeof wait !== "boolean")
    return refuse(400, "bad_request", 'the field "wait" must be true or false');
  if (host !== undefined && host !== null && (typeof host !== "string" || !HOST_LABEL.test(host)))
    return refuse(400, "bad_request", 'the field "host" must be a host label: a-z, 0-9 and -, at most 32 characters');
  if (host !== undefined && host !== null && any === true)
    return refuse(400, "bad_request", 'use "host" or "any", not both');
  return { ok: true, value: { host: host ?? null, wait: wait === true } };
}
