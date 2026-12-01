// Channel presence for NeoTech/agent-swarm#63, from the Cloudflare Durable Objects WebSocket Hibernation API.

import type { ClientVersions } from "./client_versions.js";
import type { Aliases } from "./aliases.js";
import { type SocketState, socketState } from "./commands.js";

const STALE_AFTER_MS = 10 * 60 * 1000; // Two monitor heartbeat intervals.

function isoTime(time: number | null): string | null {
  return time === null ? null : new Date(time).toISOString();
}

export function presence(sockets: WebSocket[], now: number, aliases?: Aliases, versions?: ClientVersions): Response {
  const open: SocketState[] = [];
  const counts = new Map<string, number>();
  for (const ws of sockets) {
    if (ws.readyState !== WebSocket.OPEN) continue;
    const state = socketState(ws);
    if (state === null || (state.expires !== null && now >= state.expires)) continue;
    open.push(state);
    counts.set(state.agent, (counts.get(state.agent) ?? 0) + 1);
  }
  const streams = open.map((state) => ({
    agent_id: state.agent,
    client_version: versions?.get(state.agent) ?? null,
    ...aliases?.fields(state.agent),
    role: state.role,
    connected_at: isoTime(state.connectedAt),
    last_seen: isoTime(state.lastSeen),
    streams: counts.get(state.agent),
    stale: state.lastSeen === null ? null : now - state.lastSeen >= STALE_AFTER_MS,
  }));
  return Response.json({ streams }, { headers: { "Cache-Control": "no-store" } });
}
