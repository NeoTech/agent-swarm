// Queue HTTP boundary for issue #82; broker credential forwarding and bounded JSON per docs/protocol.md.
import { containsAdminSecret } from "./auth.js";
import { readJsonText } from "./body.js";
import { command } from "./forward.js";
import { MAX_REQUEST_BYTES, errorResponse, refusalResponse } from "./protocol.js";
import type { Credential } from "./token_rules.js";
import { parseWorkflow } from "./workflow_rules.js";
export async function workflowRoute(
  request: Request,
  stub: DurableObjectStub,
  channel: string,
  credential: Credential,
  secret?: string,
): Promise<Response> {
  if (request.method !== "POST") return errorResponse(405, "method_not_allowed", "queue needs POST");
  if (new URL(request.url).search !== "") return errorResponse(400, "bad_request", "queue takes no query");
  const text = await readJsonText(request, MAX_REQUEST_BYTES);
  if (!text.ok) return refusalResponse(text.refusal);
  const parsed = parseWorkflow(text.value);
  if (!parsed.ok) return refusalResponse(parsed.refusal);
  if (containsAdminSecret(secret, ...Object.values(parsed.value).filter((v): v is string => typeof v === "string")))
    return errorResponse(400, "bad_request", "queue text holds a secret");
  return command(stub, "/workflow", credential, { channel, input: parsed.value });
}
