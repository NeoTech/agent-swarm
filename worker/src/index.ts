// coor broker Worker entry: validates each request at the edge, then routes /v1/channels/<owner>/<repo>/... to one Durable Object for each channel; Cloudflare Workers and Durable Objects docs, NeoTech/agent-swarm#11 (Research 2/7).

import { authenticate } from "./auth.js";
import { parseChannel } from "./channel.js";
import { AGENT_HEADER } from "./channel_object.js";
import { MAX_REQUEST_BYTES, PROTOCOL_VERSION, type Result, errorResponse, refusalResponse, refuse } from "./protocol.js";
import { decodeUtf8, parseReplayQuery, parseSendBody } from "./validate.js";

export { Channel } from "./channel_object.js";

export interface Env {
  CHANNEL: DurableObjectNamespace;
  /** Only for local tests. See worker/src/auth.ts. */
  COOR_DEV_AUTH?: string;
}

const CHANNEL_PREFIX = "/v1/channels/";
/** The address of the object. Only the path has a meaning. */
const OBJECT_ORIGIN = "https://channel.internal";

/** Read a request body, but never more than `max` bytes. */
async function readBounded(request: Request, max: number): Promise<Result<Uint8Array>> {
  const tooLarge = refuse(413, "too_large", `the request body is longer than ${max} bytes`);
  const declared = request.headers.get("Content-Length");
  if (declared !== null) {
    if (!/^[0-9]{1,15}$/.test(declared)) return refuse(400, "bad_request", "bad Content-Length");
    if (Number(declared) > max) return tooLarge;
  }
  if (request.body === null) return { ok: true, value: new Uint8Array(0) };
  const reader = request.body.getReader();
  const bytes = new Uint8Array(max);
  let length = 0;
  for (;;) {
    const chunk = await reader.read();
    if (chunk.done) break;
    if (length + chunk.value.length > max) {
      await reader.cancel();
      return tooLarge;
    }
    bytes.set(chunk.value, length);
    length += chunk.value.length;
  }
  return { ok: true, value: bytes.subarray(0, length) };
}

async function send(request: Request, stub: DurableObjectStub, channel: string, agent: string): Promise<Response> {
  const type = request.headers.get("Content-Type") ?? "";
  if (!/^application\/json\s*(;|$)/i.test(type)) {
    return errorResponse(400, "bad_request", "Content-Type must be application/json");
  }
  const bytes = await readBounded(request, MAX_REQUEST_BYTES);
  if (!bytes.ok) return refusalResponse(bytes.refusal);
  const text = decodeUtf8(bytes.value);
  if (text === null) return errorResponse(400, "bad_request", "the request body is not valid UTF-8");
  const input = parseSendBody(text);
  if (!input.ok) return refusalResponse(input.refusal);
  const command = { channel, from: agent, to: input.value.to, body: input.value.body, nonce: input.value.nonce };
  return stub.fetch(`${OBJECT_ORIGIN}/send`, {
    method: "POST",
    headers: { "Content-Type": "application/json" },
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
  const caller = authenticate(request, env.COOR_DEV_AUTH);
  if (!caller.ok) return refusalResponse(caller.refusal);
  const resource = parts[2] ?? "";
  if (resource === "leases" || (resource === "heartbeat" && parts.length === 3)) {
    return errorResponse(501, "not_implemented", "leases and the heartbeat come with NeoTech/agent-swarm#7");
  }
  if (parts.length !== 3 || (resource !== "messages" && resource !== "stream")) {
    return errorResponse(404, "not_found", "unknown route");
  }
  const stub = env.CHANNEL.get(env.CHANNEL.idFromName(channel.key));
  const agent = caller.value.agent;
  if (resource === "messages" && request.method === "POST") {
    return send(request, stub, channel.display, agent);
  }
  if (request.method !== "GET") {
    return errorResponse(405, "method_not_allowed", "this route does not take this method");
  }
  if (resource === "messages") {
    const query = parseReplayQuery(url.searchParams);
    if (!query.ok) return refusalResponse(query.refusal);
    return stub.fetch(`${OBJECT_ORIGIN}/replay?after=${query.value.after}&limit=${query.value.limit}`);
  }
  if (url.search !== "") {
    return errorResponse(400, "bad_request", "the stream takes no query parameter");
  }
  if (request.headers.get("Upgrade")?.toLowerCase() !== "websocket") {
    return errorResponse(426, "upgrade_required", "the stream needs a WebSocket upgrade");
  }
  return stub.fetch(`${OBJECT_ORIGIN}/stream`, { headers: { Upgrade: "websocket", [AGENT_HEADER]: agent } });
}

export default {
  async fetch(request: Request, env: Env): Promise<Response> {
    try {
      return await route(request, env);
    } catch (error) {
      console.error("coor: request failed:", error instanceof Error ? error.message : "unknown error");
      return errorResponse(500, "internal", "the broker could not complete the request");
    }
  },
} satisfies ExportedHandler<Env>;
