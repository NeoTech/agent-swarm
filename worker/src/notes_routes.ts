// The HTTP boundary of the channel notes (NeoTech/agent-swarm#338): GET reads, PUT sets; WHATWG Fetch standard and docs/protocol.md section 27.
import { containsAdminSecret } from "./auth.js";
import { readJsonText } from "./body.js";
import { MAX_NOTES_BYTES, NOTES_RULE, notesInput } from "./channel_notes.js";
import { authHeader, command, OBJECT_ORIGIN } from "./forward.js";
import type { Env } from "./index.js";
import { errorResponse, refusalResponse } from "./protocol.js";
import { type Credential, holdsToken } from "./token_rules.js";
import { containsWebSecret } from "./web_console.js";

export async function notesRoute(
  request: Request,
  stub: DurableObjectStub,
  credential: Credential,
  env: Env,
): Promise<Response> {
  if (new URL(request.url).search !== "") return errorResponse(400, "bad_request", "notes takes no query");
  if (request.method === "GET") return stub.fetch(`${OBJECT_ORIGIN}/notes`, { headers: authHeader(credential) });
  if (request.method !== "PUT") return errorResponse(405, "method_not_allowed", "notes needs GET or PUT");
  // JSON escapes can make the body up to six times the text: é is six bytes for two.
  const text = await readJsonText(request, MAX_NOTES_BYTES * 6 + 256);
  if (!text.ok) return refusalResponse(text.refusal);
  let value: unknown;
  try {
    value = JSON.parse(text.value);
  } catch {
    return errorResponse(400, "bad_request", "notes need JSON");
  }
  if (!notesInput(value)) return errorResponse(400, "bad_request", NOTES_RULE);
  // The notes go to each agent of the channel: no secret can be in them.
  const fields = [value.text, value.agent_pattern ?? ""];
  if (
    holdsToken(...fields) ||
    containsAdminSecret(env.COOR_ADMIN_SECRET, ...fields) ||
    containsWebSecret(request, env, ...fields) ||
    (env.COOR_GITHUB_CLIENT_SECRET && fields.some((field) => field.includes(env.COOR_GITHUB_CLIENT_SECRET ?? "")))
  )
    return errorResponse(400, "bad_request", "notes hold a secret");
  return command(stub, "/notes/set", credential, value);
}
