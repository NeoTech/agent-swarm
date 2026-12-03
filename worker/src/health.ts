// Broker readiness for NeoTech/agent-swarm#20 using the Cloudflare Durable Objects namespace and stub fetch APIs.

import { OBJECT_ORIGIN, authHeader } from "./forward.js";
import { readBounded } from "./body.js";
import { BROKER_FEATURES } from "./features.js";
import type { Env } from "./index.js";
import { PROTOCOL_VERSION, errorResponse } from "./protocol.js";
import type { Credential } from "./token_rules.js";
import { BUILD_COMMIT, BUILD_VERSION } from "./version.js";

// Channel keys always include a slash. Public health cannot select a private object.
const PUBLIC_HEALTH_OBJECT = "_probe";
const UTC_SECONDS = /^\d{4}-\d{2}-\d{2}T\d{2}:\d{2}:\d{2}Z$/;

function unavailable(): Response {
  const response = errorResponse(503, "unavailable", "the broker could not read the channel");
  response.headers.set("Cache-Control", "no-store");
  return response;
}

/** Internal probe details only. Remove credentials before limiting or logging the text. */
function diagnostic(text: string, env: Env): string {
  const secrets = [env.COOR_ADMIN_SECRET, env.COOR_GITHUB_CLIENT_SECRET];
  for (const secret of secrets) {
    if (secret) text = text.replaceAll(secret, "[redacted]");
  }
  return text
    .replace(/-----BEGIN [A-Z ]+-----[\s\S]*?(?:-----END [A-Z ]+-----|$)/g, "[redacted]")
    .replace(/coor1\.[A-Za-z0-9_.-]+/g, "[redacted]")
    .replace(/(?:gh[opusr]_|github_pat_)[A-Za-z0-9_]+/g, "[redacted]")
    .replace(/[A-Za-z0-9_+/=-]{32,}/g, "[redacted]")
    .replace(/\p{Cc}/gu, " ")
    .slice(0, 1024);
}

const PROBE_TTL_MS = 20_000;
const IP_LIMIT = 30;
const MAX_IPS = 4096;
const attempts = new Map<string, number>();
let windowEnd = 0;

type ProbeResult = { status: number; body: string };
let cached: { result: ProbeResult; expiresAt: number } | undefined;
let pending: Promise<ProbeResult> | undefined;

function validateHealth(request: Request, url: URL): Response | undefined {
  if (request.method !== "GET") return errorResponse(405, "method_not_allowed", "this route needs GET");
  if (url.search !== "") return errorResponse(400, "bad_request", "this route takes no query parameter");
}

function limitPublicHealth(request: Request, now: number): Response | undefined {
  if (now >= windowEnd) {
    attempts.clear();
    windowEnd = now + PROBE_TTL_MS;
  }
  const header = request.headers.get("CF-Connecting-IP") ?? "";
  const ip = /^[0-9a-f:.]{1,45}$/i.test(header) ? header : "";
  const count = attempts.get(ip);
  if (count === IP_LIMIT || (count === undefined && attempts.size >= MAX_IPS)) {
    const response = errorResponse(429, "rate_limited", "too many public health requests");
    response.headers.set("Retry-After", String(Math.ceil((windowEnd - now) / 1000)));
    response.headers.set("Cache-Control", "no-store");
    return response;
  }
  attempts.set(ip, (count ?? 0) + 1);
}

async function refreshPublicHealth(env: Env): Promise<ProbeResult> {
  try {
    const response = await probe(env, () => env.CHANNEL.get(env.CHANNEL.idFromName(PUBLIC_HEALTH_OBJECT)));
    // Share only data between requests, as required by the Workers I/O model.
    const result = { status: response.status, body: await response.text() };
    cached = { result, expiresAt: Date.now() + PROBE_TTL_MS };
    return result;
  } finally {
    pending = undefined;
  }
}

export async function publicHealth(request: Request, url: URL, env: Env, ctx?: ExecutionContext): Promise<Response> {
  const invalid = validateHealth(request, url);
  if (invalid !== undefined) return invalid;
  const now = Date.now();
  const limited = limitPublicHealth(request, now);
  if (limited !== undefined) return limited;

  let result: ProbeResult;
  if (cached !== undefined && now < cached.expiresAt) {
    result = cached.result;
  } else {
    if (pending === undefined) {
      pending = refreshPublicHealth(env);
      ctx?.waitUntil(pending);
    }
    result = await pending;
  }
  return new Response(result.body, {
    status: result.status,
    headers: { "Content-Type": "application/json", "Cache-Control": "no-store" },
  });
}

export async function health(
  request: Request,
  url: URL,
  env: Env,
  getStub: () => DurableObjectStub,
  credential?: Credential,
): Promise<Response> {
  return validateHealth(request, url) ?? probe(env, getStub, credential);
}

async function probe(env: Env, getStub: () => DurableObjectStub, credential?: Credential): Promise<Response> {
  try {
    const answer = await getStub().fetch(
      `${OBJECT_ORIGIN}/health`,
      credential === undefined ? {} : { headers: authHeader(credential) },
    );
    if (credential !== undefined && (answer.status === 401 || answer.status === 403)) return answer;
    if (answer.status !== 200) {
      // Bound the read as well as the output. A broken object must not fill the log.
      let detail = "error body unavailable";
      try {
        const body = await readBounded(answer, 8192);
        detail = body.ok
          ? diagnostic(new TextDecoder().decode(body.value), env)
          : "error body exceeds limit or is invalid";
      } catch {
        // Keep the HTTP status even when the error body cannot be read.
      }
      console.error("coor: health object returned HTTP", answer.status, detail);
      return unavailable();
    }
    const data: unknown = await answer.json();
    if (
      typeof data !== "object" ||
      data === null ||
      !("last_seq" in data) ||
      !("broker_time" in data) ||
      typeof data.last_seq !== "number" ||
      !Number.isSafeInteger(data.last_seq) ||
      data.last_seq < 0 ||
      typeof data.broker_time !== "string" ||
      !Number.isFinite(Date.parse(data.broker_time))
    ) {
      console.error("coor: health object returned invalid data");
      return unavailable();
    }
    const deployedAt = env.COOR_DEPLOYED_AT;
    return Response.json(
      {
        ok: true,
        service: "coor",
        protocol: PROTOCOL_VERSION,
        features: BROKER_FEATURES,
        version: BUILD_VERSION,
        commit: BUILD_COMMIT,
        deployed_at: typeof deployedAt === "string" && UTC_SECONDS.test(deployedAt) ? deployedAt : null,
        last_seq: data.last_seq,
        broker_time: new Date(data.broker_time).toISOString(),
      },
      { headers: { "Cache-Control": "no-store" } },
    );
  } catch (error) {
    console.error(
      "coor: health object request failed:",
      diagnostic(error instanceof Error ? `${error.name}: ${error.message}` : "unknown error", env),
    );
    return unavailable();
  }
}
