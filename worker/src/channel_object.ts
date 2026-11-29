// coor channel Durable Object skeleton: one object for each channel holds the log and sockets (issue #2); Cloudflare Durable Objects docs.

import { errorResponse } from "./protocol.js";

export class Channel implements DurableObject {
  constructor(
    private readonly state: DurableObjectState,
    private readonly env: unknown,
  ) {}

  async fetch(_request: Request): Promise<Response> {
    // The message log, the WebSocket stream and the leases come with
    // NeoTech/agent-swarm#2 and #7. Until then, refuse visibly.
    return errorResponse(501, "not_implemented", "channel routes come with NeoTech/agent-swarm#2");
  }
}
