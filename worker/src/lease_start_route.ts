// The take command with the start fields of NeoTech/agent-swarm#589 from the Worker to the channel object (docs/protocol.md, section 7, **Start limit**): it has its own internal route, because an object of an older version ignores the fields; Cloudflare Workers docs (gradual deployments: a Worker can call an object of a different version).

import { command } from "./forward.js";
export { releaseCommand } from "./lease_release.js"; // the Worker imports both commands with their own routes from here
import type { TakeInput } from "./lease_rules.js";
import { errorResponse } from "./protocol.js";
import type { Credential } from "./token_rules.js";

/** The internal route of a take with `start_within_s` or `started`. An object of an older version does not know it and takes nothing. */
export const START_TAKE = "/lease/take/start";

/** True for a take that has a start field: only the route `START_TAKE` takes it. */
export const hasStart = (take: Pick<TakeInput, "startWithinMs" | "started">): boolean =>
  take.startWithinMs !== undefined || take.started === true;

/**
 * Send a take to the object. With a start field, an object of an older version answers "unknown route". That is
 * not the 404 of a confirmation with no lease, which means "the take ended": the caller gets a 503 and sends it again.
 */
export async function takeCommand(
  stub: DurableObjectStub,
  credential: Credential,
  take: { channel: string } & TakeInput,
): Promise<Response> {
  if (!hasStart(take)) return command(stub, "/lease/take", credential, take);
  const answer = await command(stub, START_TAKE, credential, take);
  if (answer.status !== 404) return answer;
  const body = await answer.clone().json<{ error?: { message?: unknown } } | null>();
  if (body?.error?.message !== "unknown route") return answer;
  return errorResponse(503, "unavailable", "the channel runs an older version during a deployment: send it again");
}
