// coor broker Worker entry: routes /v1/channels/<owner>/<repo>/... to one Durable Object for each channel; Cloudflare Workers and Durable Objects docs, NeoTech/agent-swarm#11 (Research 2/7).

import { parseChannel } from "./channel.js";
import { PROTOCOL_VERSION, errorResponse } from "./protocol.js";

export { Channel } from "./channel_object.js";

export interface Env {
  CHANNEL: DurableObjectNamespace;
}

const CHANNEL_PREFIX = "/v1/channels/";

export default {
  async fetch(request: Request, env: Env): Promise<Response> {
    const url = new URL(request.url);
    if (url.pathname === "/health") {
      return Response.json({ ok: true, service: "coor", protocol: PROTOCOL_VERSION });
    }
    if (!url.pathname.startsWith(CHANNEL_PREFIX)) {
      return errorResponse(404, "not_found", "unknown route");
    }
    const rest = url.pathname.slice(CHANNEL_PREFIX.length).split("/");
    const owner = rest[0] ?? "";
    const repo = rest[1] ?? "";
    const channel = parseChannel(owner, repo);
    if (!channel.ok) {
      return errorResponse(400, "bad_channel", channel.error);
    }
    const id = env.CHANNEL.idFromName(channel.key);
    try {
      return await env.CHANNEL.get(id).fetch(request);
    } catch (err) {
      // A thrown Durable Object error must keep the error format of
      // docs/protocol.md ("Errors"). The log line has the error name only:
      // an error message could hold request data.
      console.error(`channel object failed: ${err instanceof Error ? err.name : "unknown error"}`);
      return errorResponse(500, "internal", "the broker could not complete the request");
    }
  },
} satisfies ExportedHandler<Env>;
