// The HTTP boundary of runner enrolment (NeoTech/agent-swarm#304): one POST route with typed operations; WHATWG Fetch standard, docs/protocol.md section 31.
import { containsAdminSecret } from "./auth.js";
import { readJsonText } from "./body.js";
import { command } from "./forward.js";
import type { Env } from "./index.js";
import { MAX_REQUEST_BYTES, errorResponse, refusalResponse } from "./protocol.js";
import { ADMIN_OPS, MAX_RUNNER_BYTES, parseRunnerOp } from "./runner_rules.js";
import { RUNNERS_ADMIN_PATH, RUNNERS_PATH } from "./runner_service.js";
import { type Credential, holdsToken } from "./token_rules.js";
import { containsWebSecret } from "./web_console.js";

/** Each text in a JSON value, at each depth. */
function textsOf(value: unknown): string[] {
  if (typeof value === "string") return [value];
  if (typeof value !== "object" || value === null) return [];
  return Object.values(value).flatMap(textsOf);
}

/** The SHA-256 fingerprint of a public key in hex. */
async function fingerprint(keyHex: string): Promise<string> {
  const bytes = Uint8Array.from(keyHex.match(/../g) ?? [], (pair) => parseInt(pair, 16));
  const digest = await crypto.subtle.digest("SHA-256", bytes);
  return Array.from(new Uint8Array(digest), (byte) => byte.toString(16).padStart(2, "0")).join("");
}

export async function runnersRoute(
  request: Request,
  url: URL,
  stub: DurableObjectStub,
  channel: string,
  credential: Credential,
  env: Env,
  checkBody: (text: string) => Promise<void>,
): Promise<Response> {
  if (url.search !== "") return errorResponse(400, "bad_request", "the runners route takes no query");
  if (request.method !== "POST") return errorResponse(405, "method_not_allowed", "the runners route needs POST");
  const text = await readJsonText(request, MAX_RUNNER_BYTES);
  if (!text.ok) return refusalResponse(text.refusal);
  let value: unknown;
  try {
    value = JSON.parse(text.value);
  } catch {
    return errorResponse(400, "bad_request", "the runners route needs JSON");
  }
  if (typeof value === "object" && value !== null && "fingerprint" in value && "public_key" in value)
    return errorResponse(400, "bad_request", "the broker makes the fingerprint of a new key itself");
  const key = (value as Record<string, unknown> | null)?.["public_key"];
  if (typeof key === "string" && /^[0-9a-f]{64}$/.test(key))
    value = { ...(value as object), fingerprint: await fingerprint(key) };
  // This is first: only a good operation has a known depth, and the refusal never repeats a client text.
  const op = parseRunnerOp(value);
  if (!op.ok) return refusalResponse(op.refusal);
  // No registration token, GitHub token, private key or clear JIT config can go into the broker (condition C7).
  const texts = textsOf(value);
  if (
    holdsToken(...texts) ||
    containsAdminSecret(env.COOR_ADMIN_SECRET, ...texts) ||
    containsWebSecret(request, env, ...texts)
  )
    return errorResponse(400, "bad_request", "the request holds a secret");
  // The admin secret is not an agent. It reads the list on the admin path.
  const path = ADMIN_OPS.has(op.value.op) || credential.kind === "secret" ? RUNNERS_ADMIN_PATH : RUNNERS_PATH;
  const answer = await command(stub, path, credential, { channel, value });
  // The leak check before authentication reads 16 KiB only (#154).
  if (text.value.length > MAX_REQUEST_BYTES && answer.status !== 401 && answer.status !== 403)
    await checkBody(text.value);
  return answer;
}
