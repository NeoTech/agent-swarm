// Alias HTTP boundary from the WHATWG Fetch standard and the channel protocol in docs/protocol.md.
import { aliasInput } from "./aliases.js";
import { containsAdminSecret } from "./auth.js";
import { readJsonText } from "./body.js";
import { authHeader, command, OBJECT_ORIGIN } from "./forward.js";
import type { Env } from "./index.js";
import { errorResponse, refusalResponse } from "./protocol.js";
import { type Credential, holdsToken } from "./token_rules.js";
import { containsWebSecret } from "./web_console.js";

export async function aliasRoute(
  request: Request,
  stub: DurableObjectStub,
  credential: Credential,
  env: Env,
): Promise<Response> {
  if (new URL(request.url).search !== "") return errorResponse(400, "bad_request", "aliases takes no query");
  if (request.method === "GET") return stub.fetch(`${OBJECT_ORIGIN}/aliases`, { headers: authHeader(credential) });
  if (request.method !== "POST") return errorResponse(405, "method_not_allowed", "aliases needs GET or POST");
  const text = await readJsonText(request, 1024);
  if (!text.ok) return refusalResponse(text.refusal);
  let value: unknown;
  try {
    value = JSON.parse(text.value);
  } catch {
    return errorResponse(400, "bad_request", "alias needs JSON");
  }
  if (!aliasInput(value)) return errorResponse(400, "bad_request", "invalid alias");
  const fields = [value.agent_id, value.name ?? ""];
  if (
    holdsToken(...fields) ||
    containsAdminSecret(env.COOR_ADMIN_SECRET, ...fields) ||
    containsWebSecret(request, env, ...fields) ||
    (env.COOR_GITHUB_CLIENT_SECRET && fields.some((field) => field.includes(env.COOR_GITHUB_CLIENT_SECRET ?? "")))
  )
    return errorResponse(400, "bad_request", "alias holds a secret");
  return command(stub, "/aliases", credential, value);
}
