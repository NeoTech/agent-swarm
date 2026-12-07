// The host snapshot route of NeoTech/agent-swarm#364 (docs/protocol.md, section 29); RFC 9110 methods, validated at the Worker edge.
import { readJsonText } from "./body.js";
import { OBJECT_ORIGIN, authHeader, command } from "./forward.js";
import { MAX_HOST_BYTES, parseSnapshot } from "./host_snapshot.js";
import { errorResponse, refusalResponse } from "./protocol.js";
import type { Credential } from "./token_rules.js";
import { isAgentId } from "./validate.js";

/** `POST .../host` stores a snapshot of the caller; `GET .../host[?agent=<id>]` reads the snapshots. */
export async function hostRoute(
  request: Request,
  url: URL,
  stub: DurableObjectStub,
  credential: Credential,
): Promise<Response> {
  if (request.method === "GET") {
    const keys = [...url.searchParams.keys()];
    if (keys.some((key) => key !== "agent") || url.searchParams.getAll("agent").length > 1)
      return errorResponse(400, "bad_request", "the host read takes only the query parameter agent");
    const agent = url.searchParams.get("agent");
    if (agent !== null && !isAgentId(agent)) return errorResponse(400, "bad_request", "agent must be an agent id");
    const query = agent === null ? "" : `?agent=${encodeURIComponent(agent)}`;
    return stub.fetch(`${OBJECT_ORIGIN}/host/read${query}`, { headers: authHeader(credential) });
  }
  if (request.method !== "POST") return errorResponse(405, "method_not_allowed", "host needs GET or POST");
  if (url.search !== "") return errorResponse(400, "bad_request", "the host report takes no query parameter");
  const text = await readJsonText(request, MAX_HOST_BYTES);
  if (!text.ok) return refusalResponse(text.refusal);
  let value: unknown;
  try {
    value = JSON.parse(text.value);
  } catch {
    return errorResponse(400, "bad_request", "the host snapshot must be JSON");
  }
  const snapshot = parseSnapshot(value);
  if (!snapshot.ok) return refusalResponse(snapshot.refusal);
  return command(stub, "/host", credential, snapshot.value);
}
