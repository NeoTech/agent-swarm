// The Durable Object class of a channel: it makes the storage of a channel only for a caller with a verified sign-in; Cloudflare Durable Objects docs (an object with empty storage ceases to exist when it shuts down).

import { serveDirectory } from "./channel_directory.js";
import { Channel as Room } from "./channel_object.js";
import { AUTH_HEADER } from "./forward.js";
import { CHANNEL_METRIC, serveHttpMetrics } from "./http_metrics.js";
import type { Env } from "./index.js";
import { Metrics } from "./metrics.js";
import { errorResponse } from "./protocol.js";
import { failedRequest } from "./stored_text.js";
import { SEEN_PATH } from "./token_leaks.js";
import { decodeCredential } from "./token_rules.js";

/**
 * True for a request that can make the storage of a new channel. The Worker
 * verified the admin secret, a web console login and the local test identity.
 * Only the channel can verify a token, and a channel with no storage has none.
 * The public health check has no credential and uses one fixed object.
 */
function makesStorage(url: URL, header: string | null): boolean {
  if (header === null) return url.pathname === "/health";
  const kind = decodeCredential(header)?.kind;
  return kind === "secret" || kind === "web" || kind === "dev";
}

/** The answer of a channel with no storage. It is the answer of a channel with no token and with the sign-in off. */
function emptyChannel(url: URL): Response {
  if (url.pathname.startsWith("/login/") && url.pathname !== "/login/config")
    return errorResponse(403, "login_disabled", "GitHub login is off for this channel");
  if (url.pathname === SEEN_PATH) return Response.json({ revoked: [] });
  return errorResponse(401, "unauthorized", "bad token");
}

export class Channel implements DurableObject {
  private room: Room | undefined;
  private metrics: Metrics | undefined;

  constructor(
    private readonly state: DurableObjectState,
    private readonly env: Env,
  ) {}

  /** The channel with its tables. The first call makes the tables that are absent. */
  private open(): Room {
    this.room ??= new Room(this.state, this.env);
    return this.room;
  }

  /** True if the channel has its tables. The read stores nothing. */
  private stored(): boolean {
    if (this.room !== undefined) return true;
    const table = "SELECT name FROM sqlite_master WHERE type = 'table' AND name = 'tokens'";
    return this.state.storage.sql.exec(table).toArray().length > 0;
  }

  async fetch(request: Request): Promise<Response> {
    const url = new URL(request.url);
    try {
      const directory = await serveDirectory(request, this.state.storage.sql);
      if (directory !== null) return directory;
      if (url.pathname.startsWith("/metrics/")) {
        // The metrics object of the broker has only the metric tables. A channel counts only with its own storage.
        if (url.search === CHANNEL_METRIC && !this.stored()) return new Response(null, { status: 204 });
        this.metrics ??= new Metrics(this.state.storage);
        const telemetry = await serveHttpMetrics(request, this.metrics);
        if (telemetry !== null) return telemetry;
      }
      if (!this.stored() && !makesStorage(url, request.headers.get(AUTH_HEADER))) return emptyChannel(url);
    } catch (error) {
      return failedRequest(error);
    }
    return this.open().fetch(request);
  }

  webSocketMessage(ws: WebSocket, frame: string | ArrayBuffer): Promise<void> {
    return this.open().webSocketMessage(ws, frame);
  }

  webSocketClose(ws: WebSocket, code: number): void {
    this.open().webSocketClose(ws, code);
  }

  webSocketError(ws: WebSocket, error: unknown): void {
    this.open().webSocketError(ws, error);
  }

  alarm(): Promise<void> {
    return this.open().alarm();
  }
}
