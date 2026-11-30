// Broker readiness for NeoTech/agent-swarm#20 using the Cloudflare Durable Objects namespace and stub fetch APIs.

import { OBJECT_ORIGIN, authHeader } from "./forward.js";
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

export function publicHealth(request: Request, url: URL, env: Env): Promise<Response> {
  return health(request, url, env, () => env.CHANNEL.get(env.CHANNEL.idFromName(PUBLIC_HEALTH_OBJECT)));
}

export async function health(
  request: Request,
  url: URL,
  env: Env,
  getStub: () => DurableObjectStub,
  credential?: Credential,
): Promise<Response> {
  if (request.method !== "GET") return errorResponse(405, "method_not_allowed", "this route needs GET");
  if (url.search !== "") return errorResponse(400, "bad_request", "this route takes no query parameter");

  try {
    const answer = await getStub().fetch(
      `${OBJECT_ORIGIN}/health`,
      credential === undefined ? {} : { headers: authHeader(credential) },
    );
    if (credential !== undefined && (answer.status === 401 || answer.status === 403)) return answer;
    if (answer.status !== 200) {
      console.error("coor: health object returned HTTP", answer.status);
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
        version: BUILD_VERSION,
        commit: BUILD_COMMIT,
        deployed_at: typeof deployedAt === "string" && UTC_SECONDS.test(deployedAt) ? deployedAt : null,
        last_seq: data.last_seq,
        broker_time: new Date(data.broker_time).toISOString(),
      },
      { headers: { "Cache-Control": "no-store" } },
    );
  } catch (error) {
    console.error("coor: health object request failed:", error instanceof Error ? error.name : "unknown error");
    return unavailable();
  }
}
