// The host snapshot routes of the channel object for NeoTech/agent-swarm#364 (docs/protocol.md, section 29): report, read and the /metrics host gauges; Cloudflare Durable Objects docs.

import type { ModelTally } from "./agent_model.js";
import type { ConsoleDesk } from "./console_desk.js";
import { parseSnapshot } from "./host_snapshot.js";
import type { Metrics } from "./metrics.js";
import { presence } from "./presence.js";
import { errorResponse, refusalResponse } from "./protocol.js";
import type { Caller } from "./token_rules.js";
import { isAgentId } from "./validate.js";
import type { WorkflowDesk } from "./workflow_desk.js";

const NO_STORE = { "Cache-Control": "no-store" };

/** `POST /host` and `GET /host/read`. Null for each other route, so the object goes on. */
export function serveHost(
  url: URL,
  method: string,
  command: unknown,
  caller: Caller,
  now: number,
  desk: ConsoleDesk,
): Response | null {
  if (url.pathname === "/host" && method === "POST") {
    // The edge checked the snapshot; the object checks it again. Only an agent has a host (not the admin secret).
    if (!isAgentId(caller.agent))
      return errorResponse(403, "forbidden", "only an agent token can report a host snapshot");
    const snapshot = parseSnapshot(command);
    if (!snapshot.ok) return refusalResponse(snapshot.refusal);
    const view = desk.hosts.store(caller.agent, snapshot.value, now);
    desk.seen(caller.agent, caller.role, now);
    return Response.json({ snapshot: view }, { headers: NO_STORE });
  }
  if (url.pathname === "/host/read" && method === "GET") {
    desk.hosts.purge(now);
    return Response.json(desk.hosts.read(url.searchParams.get("agent"), now), { headers: NO_STORE });
  }
  return null;
}

/** The model routes of #355: the records with the tally, and one new event. Null for each other route. */
export function serveModel(
  path: string,
  method: string,
  command: unknown,
  caller: Caller,
  desk: ConsoleDesk,
  tally: ModelTally,
): Response | null {
  if (path === "/model" && method === "GET")
    return Response.json({ agents: desk.preflight.models(), tally: tally.rows() }, { headers: NO_STORE });
  if (path === "/model/record" && method === "POST") return tally.record(desk.preflight.model(caller.agent), command);
  return null;
}

/** The `/metrics` answer: the counters, the gauges and the host gauges of each agent with the stale mark. */
export async function metricsWithHosts(
  sockets: WebSocket[],
  now: number,
  metrics: Metrics,
  workflow: WorkflowDesk,
  desk: ConsoleDesk,
): Promise<Response> {
  const streams = (await presence(sockets, now).json<{ streams: { agent_id: string }[] }>()).streams;
  const gauges = { ...(metrics.gauges(streams, now, workflow) as object), hosts: desk.hosts.gauges(now) };
  return Response.json({ ...metrics.snapshot(now), gauges }, { headers: NO_STORE });
}
