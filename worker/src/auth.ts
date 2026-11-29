// Caller identity at the edge: reads the Bearer token of docs/protocol.md (section 1); HTTP Bearer scheme per RFC 6750. The signed token is NeoTech/agent-swarm#6.

import { BROKER_AGENT, type Result, refuse } from "./protocol.js";
import { isAgentId } from "./validate.js";

/** The value of the variable COOR_DEV_AUTH that permits the local test identity. */
export const DEV_AUTH_MODE = "insecure-local";
const DEV_PREFIX = "dev:";
/** The only request hosts that can use the local test identity. `URL.hostname` gives an IPv6 address in brackets. */
const LOCAL_HOSTS = new Set(["localhost", "127.0.0.1", "[::1]"]);

export interface Caller {
  agent: string;
}

/**
 * Find the caller of a request. Until NeoTech/agent-swarm#6 adds the signed
 * token, the broker refuses each caller. The one exception is the local test
 * mode: with COOR_DEV_AUTH = "insecure-local" the token `dev:<agent id>` names
 * the agent. This mode has no secret and must not be set on a deployed broker.
 * If it is set there, it has no effect: the broker accepts the test identity
 * only when `hostname` (the host of the request URL) is a loopback name. A
 * deployed broker never gets a request for such a host.
 * The token text never goes into an answer or a log line.
 */
export function authenticate(request: Request, devAuth: string | undefined, hostname: string): Result<Caller> {
  const header = request.headers.get("Authorization");
  if (header === null || !header.startsWith("Bearer ")) {
    return refuse(401, "unauthorized", "the request has no Bearer token");
  }
  if (devAuth !== DEV_AUTH_MODE || !LOCAL_HOSTS.has(hostname)) {
    return refuse(401, "unauthorized", "this broker accepts no token yet (NeoTech/agent-swarm#6)");
  }
  const token = header.slice("Bearer ".length);
  if (!token.startsWith(DEV_PREFIX)) {
    return refuse(401, "unauthorized", "bad token");
  }
  const agent = token.slice(DEV_PREFIX.length);
  // The agent id of the broker is reserved: no caller can send as the broker.
  if (!isAgentId(agent) || agent === BROKER_AGENT) {
    return refuse(401, "unauthorized", "bad token");
  }
  return { ok: true, value: { agent } };
}
