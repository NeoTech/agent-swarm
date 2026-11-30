// coor broker Worker entry: validates each request at the edge, then routes /v1/channels/<owner>/<repo>/... to one Durable Object for each channel; Cloudflare Workers and Durable Objects docs, NeoTech/agent-swarm#11 (Research 2/7).

import { type AuthEnv, readCredential } from "./auth.js";
import { readJsonText } from "./body.js";
import { parseChannel } from "./channel.js";
import { OBJECT_ORIGIN, authHeader, command } from "./forward.js";
import { parseHeartbeatBody, parseKeyPath, parseReleaseQuery, parseTakeBody } from "./lease_rules.js";
import { type LoginEnv } from "./github_login.js";
import { loginRoute } from "./login_routes.js";
import { parseNextBody } from "./next_rules.js";
import { MAX_REQUEST_BYTES, PROTOCOL_VERSION, errorResponse, refusalResponse } from "./protocol.js";
import { type Credential, holdsToken } from "./token_rules.js";
import { tokenRoutes } from "./token_routes.js";
import { parseReplayQuery, parseSendBody } from "./validate.js";
import { BUILD_COMMIT, BUILD_VERSION } from "./version.js";

export { Channel } from "./channel_object.js";

/** COOR_DEV_AUTH and COOR_ADMIN_SECRET are in worker/src/auth.ts. */
export interface Env extends AuthEnv, LoginEnv {
  CHANNEL: DurableObjectNamespace;
  /** The time of the install, set by `coor install` (docs/install.md). It is not a secret. */
  COOR_DEPLOYED_AT?: string;
}

const CHANNEL_PREFIX = "/v1/channels/";

/** The form of `COOR_DEPLOYED_AT`: an RFC 3339 UTC time with seconds. */
const DEPLOYED_AT_FORM = /^\d{4}-\d{2}-\d{2}T\d{2}:\d{2}:\d{2}Z$/;

/**
 * The answer of `GET /health` (docs/protocol.md, section 1): the build of the
 * Worker and the time of the install. It has no secret and no binding text
 * other than the checked install time.
 */
function health(env: Env): Response {
  const deployedAt = env.COOR_DEPLOYED_AT;
  return Response.json({
    ok: true,
    service: "coor",
    protocol: PROTOCOL_VERSION,
    version: BUILD_VERSION,
    commit: BUILD_COMMIT,
    deployed_at: typeof deployedAt === "string" && DEPLOYED_AT_FORM.test(deployedAt) ? deployedAt : null,
  });
}

/** The one refusal for a client text with the form of a token (decision 6.10). The answer does not repeat the text. */
function tokenInText(): Response {
  return errorResponse(
    400,
    "bad_request",
    "the request holds a token: a token must never be in a message, a lease key, a module or a reason",
  );
}

async function send(
  request: Request,
  stub: DurableObjectStub,
  channel: string,
  credential: Credential,
): Promise<Response> {
  const text = await readJsonText(request, MAX_REQUEST_BYTES);
  if (!text.ok) return refusalResponse(text.refusal);
  const input = parseSendBody(text.value);
  if (!input.ok) return refusalResponse(input.refusal);
  // Each reader of the channel gets the log, so a token must never be in it.
  if (holdsToken(input.value.to, input.value.body, input.value.nonce)) return tokenInText();
  // The command has no sender: the channel object takes it from the credential.
  return command(stub, "/send", credential, {
    channel,
    to: input.value.to,
    body: input.value.body,
    nonce: input.value.nonce,
  });
}

/**
 * The lease and heartbeat routes of docs/protocol.md (sections 7 and 8).
 * `rest` are the path parts after the channel. A command has no agent: the
 * channel object takes the holder from the credential.
 */
async function leases(
  request: Request,
  url: URL,
  stub: DurableObjectStub,
  channel: string,
  credential: Credential,
  rest: string[],
): Promise<Response> {
  const method = request.method;
  const wrongMethod = errorResponse(405, "method_not_allowed", "this route does not take this method");
  // Only the release has a query: the reason of a forced release.
  const isRelease = rest[0] === "leases" && rest.length > 1 && method === "DELETE";
  if (url.search !== "" && !isRelease) return errorResponse(400, "bad_request", "this route takes no query parameter");
  if (rest[0] === "heartbeat") {
    if (method !== "POST") return wrongMethod;
    const text = await readJsonText(request, MAX_REQUEST_BYTES, true);
    if (!text.ok) return refusalResponse(text.refusal);
    const body = parseHeartbeatBody(text.value);
    if (!body.ok) return refusalResponse(body.refusal);
    return command(stub, "/lease/heartbeat", credential, { channel });
  }
  if (rest.length === 1) {
    if (method === "GET") return command(stub, "/lease/list", credential, { channel });
    if (method !== "POST") return wrongMethod;
    const text = await readJsonText(request, MAX_REQUEST_BYTES);
    if (!text.ok) return refusalResponse(text.refusal);
    const input = parseTakeBody(text.value);
    if (!input.ok) return refusalResponse(input.refusal);
    // The key and the modules go into the `lease` message that each reader gets.
    if (holdsToken(input.value.key, ...input.value.modules)) return tokenInText();
    return command(stub, "/lease/take", credential, { channel, ...input.value });
  }
  const key = parseKeyPath(rest.slice(1));
  if (!key.ok) return refusalResponse(key.refusal);
  if (method !== "DELETE") return wrongMethod;
  const reason = parseReleaseQuery(url.searchParams);
  if (!reason.ok) return refusalResponse(reason.refusal);
  if (holdsToken(key.value)) return tokenInText();
  return command(stub, "/lease/release", credential, { channel, key: key.value, reason: reason.value });
}

/** The dispatcher route of docs/protocol.md (section 14). The candidate list is data from the client: the broker holds no GitHub token. */
async function next(
  request: Request,
  url: URL,
  stub: DurableObjectStub,
  channel: string,
  credential: Credential,
): Promise<Response> {
  if (url.search !== "") return errorResponse(400, "bad_request", "this route takes no query parameter");
  if (request.method !== "POST")
    return errorResponse(405, "method_not_allowed", "this route does not take this method");
  const text = await readJsonText(request, MAX_REQUEST_BYTES);
  if (!text.ok) return refusalResponse(text.refusal);
  const input = parseNextBody(text.value);
  if (!input.ok) return refusalResponse(input.refusal);
  // The command has no agent: the channel object takes the holder from the credential.
  return command(stub, "/lease/next", credential, { channel, next: input.value });
}

async function route(request: Request, env: Env): Promise<Response> {
  const url = new URL(request.url);
  if (url.pathname === "/health") {
    return health(env);
  }
  if (!url.pathname.startsWith(CHANNEL_PREFIX)) {
    return errorResponse(404, "not_found", "unknown route");
  }
  const parts = url.pathname.slice(CHANNEL_PREFIX.length).split("/");
  const channel = parseChannel(parts[0] ?? "", parts[1] ?? "");
  if (!channel.ok) {
    return errorResponse(400, "bad_channel", channel.error);
  }
  // The channel name is in each stored message.
  if (holdsToken(channel.display)) return errorResponse(400, "bad_channel", "the channel name holds a token");
  const resource = parts[2] ?? "";
  const stub = env.CHANNEL.get(env.CHANNEL.idFromName(channel.key));
  if (resource === "login" && parts.length === 3) return loginRoute(request, url, env, stub, channel.key);
  const loginConfig = resource === "login" && parts.length === 4 && parts[3] === "config";
  const caller = await readCredential(request, env, url.hostname, resource === "tokens" || loginConfig);
  if (!caller.ok) return refusalResponse(caller.refusal);
  const credential = caller.value;
  if (loginConfig) {
    if (request.method !== "PUT") return errorResponse(405, "method_not_allowed", "the login config route takes PUT");
    if (url.search !== "") return errorResponse(400, "bad_request", "the login config route takes no query");
    const text = await readJsonText(request, 1024);
    if (!text.ok) return refusalResponse(text.refusal);
    let value: unknown;
    try {
      value = JSON.parse(text.value);
    } catch {
      return errorResponse(400, "bad_request", "the request body must be JSON");
    }
    return command(stub, "/login/config", credential, value);
  }
  if (resource === "identity" && parts.length === 3) {
    if (request.method !== "GET")
      return errorResponse(405, "method_not_allowed", "this route does not take this method");
    if (url.search !== "") return errorResponse(400, "bad_request", "the identity route takes no query parameter");
    return stub.fetch(`${OBJECT_ORIGIN}/identity`, { headers: authHeader(credential) });
  }
  if (resource === "tokens") {
    return tokenRoutes(request, url, stub, channel.key, credential, parts.slice(2));
  }
  if (resource === "leases" || (resource === "heartbeat" && parts.length === 3)) {
    return leases(request, url, stub, channel.display, credential, parts.slice(2));
  }
  if (resource === "next" && parts.length === 3) return next(request, url, stub, channel.display, credential);
  if (parts.length !== 3 || (resource !== "messages" && resource !== "stream")) {
    return errorResponse(404, "not_found", "unknown route");
  }
  if (resource === "messages" && request.method === "POST") {
    return send(request, stub, channel.display, credential);
  }
  if (request.method !== "GET") {
    return errorResponse(405, "method_not_allowed", "this route does not take this method");
  }
  if (resource === "messages") {
    const query = parseReplayQuery(url.searchParams);
    if (!query.ok) return refusalResponse(query.refusal);
    return stub.fetch(`${OBJECT_ORIGIN}/replay?after=${query.value.after}&limit=${query.value.limit}`, {
      headers: authHeader(credential),
    });
  }
  if (url.search !== "") {
    return errorResponse(400, "bad_request", "the stream takes no query parameter");
  }
  if (request.headers.get("Upgrade")?.toLowerCase() !== "websocket") {
    return errorResponse(426, "upgrade_required", "the stream needs a WebSocket upgrade");
  }
  return stub.fetch(`${OBJECT_ORIGIN}/stream`, { headers: { Upgrade: "websocket", ...authHeader(credential) } });
}

export default {
  async fetch(request: Request, env: Env): Promise<Response> {
    try {
      return await route(request, env);
    } catch (error) {
      // The log line has the error name only: an error message could hold
      // request data.
      console.error("coor: request failed:", error instanceof Error ? error.name : "unknown error");
      return errorResponse(500, "internal", "the broker could not complete the request");
    }
  },
} satisfies ExportedHandler<Env>;
