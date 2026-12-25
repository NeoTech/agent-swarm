// HTTP metric projection from RFC 9110 status classes; fixed labels prevent secret storage and unbounded dimensions.
import { parseChannel } from "./channel.js";
import type { Metrics } from "./metrics.js";
import { errorResponse } from "./protocol.js";
import { record } from "./github_login.js";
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
const OBSERVE = `${OBJECT_ORIGIN}/metrics/observe`;
/** The query of an observation for a channel. A channel with no storage does not store it (channel_entry.ts). */
export const CHANNEL_METRIC = "?channel";
/** The answers with no channel go to the metrics object together, one time in this period. */
const FLUSH_MS = 1000;

interface Observation {
  route: string;
  status: number;
  send: boolean;
}
/** The answers of this isolate that are not stored yet. The keys are fixed labels, so the table stays small. */
let waiting = new Map<string, Observation & { count: number }>();
/** The time of the last flush that was planned. */
let planned = 0;

function httpMetricsStub(env: Env): DurableObjectStub {
  return env.CHANNEL.get(env.CHANNEL.idFromName(METRICS_OBJECT));
}

async function observe(stub: DurableObjectStub, url: string, body: object): Promise<void> {
  const result = await stub.fetch(url, { method: "POST", body: JSON.stringify(body) });
  if (!result.ok) throw new Error("HTTP metrics write failed");
}

async function flush(env: Env): Promise<void> {
  const batch = [...waiting.values()];
  waiting = new Map();
  planned = 0;
  await Promise.all(batch.map((item) => observe(httpMetricsStub(env), OBSERVE, item)));
}

async function flushLater(env: Env): Promise<void> {
  await new Promise((resolve) => setTimeout(resolve, FLUSH_MS));
  try {
    await flush(env);
  } catch {
    console.error("coor: HTTP metrics write failed");
  }
}

/** The totals of the metrics object, with each answer that this isolate counted. */
export async function httpTotals(env: Env): Promise<unknown> {
  await flush(env);
  const answer = await httpMetricsStub(env).fetch(`${OBJECT_ORIGIN}/metrics/http`);
  if (!answer.ok) throw new Error("HTTP metrics read failed");
  return answer.json();
}

export function httpObservation(request: Request, status: number): Observation {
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

/**
 * Count one answer. An answer with no channel (each request without a sign-in)
 * is counted in memory and stored with the others of the same second. With no
 * `ctx` nothing can run after the answer, so it is stored at once.
 */
export async function recordHttp(request: Request, status: number, env: Env, ctx?: ExecutionContext): Promise<void> {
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
  const seen = httpObservation(normalized, status);
  if (channel !== null)
    return observe(env.CHANNEL.get(env.CHANNEL.idFromName(channel)), `${OBSERVE}${CHANNEL_METRIC}`, seen);
  const key = `${seen.route} ${seen.status} ${seen.send}`;
  waiting.set(key, { ...seen, count: (waiting.get(key)?.count ?? 0) + 1 });
  if (ctx === undefined) return flush(env);
  const now = Date.now();
  // A planned flush that did not run (its request was cancelled) is planned again.
  if (planned !== 0 && now >= planned && now - planned < 5 * FLUSH_MS) return;
  planned = now;
  ctx.waitUntil(flushLater(env));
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
  // An older Worker sends no count.
  const count = record(input)["count"] ?? 1;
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
    typeof input.send !== "boolean" ||
    !Number.isSafeInteger(count) ||
    Number(count) < 1
  )
    return errorResponse(400, "bad_request", "invalid HTTP metric");
  const now = Date.now();
  // One request has one transaction, including its refusal counter.
  metrics.http(input.route, input.status, input.send, now, Number(count));
  return new Response(null, { status: 204 });
}
