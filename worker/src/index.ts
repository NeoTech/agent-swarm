// coor broker Worker entry: validates each request at the edge, then routes /v1/channels/<owner>/<repo>/... to one Durable Object for each channel; Cloudflare Workers and Durable Objects docs, NeoTech/agent-swarm#11 (Research 2/7).

import { authenticate } from "./auth.js";
import { readBounded } from "./body.js";
import { parseChannel } from "./channel.js";
import { AGENT_HEADER } from "./channel_object.js";
import { MAX_REQUEST_BYTES, PROTOCOL_VERSION, type Result, errorResponse, refusalResponse, refuse } from "./protocol.js";
import { parseHeartbeatBody, parseKeyPath, parseTakeBody } from "./lease_rules.js";
import { parseNextBody } from "./next_rules.js";
import { decodeUtf8, parseReplayQuery, parseSendBody } from "./validate.js";
import { BUILD_COMMIT, BUILD_VERSION } from "./version.js";

export { Channel } from "./channel_object.js";

export interface Env {
  CHANNEL: DurableObjectNamespace;
  /** Only for local tests. See worker/src/auth.ts. */
  COOR_DEV_AUTH?: string;
  /** The time of the install, set by `coor install` (docs/install.md). It is not a secret. */
  COOR_DEPLOYED_AT?: string;
}

const CHANNEL_PREFIX = "/v1/channels/";
/** The address of the object. Only the path has a meaning. */
const OBJECT_ORIGIN = "https://channel.internal";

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

/** Read the JSON text of a request: the content type, the size limit and strict UTF-8. */
async function readJsonText(request: Request, bodyOptional = false): Promise<Result<string>> {
  const type = request.headers.get("Content-Type");
  if (!(bodyOptional && type === null) && !/^application\/json\s*(;|$)/i.test(type ?? "")) {
    return refuse(400, "bad_request", "Content-Type must be application/json");
  }
  const bytes = await readBounded(request, MAX_REQUEST_BYTES);
  if (!bytes.ok) return bytes;
  const text = decodeUtf8(bytes.value);
  if (text === null) return refuse(400, "bad_request", "the request body is not valid UTF-8");
  return { ok: true, value: text };
}

/** Send a validated command to the channel object. The object never gets the client request or its headers. */
function command(stub: DurableObjectStub, path: string, value: unknown): Promise<Response> {
  return stub.fetch(`${OBJECT_ORIGIN}${path}`, {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify(value),
  });
}

async function send(request: Request, stub: DurableObjectStub, channel: string, agent: string): Promise<Response> {
  const text = await readJsonText(request);
  if (!text.ok) return refusalResponse(text.refusal);
  const input = parseSendBody(text.value);
  if (!input.ok) return refusalResponse(input.refusal);
  return command(stub, "/send", { channel, from: agent, to: input.value.to, body: input.value.body, nonce: input.value.nonce });
}

/** The lease and heartbeat routes of docs/protocol.md (sections 7 and 8). `rest` are the path parts after the channel. */
async function leases(request: Request, url: URL, stub: DurableObjectStub, channel: string, agent: string, rest: string[]): Promise<Response> {
  const method = request.method;
  const wrongMethod = errorResponse(405, "method_not_allowed", "this route does not take this method");
  if (url.search !== "") return errorResponse(400, "bad_request", "this route takes no query parameter");
  if (rest[0] === "heartbeat") {
    if (method !== "POST") return wrongMethod;
    const text = await readJsonText(request, true);
    if (!text.ok) return refusalResponse(text.refusal);
    const body = parseHeartbeatBody(text.value);
    if (!body.ok) return refusalResponse(body.refusal);
    return command(stub, "/lease/heartbeat", { channel, agent });
  }
  if (rest.length === 1) {
    if (method === "GET") return command(stub, "/lease/list", { channel, agent });
    if (method !== "POST") return wrongMethod;
    const text = await readJsonText(request);
    if (!text.ok) return refusalResponse(text.refusal);
    const input = parseTakeBody(text.value);
    if (!input.ok) return refusalResponse(input.refusal);
    return command(stub, "/lease/take", { channel, agent, ...input.value });
  }
  const key = parseKeyPath(rest.slice(1));
  if (!key.ok) return refusalResponse(key.refusal);
  if (method !== "DELETE") return wrongMethod;
  return command(stub, "/lease/release", { channel, agent, key: key.value });
}

/** The dispatcher route of docs/protocol.md (section 13). The candidate list is data from the client: the broker holds no GitHub token. */
async function next(request: Request, url: URL, stub: DurableObjectStub, channel: string, agent: string): Promise<Response> {
  if (url.search !== "") return errorResponse(400, "bad_request", "this route takes no query parameter");
  if (request.method !== "POST") return errorResponse(405, "method_not_allowed", "this route does not take this method");
  const text = await readJsonText(request);
  if (!text.ok) return refusalResponse(text.refusal);
  const input = parseNextBody(text.value);
  if (!input.ok) return refusalResponse(input.refusal);
  return command(stub, "/lease/next", { channel, agent, next: input.value });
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
  const caller = authenticate(request, env.COOR_DEV_AUTH, url.hostname);
  if (!caller.ok) return refusalResponse(caller.refusal);
  const resource = parts[2] ?? "";
  const stub = env.CHANNEL.get(env.CHANNEL.idFromName(channel.key));
  const agent = caller.value.agent;
  if (resource === "leases" || (resource === "heartbeat" && parts.length === 3)) {
    return leases(request, url, stub, channel.display, agent, parts.slice(2));
  }
  if (resource === "next" && parts.length === 3) return next(request, url, stub, channel.display, agent);
  if (parts.length !== 3 || (resource !== "messages" && resource !== "stream")) {
    return errorResponse(404, "not_found", "unknown route");
  }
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
      // The log line has the error name only: an error message could hold
      // request data.
      console.error("coor: request failed:", error instanceof Error ? error.name : "unknown error");
      return errorResponse(500, "internal", "the broker could not complete the request");
    }
  },
} satisfies ExportedHandler<Env>;
