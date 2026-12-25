// GitHub OAuth token exchange at the Worker edge (GitHub REST OAuth authorizations, docs/protocol.md).

import { hashToken, mintToken } from "./auth.js";
import { readJsonText } from "./body.js";
import { addressKey } from "./caller_window.js";
import { REFRESH_TOKEN_RE, grantText, seal, sealKey } from "./console_seal.js";
import { OBJECT_ORIGIN, authHeader, command } from "./forward.js";
import { type LoginEnv, record, verifyGitHub } from "./github_login.js";
import { ACCOUNT_HEADER } from "./login_desk.js";
import { LoginLimits, type LoginResult } from "./login_limits.js";
import { type Result, errorResponse, refusalResponse, refuse } from "./protocol.js";
import { type Credential, TOKEN_RE, isLoginAlias } from "./token_rules.js";

const noStore = { "Cache-Control": "no-store" };

const limits = new LoginLimits();

/** The refusal of a caller that is at one of its limits. No limit here is for the channel. */
function limited(wait: number): Response {
  const response = errorResponse(429, "rate_limited", "too many GitHub logins from this address or account");
  response.headers.set("Retry-After", String(wait));
  return response;
}

interface LoginInput {
  agent?: string;
  role?: "reader" | "sender" | "worker" | "console";
}

function loginInput(text: string): Result<LoginInput> {
  const bad = () =>
    refuse(400, "bad_request", "use an agent name of at most 44 characters and a reader, sender or worker role");
  try {
    const value: unknown = JSON.parse(text);
    const input = record(value);
    if (input !== value || Object.keys(input).some((key) => key !== "agent" && key !== "role")) return bad();
    const { agent, role } = input;
    if (agent !== undefined && !isLoginAlias(agent)) return bad();
    if (role !== undefined && role !== "reader" && role !== "sender" && role !== "worker" && role !== "console")
      return bad();
    return { ok: true, value: { ...(agent === undefined ? {} : { agent }), ...(role === undefined ? {} : { role }) } };
  } catch {
    return refuse(400, "bad_request", "the request body must be JSON");
  }
}

export async function loginRoute(
  request: Request,
  url: URL,
  env: LoginEnv,
  stub: DurableObjectStub,
  channel: string,
): Promise<Response> {
  if (url.protocol !== "https:") return errorResponse(400, "bad_request", "login requires HTTPS");
  if (url.search !== "") return errorResponse(400, "bad_request", "the login route takes no query parameter");
  if (request.method !== "GET" && request.method !== "POST")
    return errorResponse(405, "method_not_allowed", "this route takes GET and POST");
  const clientId = env.COOR_GITHUB_CLIENT_ID;
  const secret = env.COOR_GITHUB_CLIENT_SECRET;
  if (!clientId || !/^[A-Za-z0-9_][A-Za-z0-9_.]{0,99}$/.test(clientId) || !secret)
    return errorResponse(403, "login_disabled", "GitHub login is not enabled");

  // It only reads the policy of the channel. The channel counts nothing before GitHub accepted the token.
  const policy = (refreshed?: Credential) =>
    stub.fetch(`${OBJECT_ORIGIN}/login/status`, refreshed === undefined ? {} : { headers: authHeader(refreshed) });
  if (request.method === "GET") {
    const allowed = await policy();
    if (allowed.status !== 204) return allowed;
    return Response.json({ client_id: clientId }, { headers: noStore });
  }
  const bearer = /^Bearer (gh[ou]_[A-Za-z0-9_]{1,4092})$/i.exec(request.headers.get("Authorization") ?? "")?.[1];
  if (bearer === undefined) return errorResponse(401, "github_token", "a GitHub OAuth token is required");
  const text = await readJsonText(request, 1024);
  if (!text.ok) return refusalResponse(text.refusal);
  const input = loginInput(text.value);
  if (!input.ok) return refusalResponse(input.refusal);
  const previous = request.headers.get("X-Coor-Refresh");
  const previousId = previous === null ? undefined : TOKEN_RE.exec(previous)?.[1];
  if (
    previous !== null &&
    (previousId === undefined || input.value.agent !== undefined || input.value.role !== undefined)
  )
    return errorResponse(400, "bad_request", "refresh needs a coor token and takes no agent or role");
  // The GitHub refresh token of a console sign-in (#381). A header, because an old broker refuses a new body key.
  const renewal = request.headers.get("X-Coor-GitHub-Refresh");
  if (renewal !== null && !REFRESH_TOKEN_RE.test(renewal))
    return errorResponse(400, "bad_request", "the X-Coor-GitHub-Refresh header is not a GitHub refresh token");
  const refresh =
    previous !== null && previousId !== undefined ? { id: previousId, hash: await hashToken(previous) } : undefined;
  const address = addressKey(request);
  const visit = limits.visit(address, Date.now());
  if (visit > 0) return limited(visit);
  const allowed = await policy(refresh === undefined ? undefined : { kind: "token", ...refresh });
  if (allowed.status !== 204) return allowed;

  // The check counts before the call to GitHub, so the logins in progress count too.
  const holder = allowed.headers.get(ACCOUNT_HEADER);
  const check = limits.start(
    address,
    await hashToken(bearer),
    holder === null ? undefined : Number(holder),
    Date.now(),
  );
  if (typeof check === "number") return limited(check);
  let result: LoginResult = "unanswered";
  let verified: Awaited<ReturnType<typeof verifyGitHub>>;
  try {
    verified = await verifyGitHub(clientId, secret, bearer, channel, (id) => check.account(id));
    if (verified.ok) result = "accepted";
    else if (verified.refusal.status === 401 || verified.refusal.status === 403) result = "refused";
  } finally {
    check.end(result);
  }
  if (!verified.ok) return refusalResponse(verified.refusal);
  const { id: account, login, permission } = verified.value;
  const { id, hash, token } = await mintToken();
  // A console session keeps its GitHub grant sealed with a key from the new token, for the permission check (#154).
  // The channel object stores the seal only for a console session, so no other login keeps a refresh token.
  const sealed =
    input.value.role === "console" || previous !== null
      ? await seal(grantText(bearer, renewal), await sealKey(token), id)
      : undefined;
  const answer = await stub.fetch(`${OBJECT_ORIGIN}/login/issue`, {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify({ channel, account, ...input.value, login, permission, id, hash, refresh, sealed }),
  });
  if (answer.status !== 201) return answer;
  const stored: unknown = await answer.json();
  return Response.json({ ...record(stored), token }, { status: 201, headers: noStore });
}

/**
 * The console allow-list of a channel (#121): GET lists it, POST
 * `{"login": "<github-login>", "allow": true|false}` changes it. The channel
 * object checks the caller and the body.
 */
export async function consoleAllowRoute(
  request: Request,
  url: URL,
  stub: DurableObjectStub,
  credential: Credential,
): Promise<Response> {
  if (url.search !== "") return errorResponse(400, "bad_request", "the console allow-list route takes no query");
  if (request.method === "GET")
    return stub.fetch(`${OBJECT_ORIGIN}/console/allow`, { headers: authHeader(credential) });
  if (request.method !== "POST") return errorResponse(405, "method_not_allowed", "this route takes GET and POST");
  const text = await readJsonText(request, 1024);
  if (!text.ok) return refusalResponse(text.refusal);
  let value: unknown;
  try {
    value = JSON.parse(text.value);
  } catch {
    return errorResponse(400, "bad_request", "the request body must be JSON");
  }
  return command(stub, "/console/allow", credential, value);
}

/**
 * The access requests of outside accounts (#336): GET lists them, POST
 * `{"action": "approve"|"deny"|"revoke", "login": ...}` decides one. The
 * channel object checks the caller and the body.
 */
export async function accessRoute(
  request: Request,
  url: URL,
  stub: DurableObjectStub,
  credential: Credential,
  channel: string,
): Promise<Response> {
  if (url.search !== "") return errorResponse(400, "bad_request", "the access request route takes no query");
  if (request.method === "GET")
    return stub.fetch(`${OBJECT_ORIGIN}/access/requests`, { headers: authHeader(credential) });
  if (request.method !== "POST") return errorResponse(405, "method_not_allowed", "this route takes GET and POST");
  const text = await readJsonText(request, 1024);
  if (!text.ok) return refusalResponse(text.refusal);
  let value: unknown;
  try {
    value = JSON.parse(text.value);
  } catch {
    return errorResponse(400, "bad_request", "the request body must be JSON");
  }
  return command(stub, "/access/requests", credential, { channel, input: value });
}
