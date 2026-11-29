// coor broker Worker entry: validates each request at the edge, then routes /v1/channels/<owner>/<repo>/... to one Durable Object for each channel; Cloudflare Workers and Durable Objects docs, NeoTech/agent-swarm#11 (Research 2/7).

import { type AuthEnv, readCredential } from "./auth.js";
import { readJsonText } from "./body.js";
import { parseChannel } from "./channel.js";
import { AUTH_HEADER } from "./gate.js";
import { MAX_REQUEST_BYTES, PROTOCOL_VERSION, errorResponse, refusalResponse } from "./protocol.js";
import { type Credential, holdsToken } from "./token_rules.js";
import { tokenRoutes } from "./token_routes.js";
import { parseReplayQuery, parseSendBody } from "./validate.js";

export { Channel } from "./channel_object.js";

/** COOR_DEV_AUTH and COOR_ADMIN_SECRET are in worker/src/auth.ts. */
export interface Env extends AuthEnv {
  CHANNEL: DurableObjectNamespace;
}

const CHANNEL_PREFIX = "/v1/channels/";
/** The address of the object. Only the path has a meaning. */
const OBJECT_ORIGIN = "https://channel.internal";

async function send(request: Request, stub: DurableObjectStub, channel: string, credential: Credential): Promise<Response> {
  const text = await readJsonText(request, MAX_REQUEST_BYTES);
  if (!text.ok) return refusalResponse(text.refusal);
  const input = parseSendBody(text.value);
  if (!input.ok) return refusalResponse(input.refusal);
  // Each reader of the channel gets the log, so a token must never be in it.
  if (holdsToken(input.value.body)) {
    return errorResponse(400, "bad_request", "the message body holds a token: a token must never be in a message");
  }
  // The command has no sender: the channel object takes it from the credential.
  const command = { channel, to: input.value.to, body: input.value.body, nonce: input.value.nonce };
  return stub.fetch(`${OBJECT_ORIGIN}/send`, {
    method: "POST",
    headers: { "Content-Type": "application/json", [AUTH_HEADER]: JSON.stringify(credential) },
    body: JSON.stringify(command),
  });
}

async function route(request: Request, env: Env): Promise<Response> {
  const url = new URL(request.url);
  if (url.pathname === "/health") {
    return Response.json({ ok: true, service: "coor", protocol: PROTOCOL_VERSION });
  }
  if (!url.pathname.startsWith(CHANNEL_PREFIX)) {
    return errorResponse(404, "not_found", "unknown route");
  }
  const parts = url.pathname.slice(CHANNEL_PREFIX.length).split("/");
  const channel = parseChannel(parts[0] ?? "", parts[1] ?? "");
  if (!channel.ok) {
    return errorResponse(400, "bad_channel", channel.error);
  }
  const resource = parts[2] ?? "";
  const caller = await readCredential(request, env, url.hostname, resource === "tokens");
  if (!caller.ok) return refusalResponse(caller.refusal);
  const credential = caller.value;
  if (resource === "leases" || (resource === "heartbeat" && parts.length === 3)) {
    return errorResponse(501, "not_implemented", "leases and the heartbeat come with NeoTech/agent-swarm#7");
  }
  const stub = env.CHANNEL.get(env.CHANNEL.idFromName(channel.key));
  if (resource === "tokens") {
    return tokenRoutes(request, url, stub, OBJECT_ORIGIN, credential, parts.slice(2));
  }
  if (parts.length !== 3 || (resource !== "messages" && resource !== "stream")) {
    return errorResponse(404, "not_found", "unknown route");
  }
  const auth = { [AUTH_HEADER]: JSON.stringify(credential) };
  if (resource === "messages" && request.method === "POST") {
    return send(request, stub, channel.display, credential);
  }
  if (request.method !== "GET") {
    return errorResponse(405, "method_not_allowed", "this route does not take this method");
  }
  if (resource === "messages") {
    const query = parseReplayQuery(url.searchParams);
    if (!query.ok) return refusalResponse(query.refusal);
    return stub.fetch(`${OBJECT_ORIGIN}/replay?after=${query.value.after}&limit=${query.value.limit}`, { headers: auth });
  }
  if (url.search !== "") {
    return errorResponse(400, "bad_request", "the stream takes no query parameter");
  }
  if (request.headers.get("Upgrade")?.toLowerCase() !== "websocket") {
    return errorResponse(426, "upgrade_required", "the stream needs a WebSocket upgrade");
  }
  return stub.fetch(`${OBJECT_ORIGIN}/stream`, { headers: { Upgrade: "websocket", ...auth } });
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
