// Console HTTP boundary per RFC 9110 and Cloudflare Durable Objects docs; docs/console.md.
import { clientVersion } from "./client_versions.js";
import { readJsonText } from "./body.js";
import { authHeader, OBJECT_ORIGIN } from "./forward.js";
import { errorResponse, refusalResponse } from "./protocol.js";
import { httpMetricsStub } from "./http_metrics.js";
import type { Env } from "./index.js";
import type { Credential } from "./token_rules.js";
import { BUILD_COMMIT, BUILD_VERSION } from "./version.js";
import { ReleaseCache, releaseRepo } from "./latest_release.js";

/** The latest published release, one cache for each isolate (issue #159). */
const releases = new ReleaseCache({
  fetch: (input, init) => fetch(input, init),
  now: () => Date.now(),
  userAgent: `coor-broker/${BUILD_VERSION}`,
  log: (line) => console.error(line),
});

/**
 * The release target of the console version marks: the valid
 * `COOR_LATEST_RELEASE`, else the latest published release, else the bundle
 * version. The lookup never delays the snapshot.
 */
function latestRelease(env: Env, ctx?: ExecutionContext): string {
  const set = clientVersion(env.COOR_LATEST_RELEASE);
  if (set !== null) return set;
  const repo = releaseRepo(env.COOR_RELEASE_REPO);
  if (repo === null) return BUILD_VERSION;
  const { value, refresh } = releases.read(repo);
  if (refresh !== null) ctx?.waitUntil(refresh);
  return value ?? BUILD_VERSION;
}

export async function consoleRoute(
  request: Request,
  url: URL,
  stub: DurableObjectStub,
  credential: Credential,
  resource: string,
  env: Env,
  ctx?: ExecutionContext,
): Promise<Response> {
  if (request.method !== "GET" && !(resource === "inbox" && request.method === "POST"))
    return errorResponse(405, "method_not_allowed", "this route needs GET or inbox POST");
  let body: string | undefined;
  if (request.method === "POST") {
    if (url.search !== "") return errorResponse(400, "bad_request", "inbox acknowledgment takes no query");
    const text = await readJsonText(request, 1024);
    if (!text.ok) return refusalResponse(text.refusal);
    try {
      JSON.parse(text.value);
    } catch {
      return errorResponse(400, "bad_request", "the request body must be JSON");
    }
    body = text.value;
  }
  const answer = await stub.fetch(`${OBJECT_ORIGIN}/${resource}${url.search}`, {
    method: request.method,
    headers: authHeader(credential),
    ...(body === undefined ? {} : { body }),
  });
  if (!answer.ok || resource !== "console") return answer;
  const snapshot: unknown = await answer.json();
  const http = await httpMetricsStub(env).fetch(`${OBJECT_ORIGIN}/metrics/http`);
  if (!http.ok) throw new Error("console HTTP metrics read failed");
  const deployed = env.COOR_DEPLOYED_AT;
  return Response.json(
    {
      ...(snapshot as Record<string, unknown>),
      viewer: credential.kind === "web" ? `web-console-${credential.user}` : "",
      http: await http.json(),
      broker: {
        version: BUILD_VERSION,
        latest_release: latestRelease(env, ctx),
        commit: BUILD_COMMIT,
        deployed_at: deployed !== undefined && /^\d{4}-\d\d-\d\dT\d\d:\d\d:\d\dZ$/.test(deployed) ? deployed : null,
      },
    },
    { headers: { "Cache-Control": "no-store" } },
  );
}
