// Channel presence for NeoTech/agent-swarm#63, from the Cloudflare Durable Objects WebSocket Hibernation API; live state from #238.

import type { ModelRecord } from "./agent_model.js";
import { presenceFields } from "./client_kind.js";
import type { ClientVersions } from "./client_versions.js";
import type { Aliases } from "./aliases.js";
import type { SocketState } from "./commands.js";
import type { HostView } from "./host_snapshot.js";
import type { ProcessDesk } from "./process_version.js";
import type { JobView } from "./job_status.js";
import { liveState, liveStreams, openSocket, streamAlive } from "./live_state.js";

function isoTime(time: number | null): string | null {
  return time === null ? null : new Date(time).toISOString();
}

/** The newest activity time of each agent; the console desk supplies it (#238). */
export type ActivityTimes = () => Map<string, number>;

function hostMark(view: HostView | undefined): { host: string; age_ms: number; stale: boolean } | null {
  return view === undefined ? null : { host: view.host, age_ms: view.age_ms, stale: view.stale };
}

function modelField(model: ModelRecord | null): { model?: ModelRecord } {
  return model === null ? {} : { model };
}

export function presence(
  sockets: WebSocket[],
  now: number,
  aliases?: Aliases,
  versions?: ClientVersions,
  activity?: ActivityTimes,
  models?: (agent: string) => ModelRecord | null,
  hosts?: () => Map<string, HostView>,
  stalled?: () => Set<string>,
  process?: ProcessDesk,
  jobs?: () => JobView[],
): Response {
  const open: SocketState[] = [];
  const counts = new Map<string, number>();
  for (const ws of sockets) {
    const state = openSocket(ws, now);
    if (state === null) continue;
    open.push(state);
    counts.set(state.agent, (counts.get(state.agent) ?? 0) + 1);
  }
  const alive = liveStreams(sockets, now);
  const times = activity?.() ?? new Map<string, number>();
  const snapshots = hosts?.() ?? new Map<string, HostView>();
  const stalledAgents = stalled?.() ?? new Set<string>();
  const processVersion = process?.current().version ?? null;
  const streams = open.map((state) => ({
    agent_id: state.agent,
    client_version: versions?.get(state.agent) ?? null,
    // Issue #532: the version pin of this client (display only); null without one.
    pinned_version: state.pin,
    // Issue #463: the kind of client of this stream (display only); null for an older client.
    ...presenceFields(state.client),
    // Issue #522: the deny policy version of a wrap stream, `none` for a tool with no rules; else null.
    deny_policy: state.client?.kind === "wrap" ? state.deny : null,
    ...aliases?.fields(state.agent),
    role: state.role,
    connected_at: isoTime(state.connectedAt),
    last_seen: isoTime(state.lastSeen),
    streams: counts.get(state.agent),
    stale: state.lastSeen === null ? null : !streamAlive(state, now),
    // Issue #238: the same agent state as the console fleet list.
    state: liveState(alive.get(state.agent) ?? 0, times.get(state.agent) ?? null, now),
    // Issue #355: the model and the endpoint state of the last preflight report; absent without one.
    ...modelField(models?.(state.agent) ?? null),
    // Issue #364: the newest host snapshot: its label, age and stale mark only. Null without a snapshot.
    host: hostMark(snapshots.get(state.agent)),
    // Issue #387: a session that makes no progress (its watch file did not grow). False for an agent with no watch.
    stalled: stalledAgents.has(state.agent),
    // Issue #517: the process version the agent said it read, and whether that read is behind the channel.
    ...(process === undefined
      ? { process_read: null, process_behind: false, process_version: null }
      : process.fields(state.agent, processVersion)),
  }));
  return Response.json({ streams, jobs: jobs?.() ?? [] }, { headers: { "Cache-Control": "no-store" } });
}
