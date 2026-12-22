// The release command from the Worker to the channel object (NeoTech/agent-swarm#566, docs/protocol.md section 7): an exact release has its own internal route, because an object of an older version ignores `lease_id`; Cloudflare Workers docs (gradual deployments: a Worker can call an object of a different version).

import { command } from "./forward.js";
import { errorResponse } from "./protocol.js";
import type { Credential } from "./token_rules.js";

/** The internal route of a release with a `lease_id`. An object of an older version does not know it and releases nothing. */
export const EXACT_RELEASE = "/lease/release/exact";

/**
 * Send a release to the object. With a `leaseId`, an object of an older version answers "unknown route". That is
 * not the 404 of a key with no lease, which means "the lease is gone": the caller gets a 503 and sends it again.
 */
export async function releaseCommand(
  stub: DurableObjectStub,
  credential: Credential,
  release: { channel: string; key: string; reason: string | null },
  leaseId: string | null,
): Promise<Response> {
  if (leaseId === null) return command(stub, "/lease/release", credential, release);
  const answer = await command(stub, EXACT_RELEASE, credential, { ...release, lease_id: leaseId });
  if (answer.status !== 404) return answer;
  const body = (await answer.clone().json()) as { error?: { message?: unknown } } | null;
  if (body?.error?.message !== "unknown route") return answer;
  return errorResponse(503, "unavailable", "the channel runs an older version during a deployment: send it again");
}
