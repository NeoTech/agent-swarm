// Profile HTTP boundary per RFC 9110 and issue #119; rejects secrets before storage.
import { containsAdminSecret } from "./auth.js";
import { readJsonText } from "./body.js";
import { authHeader, command, OBJECT_ORIGIN } from "./forward.js";
import type { Env } from "./index.js";
import { profileInput, profileTexts } from "./profile_rules.js";
import { errorResponse, refusalResponse } from "./protocol.js";
import { type Credential, isTokenAgent } from "./token_rules.js";
import { containsWebSecret } from "./web_console.js";

export async function profileRoute(
  request: Request,
  stub: DurableObjectStub,
  credential: Credential,
  env: Env,
  self: boolean,
): Promise<Response> {
  const url = new URL(request.url),
    path = self ? "/profile" : "/profiles";
  const keys = [...url.searchParams.keys()];
  if (
    keys.length &&
    ((request.method !== "GET" && request.method !== "DELETE") ||
      self ||
      keys.length !== 1 ||
      keys[0] !== "agent_id" ||
      !isTokenAgent(url.searchParams.get("agent_id")))
  )
    return errorResponse(400, "bad_request", "invalid profile query");
  if (request.method === "GET" && !self)
    return stub.fetch(`${OBJECT_ORIGIN}${path}${url.search}`, { headers: authHeader(credential) });
  if (request.method === "DELETE" && !self) {
    if (keys.length === 0) return errorResponse(400, "bad_request", "name the agent of the profile");
    return stub.fetch(`${OBJECT_ORIGIN}${path}${url.search}`, { method: "DELETE", headers: authHeader(credential) });
  }
  if (request.method !== "POST")
    return errorResponse(405, "method_not_allowed", self ? "profile needs POST" : "profiles needs GET, POST or DELETE");
  const text = await readJsonText(request, 4096);
  if (!text.ok) return refusalResponse(text.refusal);
  let input: unknown;
  try {
    input = JSON.parse(text.value);
  } catch {
    return errorResponse(400, "bad_request", "profile needs JSON");
  }
  if (!profileInput(input)) return errorResponse(400, "bad_request", "invalid profile");
  const fields = profileTexts(input);
  if (
    containsAdminSecret(env.COOR_ADMIN_SECRET, ...fields) ||
    containsWebSecret(request, env, ...fields) ||
    (env.COOR_GITHUB_CLIENT_SECRET && fields.some((field) => field.includes(env.COOR_GITHUB_CLIENT_SECRET ?? "")))
  )
    return errorResponse(400, "bad_request", "profile holds a secret");
  return command(stub, path, credential, input);
}
