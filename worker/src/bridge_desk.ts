// The GitHub bridge in the channel object and at the edge (NeoTech/agent-swarm#202, docs/protocol.md section 24): a take or a release of an `issue:<N>` lease for a `github:<login>` holder, in the one lease transaction of worker/src/lease_desk.ts.

import { containsAdminSecret } from "./auth.js";
import { readJsonText } from "./body.js";
import { type BridgeInput, bridgeTake, isBridgeHolder, parseBridgeBody } from "./bridge_rules.js";
import { command } from "./forward.js";
import type { DeskAnswer, LeaseDesk } from "./lease_desk.js";
import { MAX_REQUEST_BYTES, errorResponse, refusalResponse } from "./protocol.js";
import { type Caller, type Credential, holdsToken } from "./token_rules.js";

/** The edge route `POST /v1/channels/<owner>/<repo>/bridge/leases`. The command has no actor: the object takes it from the credential. */
export async function bridgeRoute(
  request: Request,
  url: URL,
  stub: DurableObjectStub,
  channel: string,
  credential: Credential,
  adminSecret: string | undefined,
): Promise<Response> {
  if (url.search !== "") return errorResponse(400, "bad_request", "this route takes no query parameter");
  if (request.method !== "POST")
    return errorResponse(405, "method_not_allowed", "this route does not take this method");
  const text = await readJsonText(request, MAX_REQUEST_BYTES);
  if (!text.ok) return refusalResponse(text.refusal);
  const input = parseBridgeBody(text.value);
  if (!input.ok) return refusalResponse(input.refusal);
  const texts = [
    input.value.key,
    input.value.holder,
    input.value.op === "take" ? input.value.branch : input.value.reason,
  ];
  if (holdsToken(...texts) || containsAdminSecret(adminSecret, ...texts))
    return errorResponse(400, "bad_request", "the request holds a token: a token must never be in a lease");
  return command(stub, "/bridge/lease", credential, { channel, input: input.value });
}

/** Read the command that the Worker made. Null for a command of a different form. */
function internalBridge(value: unknown): { channel: string; input: BridgeInput } | null {
  if (typeof value !== "object" || value === null) return null;
  const { channel, input } = value as Record<string, unknown>;
  const checked = parseBridgeBody(JSON.stringify(input ?? null));
  return typeof channel === "string" && checked.ok ? { channel, input: checked.value } : null;
}

/**
 * Run one bridge command for a caller with the role `bridge` (the gate checked it). The holder is always a
 * `github:<login>` agent, so the bridge can never take, renew or end the lease of a `coor` agent: a key that a
 * `coor` agent holds gives `lease_held`, and a release of it gives `not_holder`. Null for a bad command.
 */
export function bridgeLease(desk: LeaseDesk, value: unknown, caller: Caller, now: number): DeskAnswer | null {
  const parsed = internalBridge(value);
  if (parsed === null) {
    console.error("coor: the Worker sent a bad bridge command");
    return null;
  }
  const { channel, input } = parsed;
  if (input.op === "release")
    return desk.release(channel, input.holder, input.key, now, null, { actor: caller.agent, reason: input.reason });
  // The one form of a bridge lease: a restore checks each `github:` lease against it (isBridgeLease).
  const take = bridgeTake(input.key, input.pr, input.branch);
  return desk.take(channel, input.holder, take, now, caller.limits?.leases ?? null, {
    actor: caller.agent,
    counts: isBridgeHolder,
    // The bridge sends the full link on each pass: a closed pull request must leave the lease (review of PR #212).
    exactLink: true,
  });
}
