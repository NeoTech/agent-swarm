// Agent live state (NeoTech/agent-swarm#238) from the Cloudflare Durable Objects WebSocket Hibernation API; rule in docs/protocol.md.
import type { ClientMark } from "./client_kind.js";
import { type SocketState, socketState } from "./commands.js";

/** The heartbeat interval of `coor monitor`. */
export const HEARTBEAT_MS = 5 * 60 * 1000;
/** A stream with no heartbeat for two heartbeat intervals is dead: the client is gone, the runtime has not noticed. */
export const DEAD_AFTER_MS = 2 * HEARTBEAT_MS;
/** An agent with a live stream but no activity event for this time is idle. */
export const IDLE_AFTER_MS = 30 * 60 * 1000;

export type LiveState = "live" | "idle" | "gone";

/** The state of an open socket whose token has not expired, or null. */
export function openSocket(ws: WebSocket, now: number): SocketState | null {
  if (ws.readyState !== WebSocket.OPEN) return null;
  const state = socketState(ws);
  return state === null || (state.expires !== null && now >= state.expires) ? null : state;
}

/**
 * A stream is alive when a heartbeat (or the connect) came in the last DEAD_AFTER_MS.
 * A legacy stream without a time (before #63) cannot be checked and counts as alive.
 */
export function streamAlive(state: SocketState, now: number): boolean {
  const last = state.lastSeen ?? state.connectedAt;
  return last === null || now - last < DEAD_AFTER_MS;
}

/** The number of live streams of each agent. */
export function liveStreams(sockets: WebSocket[], now: number): Map<string, number> {
  const counts = new Map<string, number>();
  for (const ws of sockets) {
    const state = openSocket(ws, now);
    if (state !== null && streamAlive(state, now)) counts.set(state.agent, (counts.get(state.agent) ?? 0) + 1);
  }
  return counts;
}

/** One live stream of an agent in the console fleet (#463): its client kind, or null kind for an older client. */
export interface ClientField {
  kind: ClientMark["kind"] | null;
  tool: string | null;
  nudges: boolean | null;
}

/** The client kinds of the live streams of each agent (#463), in a fixed order. Display only. */
export function liveClients(sockets: WebSocket[], now: number): Map<string, ClientField[]> {
  const clients = new Map<string, ClientField[]>();
  for (const ws of sockets) {
    const state = openSocket(ws, now);
    if (state === null || !streamAlive(state, now)) continue;
    const field: ClientField = {
      kind: state.client?.kind ?? null,
      tool: state.client?.tool ?? null,
      nudges: state.client?.nudges ?? null,
    };
    clients.set(state.agent, [...(clients.get(state.agent) ?? []), field]);
  }
  const key = (field: ClientField): string => JSON.stringify([field.kind ?? "~", field.tool, field.nudges]);
  for (const list of clients.values()) list.sort((a, b) => key(a).localeCompare(key(b)));
  return clients;
}

/** The version pin of each agent (#532), from its newest live stream that names one. Display only. */
export function livePins(sockets: WebSocket[], now: number): Map<string, string> {
  const pins = new Map<string, { pin: string; at: number }>();
  for (const ws of sockets) {
    const state = openSocket(ws, now);
    if (state === null || state.pin === null || !streamAlive(state, now)) continue;
    const at = state.connectedAt ?? 0;
    const known = pins.get(state.agent);
    if (known === undefined || at >= known.at) pins.set(state.agent, { pin: state.pin, at });
  }
  return new Map([...pins].map(([agent, { pin }]) => [agent, pin]));
}

/** The one live-state rule of every agent list: `gone` without a live stream, `idle` without recent activity. */
export function liveState(streams: number, lastActivity: number | null, now: number): LiveState {
  if (streams <= 0) return "gone";
  return lastActivity !== null && now - lastActivity < IDLE_AFTER_MS ? "live" : "idle";
}
