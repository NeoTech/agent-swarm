// The public churn routes of issue #332 (docs/protocol.md, "Lease churn"): `GET .../churn` lists the Churning box, `POST .../churn/clear` clears one item; RFC 9110 methods, validated at the Worker edge.
import { readJsonText } from "./body.js";
import { OBJECT_ORIGIN, authHeader, command } from "./forward.js";
import { keyFamily } from "./lease_rules.js";
import { errorResponse, refusalResponse } from "./protocol.js";
import type { Credential } from "./token_rules.js";
import { parseObject } from "./validate.js";

/** `rest` is the path after `churn`: empty for the list, `["clear"]` for a clear. */
export async function churnRoute(
  request: Request,
  url: URL,
  stub: DurableObjectStub,
  credential: Credential,
  rest: readonly string[],
): Promise<Response> {
  if (url.search !== "") return errorResponse(400, "bad_request", "the churn routes take no query parameter");
  if (rest.length === 0) {
    if (request.method !== "GET") return errorResponse(405, "method_not_allowed", "the churn list needs GET");
    return stub.fetch(`${OBJECT_ORIGIN}/churn/list`, { headers: authHeader(credential) });
  }
  if (rest.length !== 1 || rest[0] !== "clear") return errorResponse(404, "not_found", "unknown route");
  if (request.method !== "POST") return errorResponse(405, "method_not_allowed", "the churn clear needs POST");
  const text = await readJsonText(request, 1024);
  if (!text.ok) return refusalResponse(text.refusal);
  const body = parseObject(text.value);
  if (!body.ok) return refusalResponse(body.refusal);
  const { key } = body.value;
  if (Object.keys(body.value).length !== 1 || typeof key !== "string" || keyFamily(key) === null)
    return errorResponse(400, "bad_request", 'the churn clear takes one field "key" with a lease key');
  return command(stub, "/churn/clear", credential, { key });
}
