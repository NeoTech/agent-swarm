// The token routes at the edge: issue, list and revoke for an admin (docs/protocol.md, section 13); NeoTech/agent-swarm#6. The channel object checks the admin role and keeps the table.

import { containsAdminSecret, mintToken } from "./auth.js";
import { readJsonText } from "./body.js";
import { command } from "./forward.js";
import { MAX_REQUEST_BYTES, errorResponse, refusalResponse } from "./protocol.js";
import { type Credential, parseIssueBody, parseRevokeBody } from "./token_rules.js";

/** An answer with a token must not stay in a cache. */
const NO_STORE = { "Cache-Control": "no-store" };

/**
 * Serve `.../tokens` and `.../tokens/revoke`. `rest` are the path parts
 * after the channel. The Worker makes the token and gives the channel
 * object only its id and its hash.
 */
export async function tokenRoutes(
  request: Request,
  url: URL,
  stub: DurableObjectStub,
  channel: string,
  credential: Credential,
  rest: string[],
  adminSecret: string | undefined,
): Promise<Response> {
  const secretInText = () => errorResponse(400, "bad_request", "a request field holds a secret");
  const wrongMethod = errorResponse(405, "method_not_allowed", "this route does not take this method");
  if (url.search !== "") return errorResponse(400, "bad_request", "this route takes no query parameter");
  if (rest.length === 2 && rest[1] === "revoke") {
    if (request.method !== "POST") return wrongMethod;
    const text = await readJsonText(request, MAX_REQUEST_BYTES);
    if (!text.ok) return refusalResponse(text.refusal);
    const target = parseRevokeBody(text.value);
    if (!target.ok) return refusalResponse(target.refusal);
    if (containsAdminSecret(adminSecret, target.value.reason, "agent" in target.value ? target.value.agent : null))
      return secretInText();
    return command(stub, "/tokens/revoke", credential, { channel, target: target.value });
  }
  if (rest.length !== 1) return errorResponse(404, "not_found", "unknown route");
  if (request.method === "GET") return command(stub, "/tokens/list", credential, {});
  if (request.method !== "POST") return wrongMethod;
  const text = await readJsonText(request, MAX_REQUEST_BYTES);
  if (!text.ok) return refusalResponse(text.refusal);
  const input = parseIssueBody(text.value);
  if (!input.ok) return refusalResponse(input.refusal);
  if (containsAdminSecret(adminSecret, input.value.reason, input.value.agent, input.value.owner)) return secretInText();
  const minted = await mintToken();
  const answer = await command(stub, "/tokens/issue", credential, {
    channel,
    id: minted.id,
    hash: minted.hash,
    input: input.value,
  });
  if (answer.status !== 201) return answer;
  const stored: unknown = await answer.json();
  if (typeof stored !== "object" || stored === null) {
    return errorResponse(500, "internal", "the broker could not complete the request");
  }
  // This answer is the only place where the token text is shown.
  return Response.json({ ...stored, token: minted.token }, { status: 201, headers: NO_STORE });
}
