// coor broker Worker entry: validates each request at the edge, then routes /v1/channels/<owner>/<repo>/... to one Durable Object for each channel; Cloudflare Workers and Durable Objects docs, NeoTech/agent-swarm#11 (Research 2/7).
import { profileRoute } from "./profile_routes.js";
import { statusRoute } from "./status_routes.js";
import { hostRoute } from "./host_routes.js";
import { modelRoute } from "./model_routes.js";
import { auditQueryText, parseAuditQuery } from "./audit.js";
import { PIN_HEADER, pinnedVersion, userAgentVersion } from "./client_versions.js";
import { CLIENT_KIND_HEADER, DENY_POLICY_HEADER, clientKind, clientKindHeader, denyPolicy } from "./client_kind.js";
import { aliasRoute } from "./alias_routes.js";
import { notesRoute } from "./notes_routes.js";
import { processRoute } from "./process_routes.js";
import { type AuthEnv, containsAdminSecret, readCredential } from "./auth.js";
import { readJsonText } from "./body.js";
import { bridgeRoute } from "./bridge_desk.js";
import { httpMetricsStub, metricsAlias, recordHttp } from "./http_metrics.js";
import { operationsRoute } from "./operations.js";
import { health, publicHealth } from "./health.js";
import { rememberChannel, webChannels } from "./channel_directory.js";
import { parseChannel } from "./channel.js";
import { OBJECT_ORIGIN, authHeader, command } from "./forward.js";
import { parseHeartbeatBody, parseKeyPath, parseReleaseQuery, parseTakeBody } from "./lease_rules.js";
import { releaseCommand, takeCommand } from "./lease_start_route.js";
import { type LoginEnv } from "./github_login.js";
import { accessRoute, consoleAllowRoute, loginRoute } from "./login_routes.js";
import { buildRoute } from "./build_routes.js";
import { parseNextBody } from "./next_rules.js";
import { MAX_REQUEST_BYTES, PROTOCOL_VERSION, errorResponse, refusalResponse } from "./protocol.js";
import { type Credential, holdsToken } from "./token_rules.js";
import { checkBodyLeaks, checkLeaks } from "./token_leaks.js";
import { runnersRoute } from "./runner_routes.js";
import { tokenRoutes } from "./token_routes.js";
import { parseReplayQuery, parseSendBody } from "./validate.js";
import { containsWebSecret, webCredential, webPage, type WebConsoleEnv } from "./web_console.js";
import { consoleRenewRoute, consoleRoute } from "./console_routes.js";
import { githubMeta, type GithubMetaEnv } from "./github_meta.js";
import { churnRoute } from "./churn_routes.js";
import { workflowRoute } from "./workflow_routes.js";

export { Channel } from "./channel_object.js";

/** COOR_DEV_AUTH and COOR_ADMIN_SECRET are in worker/src/auth.ts. */
export interface Env extends AuthEnv, LoginEnv, WebConsoleEnv, GithubMetaEnv {
  CHANNEL: DurableObjectNamespace;
  /** The time of the install, set by `coor install` (docs/install.md). It is not a secret. */
  COOR_DEPLOYED_AT?: string;
  COOR_LATEST_RELEASE?: string;
  /** The repository of the release lookup, `<owner>/<repo>` or `off` (issue #159). */
  COOR_RELEASE_REPO?: string;
}

const CHANNEL_PREFIX = "/v1/channels/";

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
  env: Env,
): Promise<Response> {
  const text = await readJsonText(request, MAX_REQUEST_BYTES);
  if (!text.ok) return refusalResponse(text.refusal);
  const input = parseSendBody(text.value);
  if (!input.ok) return refusalResponse(input.refusal);
  // Check each field before storage, including command names and arguments.
  const texts = [
    input.value.to,
    input.value.body,
    input.value.nonce,
    ...(input.value.command ? [input.value.command.cmd, ...input.value.command.args] : []),
  ];
  if (
    containsWebSecret(request, env, ...texts) ||
    holdsToken(...texts) ||
    containsAdminSecret(env.COOR_ADMIN_SECRET, ...texts) ||
    (env.COOR_GITHUB_CLIENT_SECRET && texts.some((text) => text.includes(env.COOR_GITHUB_CLIENT_SECRET ?? "")))
  )
    return tokenInText();
  return command(stub, "/send", credential, { channel, ...input.value });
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
  adminSecret: string | undefined,
): Promise<Response> {
  const method = request.method;
  const wrongMethod = errorResponse(405, "method_not_allowed", "this route does not take this method");
  // Only the release has a query: the reason and the id of the lease.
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
    const texts = [input.value.key, ...input.value.modules, input.value.branch]; // all go into the `lease` message that each reader gets
    if (holdsToken(...texts) || containsAdminSecret(adminSecret, ...texts)) return tokenInText();
    return takeCommand(stub, credential, { channel, ...input.value });
  }
  const key = parseKeyPath(rest.slice(1));
  if (!key.ok) return refusalResponse(key.refusal);
  if (method !== "DELETE") return wrongMethod;
  const query = parseReleaseQuery(url.searchParams);
  if (!query.ok) return refusalResponse(query.refusal);
  const { reason, leaseId } = query.value;
  if (holdsToken(key.value) || containsAdminSecret(adminSecret, key.value, reason, leaseId)) return tokenInText();
  return releaseCommand(stub, credential, { channel, key: key.value, reason }, leaseId);
}

/** The dispatcher route of docs/protocol.md (section 14). The candidate list is data from the client; the channel object takes the holder from the credential. */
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
  return command(stub, "/lease/next", credential, { channel, next: input.value });
}

async function route(request: Request, env: Env, ctx?: ExecutionContext): Promise<Response> {
  const url = new URL(request.url);
  if (url.pathname === "/console") return webPage(request, env);
  if (url.pathname === "/console/channels") return webChannels(request, env);
  if (url.pathname.startsWith("/console/github/")) return githubMeta(request, env);
  if (url.pathname === "/metrics") {
    const alias = metricsAlias(request);
    return alias === null
      ? errorResponse(400, "bad_request", "metrics needs one channel parameter")
      : route(alias, env, ctx);
  }
  if (url.pathname === "/health") return publicHealth(request, url, env, ctx);
  if (!url.pathname.startsWith(CHANNEL_PREFIX)) {
    return errorResponse(404, "not_found", "unknown route");
  }
  const protocol = request.headers.get("Coor-Protocol");
  if (protocol !== null && protocol !== String(PROTOCOL_VERSION)) {
    return errorResponse(400, "unsupported_protocol", "the broker does not support the requested protocol");
  }
  const parts = url.pathname.slice(CHANNEL_PREFIX.length).split("/");
  const channel = parseChannel(parts[0] ?? "", parts[1] ?? "");
  if (!channel.ok) {
    return errorResponse(400, "bad_channel", channel.error);
  }
  // The channel name is in each stored message.
  if (holdsToken(channel.display) || containsAdminSecret(env.COOR_ADMIN_SECRET, channel.display, channel.key))
    return errorResponse(400, "bad_channel", "the channel name holds a token");
  const resource = parts[2] ?? "";
  const stub = env.CHANNEL.get(env.CHANNEL.idFromName(channel.key));
  // Before each route and its refusals: a live token in the body or the URL is revoked at once (#154).
  await checkLeaks(request, url, stub, channel.key, resource);
  if (resource === "login" && parts.length === 3) return loginRoute(request, url, env, stub, channel.key);
  const loginConfig = resource === "login" && parts.length === 4 && parts[3] === "config";
  const consoleAllow = resource === "login" && parts.length === 4 && parts[3] === "console";
  const accessRequests = resource === "login" && parts.length === 4 && parts[3] === "access";
  const basic =
    /^Basic /i.test(request.headers.get("Authorization") ?? "") &&
    Boolean(env.COOR_WEB_CONSOLE_AUTH || env.COOR_WEB_CONSOLE_VIEW);
  const web = basic ? await webCredential(request, env) : null;
  if (web instanceof Response) return web;
  if (
    basic &&
    !(
      (parts.length === 3 &&
        ((resource === "console" && request.method === "GET") ||
          (resource === "messages" && request.method === "POST"))) ||
      // Issue #332: a person clears one item of the Churning box.
      (parts.length === 4 && resource === "churn" && parts[3] === "clear" && request.method === "POST")
    )
  )
    return errorResponse(403, "forbidden", "web console scope refuses this request");
  const caller =
    web === null
      ? await readCredential(
          request,
          env,
          url.hostname,
          resource === "tokens" ||
            resource === "aliases" ||
            resource === "profiles" ||
            resource === "notes" ||
            resource === "process" ||
            resource === "runners" ||
            loginConfig ||
            consoleAllow ||
            accessRequests,
        )
      : { ok: true as const, value: web };
  if (!caller.ok) return refusalResponse(caller.refusal);
  const credential = { ...caller.value, client_version: userAgentVersion(request.headers.get("User-Agent")) };
  if (credential.kind === "web" && !credential.writable && request.method === "POST")
    return errorResponse(403, "forbidden", "read-only web console cannot send");
  if ((resource === "profiles" || resource === "profile") && parts.length === 3)
    return profileRoute(request, stub, credential, env, resource === "profile");
  if (resource === "status" && parts.length === 3) return statusRoute(request, url, stub, credential, env);
  // Issue #364: the host snapshot of the caller, and the snapshots of the channel.
  if (resource === "host" && parts.length === 3) return hostRoute(request, url, stub, credential);
  if (resource === "model" && parts.length === 3) return modelRoute(request, url, stub, credential);
  if ((resource === "console" || resource === "inbox") && parts.length === 3)
    return consoleRoute(request, url, stub, credential, resource, env, ctx);
  if (resource === "console" && parts.length === 4 && parts[3] === "renew")
    return consoleRenewRoute(request, url, stub, credential);
  const checkBody = (text: string): Promise<void> => checkBodyLeaks(request, stub, channel.key, resource, text);
  if ((resource === "backup" || resource === "recovery") && parts.length === 4)
    return operationsRoute(
      request,
      url,
      stub,
      channel.display,
      credential,
      env.COOR_ADMIN_SECRET,
      parts.slice(2),
      checkBody,
    );
  if (resource === "runners" && parts.length === 3)
    return runnersRoute(request, url, stub, channel.display, credential, env, checkBody);
  if (loginConfig) {
    if (request.method !== "PUT" && request.method !== "GET")
      return errorResponse(405, "method_not_allowed", "the login config route takes GET and PUT");
    if (url.search !== "") return errorResponse(400, "bad_request", "the login config route takes no query");
    if (request.method === "GET")
      return stub.fetch(`${OBJECT_ORIGIN}/login/config`, { headers: authHeader(credential) });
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
  if (consoleAllow) return consoleAllowRoute(request, url, stub, credential);
  if (accessRequests) return accessRoute(request, url, stub, credential, channel.key);
  if (resource === "aliases" && parts.length === 3) return aliasRoute(request, stub, credential, env);
  if (resource === "notes" && parts.length === 3) return notesRoute(request, stub, credential, env);
  if (resource === "process" && (parts.length === 3 || (parts.length === 4 && parts[3] === "read")))
    return processRoute(request, stub, credential, env, parts.length === 4, channel.display);
  if (resource === "health" && parts.length === 3) return health(request, url, env, () => stub, credential);
  if (resource === "metrics" && parts.length === 3) {
    if (request.method !== "GET") return errorResponse(405, "method_not_allowed", "metrics needs GET");
    if (url.search !== "") return errorResponse(400, "bad_request", "metrics takes no query parameter");
    const answer = await stub.fetch(`${OBJECT_ORIGIN}/metrics`, { headers: authHeader(credential) });
    if (answer.status !== 200) return answer;
    const local: unknown = await answer.json();
    const global = await httpMetricsStub(env).fetch(`${OBJECT_ORIGIN}/metrics/http`);
    if (!global.ok) throw new Error("HTTP metrics read failed");
    return Response.json(
      { ...(local as Record<string, unknown>), http: await global.json() },
      { headers: { "Cache-Control": "no-store" } },
    );
  }
  if (resource === "identity" && parts.length === 4 && parts[3] === "revoke") {
    // The caller ends its own token (#254). The body is empty or the empty JSON object.
    if (request.method !== "POST") return errorResponse(405, "method_not_allowed", "this route needs POST");
    if (url.search !== "") return errorResponse(400, "bad_request", "the identity revoke route takes no query");
    const text = await readJsonText(request, 1024, true);
    if (!text.ok) return refusalResponse(text.refusal);
    if (!["", "{}"].includes(text.value.trim()))
      return errorResponse(400, "bad_request", "the identity revoke route takes no field");
    return command(stub, "/identity/revoke", credential, { channel: channel.key });
  }
  if (resource === "preflight" && parts.length === 3) {
    // The last `coor preflight` result of the caller (#265). The channel object adds the pause and hold checks.
    if (request.method !== "POST") return errorResponse(405, "method_not_allowed", "preflight needs POST");
    if (url.search !== "") return errorResponse(400, "bad_request", "the preflight route takes no query");
    // Issue #355: the report can hold a model record, so the limit is 2 KiB.
    const text = await readJsonText(request, 2048);
    if (!text.ok) return refusalResponse(text.refusal);
    let value: unknown;
    try {
      value = JSON.parse(text.value);
    } catch {
      return errorResponse(400, "bad_request", "the request body must be JSON");
    }
    return command(stub, "/preflight", credential, value);
  }
  if ((resource === "identity" || resource === "presence" || resource === "audit") && parts.length === 3) {
    if (request.method !== "GET")
      return errorResponse(405, "method_not_allowed", "this route does not take this method");
    let query = "";
    if (resource === "audit") {
      // The audit history takes the filters since, agent, op and limit (NeoTech/agent-swarm#155, NeoTech/agent-swarm#164).
      const filter = parseAuditQuery(url.searchParams, Date.now());
      if (!filter.ok) return refusalResponse(filter.refusal);
      query = auditQueryText(filter.value);
    } else if (url.search !== "")
      return errorResponse(400, "bad_request", `the ${resource} route takes no query parameter`);
    return stub.fetch(`${OBJECT_ORIGIN}/${resource}${query}`, { headers: authHeader(credential) });
  }
  if (resource === "queue" && parts.length === 3)
    return workflowRoute(request, stub, channel.display, credential, env.COOR_ADMIN_SECRET);
  if (resource === "tokens") {
    return tokenRoutes(request, url, stub, channel.key, credential, parts.slice(2), env.COOR_ADMIN_SECRET);
  }
  if (resource === "leases" || (resource === "heartbeat" && parts.length === 3)) {
    return leases(request, url, stub, channel.display, credential, parts.slice(2), env.COOR_ADMIN_SECRET);
  }
  if (resource === "churn") return churnRoute(request, url, stub, credential, parts.slice(3));
  if (resource === "build" && parts.length === 3) return buildRoute(request, url, stub, channel.display, credential);
  if (resource === "next" && parts.length === 3) return next(request, url, stub, channel.display, credential);
  if (resource === "bridge" && parts.length === 4 && parts[3] === "leases")
    return bridgeRoute(request, url, stub, channel.display, credential, env.COOR_ADMIN_SECRET);
  if (parts.length !== 3 || (resource !== "messages" && resource !== "stream")) {
    return errorResponse(404, "not_found", "unknown route");
  }
  if (resource === "messages" && request.method === "POST") {
    return send(request, stub, channel.display, credential, env);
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
  // Issue #463: the client kind is checked at the edge; only its canonical form goes to the object.
  const client = clientKind(request.headers.get(CLIENT_KIND_HEADER));
  const pin = pinnedVersion(request.headers.get(PIN_HEADER));
  const deny = denyPolicy(request.headers.get(DENY_POLICY_HEADER));
  return stub.fetch(`${OBJECT_ORIGIN}/stream`, {
    headers: {
      Upgrade: "websocket",
      ...authHeader(credential),
      "X-Coor-Channel": channel.display,
      ...(client === null ? {} : { [CLIENT_KIND_HEADER]: clientKindHeader(client) }),
      ...(pin === null ? {} : { [PIN_HEADER]: pin }),
      ...(deny === null ? {} : { [DENY_POLICY_HEADER]: deny }),
    },
  });
}

export default {
  async fetch(request: Request, env: Env, ctx?: ExecutionContext): Promise<Response> {
    let response: Response;
    try {
      response = await route(request, env, ctx);
    } catch (error) {
      // The log line has the error name only: an error message could hold
      // request data.
      console.error("coor: request failed:", error instanceof Error ? error.name : "unknown error");
      response = errorResponse(500, "internal", "the broker could not complete the request");
    }
    try {
      await rememberChannel(request, response, env);
    } catch {
      console.error("coor: channel directory write failed");
    }
    try {
      await recordHttp(request, response.status, env);
    } catch {
      console.error("coor: HTTP metrics write failed");
    }
    return response;
  },
} satisfies ExportedHandler<Env>;
