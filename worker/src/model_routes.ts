// The model route of NeoTech/agent-swarm#355 (docs/protocol.md, section 27); RFC 9110 methods, validated at the Worker edge.
import { parseTally } from "./agent_model.js";
import { readJsonText } from "./body.js";
import { OBJECT_ORIGIN, authHeader, command } from "./forward.js";
import { errorResponse, refusalResponse } from "./protocol.js";
import type { Credential } from "./token_rules.js";

/** `GET .../model` reads the model records and the tally; `POST .../model` adds one event for the model of the caller. */
export async function modelRoute(
  request: Request,
  url: URL,
  stub: DurableObjectStub,
  credential: Credential,
): Promise<Response> {
  if (url.search !== "") return errorResponse(400, "bad_request", "the model route takes no query parameter");
  if (request.method === "GET") return stub.fetch(`${OBJECT_ORIGIN}/model`, { headers: authHeader(credential) });
  if (request.method !== "POST") return errorResponse(405, "method_not_allowed", "model needs GET or POST");
  const text = await readJsonText(request, 1024);
  if (!text.ok) return refusalResponse(text.refusal);
  let value: unknown;
  try {
    value = JSON.parse(text.value);
  } catch {
    return errorResponse(400, "bad_request", "the model record must be JSON");
  }
  const input = parseTally(value);
  if (!input.ok) return refusalResponse(input.refusal);
  return command(stub, "/model/record", credential, input.value);
}
