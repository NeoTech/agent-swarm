// The HTTP boundary of the process version (NeoTech/agent-swarm#517): GET reads, PUT sets, POST /process/read reports a read; WHATWG Fetch standard and docs/protocol.md section 31.
import { containsAdminSecret } from "./auth.js";
import { readJsonText } from "./body.js";
import { authHeader, command, OBJECT_ORIGIN } from "./forward.js";
import type { Env } from "./index.js";
import { PROCESS_RULE, READ_RULE, processInput, readInput } from "./process_version.js";
import { errorResponse, refusalResponse } from "./protocol.js";
import type { Credential } from "./token_rules.js";
import { containsWebSecret } from "./web_console.js";

/** The largest body: 64 paths of 200 characters and a summary of 500, with JSON escapes. */
const MAX_BODY = 32 * 1024;

async function body(request: Request): Promise<{ ok: true; value: unknown } | { ok: false; response: Response }> {
  const text = await readJsonText(request, MAX_BODY);
  if (!text.ok) return { ok: false, response: refusalResponse(text.refusal) };
  try {
    return { ok: true, value: JSON.parse(text.value) };
  } catch {
    return { ok: false, response: errorResponse(400, "bad_request", "the process route needs JSON") };
  }
}

export async function processRoute(
  request: Request,
  stub: DurableObjectStub,
  credential: Credential,
  env: Env,
  read: boolean,
  channel: string,
): Promise<Response> {
  if (new URL(request.url).search !== "") return errorResponse(400, "bad_request", "the process route takes no query");
  if (read) {
    if (request.method !== "POST") return errorResponse(405, "method_not_allowed", "process/read needs POST");
    const value = await body(request);
    if (!value.ok) return value.response;
    if (!readInput(value.value)) return errorResponse(400, "bad_request", READ_RULE);
    return command(stub, "/process/read", credential, value.value);
  }
  if (request.method === "GET") return stub.fetch(`${OBJECT_ORIGIN}/process`, { headers: authHeader(credential) });
  if (request.method !== "PUT") return errorResponse(405, "method_not_allowed", "process needs GET or PUT");
  const value = await body(request);
  if (!value.ok) return value.response;
  if (!processInput(value.value)) return errorResponse(400, "bad_request", PROCESS_RULE);
  // The version goes to each agent of the channel: no secret can be in it.
  const fields = [value.value.summary, ...value.value.files];
  const github = env.COOR_GITHUB_CLIENT_SECRET;
  if (
    containsAdminSecret(env.COOR_ADMIN_SECRET, ...fields) ||
    containsWebSecret(request, env, ...fields) ||
    (github !== undefined && github !== "" && fields.some((field) => field.includes(github)))
  )
    return errorResponse(400, "bad_request", "the process version holds a secret");
  // The channel name goes with the value: the event of the first set can be the first message of the log.
  return command(stub, "/process/set", credential, { channel, value: value.value });
}
