// HTTP metric projection from RFC 9110 status classes; fixed labels prevent secret storage and unbounded dimensions.
import { parseChannel } from "./channel.js";
import type { Metrics } from "./metrics.js";
import { errorResponse } from "./protocol.js";
import { TOKEN_RE } from "./token_rules.js";
import { OBJECT_ORIGIN } from "./forward.js";
import type { Env } from "./index.js";

const ROUTES = new Set([
  "console",
  "inbox",
  "health",
  "metrics",
  "messages",
  "stream",
  "identity",
  "presence",
  "audit",
  "tokens",
  "leases",
  "heartbeat",
  "host",
  "next",
  "build",
  "login",
  "github",
]);
const METRICS_OBJECT = "\u0000coor-http-metrics";
export function httpMetricsStub(env: Env): DurableObjectStub {
  return env.CHANNEL.get(env.CHANNEL.idFromName(METRICS_OBJECT));
}

export function httpObservation(request: Request, status: number): { route: string; status: number; send: boolean } {
  const url = new URL(request.url);
  const parts = url.pathname.split("/");
  const channelRoute = parts[1] === "v1" && parts[2] === "channels";
  const resource = channelRoute
    ? parts[5]
    : url.pathname === "/health"
      ? "health"
      : url.pathname === "/metrics"
        ? "metrics"
        : "unknown";
  const route = resource !== undefined && ROUTES.has(resource) ? resource : "unknown";
  return { route, status, send: channelRoute && resource === "messages" && request.method === "POST" };
}

export async function recordHttp(request: Request, status: number, env: Env): Promise<void> {
  const normalized = metricsAlias(request) ?? request;
  const parts = new URL(normalized.url).pathname.split("/");
  const parsed = parseChannel(parts[3] ?? "", parts[4] ?? "");
  const header = request.headers.get("Authorization") ?? "";
  const tokenForm = header.startsWith("Bearer ") && TOKEN_RE.test(header.slice(7));
  const devForm =
    env.COOR_DEV_AUTH === "insecure-local" && env.COOR_ADMIN_SECRET === undefined && header.startsWith("Bearer dev:");
  // An anonymous request must not create a new channel object for metrics.
  const channel =
    (tokenForm || devForm) && status !== 401 && parts[1] === "v1" && parts[2] === "channels" && parsed.ok
      ? parsed.key
      : null;
  const stub = channel === null ? httpMetricsStub(env) : env.CHANNEL.get(env.CHANNEL.idFromName(channel));
  const result = await stub.fetch(`${OBJECT_ORIGIN}/metrics/observe`, {
    method: "POST",
    body: JSON.stringify(httpObservation(normalized, status)),
  });
  if (!result.ok) throw new Error("HTTP metrics write failed");
}

/** The short route selects a channel explicitly; tokens remain in the Authorization header. */
export function metricsAlias(request: Request): Request | null {
  const url = new URL(request.url);
  if (url.pathname !== "/metrics") return null;
  const parts = (url.searchParams.get("channel") ?? "").split("/");
  const channel = parseChannel(parts[0] ?? "", parts[1] ?? "");
  if (
    !channel.ok ||
    parts.length !== 2 ||
    [...url.searchParams.keys()].some((key) => key !== "channel") ||
    url.searchParams.getAll("channel").length !== 1
  )
    return null;
  url.pathname = `/v1/channels/${channel.key}/metrics`;
  url.search = "";
  return new Request(url, request);
}

/** These paths are internal. The public router never forwards a client to them. */
export async function serveHttpMetrics(request: Request, metrics: Metrics): Promise<Response | null> {
  const path = new URL(request.url).pathname;
  if (path === "/metrics/http" && request.method === "GET") return Response.json(metrics.snapshot(Date.now()));
  if (path !== "/metrics/observe" || request.method !== "POST") return null;
  const input: unknown = await request.json();
  if (
    typeof input !== "object" ||
    input === null ||
    !("route" in input) ||
    !("status" in input) ||
    !("send" in input) ||
    typeof input.route !== "string" ||
    (!ROUTES.has(input.route) && input.route !== "unknown") ||
    typeof input.status !== "number" ||
    !Number.isInteger(input.status) ||
    input.status < 100 ||
    input.status > 599 ||
    typeof input.send !== "boolean"
  )
    return errorResponse(400, "bad_request", "invalid HTTP metric");
  const now = Date.now();
  // One observation has one transaction, including its refusal counter.
  metrics.http(input.route, input.status, input.send, now);
  return new Response(null, { status: 204 });
}
