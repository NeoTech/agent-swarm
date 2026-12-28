// The build slot queue of NeoTech/agent-swarm#389 on the lease table: `take` gives a free slot on a host whose limit is not reached, or a place in the waiting line; `list` shows the limits and the line; `release` frees the slot and leaves the line.

import { type BuildHost, BuildLimits } from "./build_limit.js";
import type { BuildQueue, Waiting } from "./build_queue.js";
import { type BuildInput, parseSlotKey, slotKey } from "./build_rules.js";
import type { HostGroup } from "./host_snapshot.js";
import type { DeskAnswer, LeaseDesk } from "./lease_desk.js";
import type { Envelope, LeaseInfo } from "./protocol.js";

interface Live {
  hosts: BuildHost[];
  /** The live slot leases of each host, by slot number. */
  held: Map<string, Map<number, LeaseInfo>>;
  /** The waiting line without the agents that hold a slot. */
  line: Waiting[];
  messages: Envelope[];
}

function live(
  desk: LeaseDesk,
  limits: BuildLimits,
  queue: BuildQueue,
  groups: readonly HostGroup[],
  channel: string,
  now: number,
): Live {
  const listed = desk.list(channel, now);
  const held = new Map<string, Map<number, LeaseInfo>>();
  for (const lease of (listed.body as { leases: LeaseInfo[] }).leases) {
    const slot = parseSlotKey(lease.key);
    if (slot === null) continue;
    const slots = held.get(slot.host) ?? new Map<number, LeaseInfo>();
    slots.set(slot.n, lease);
    held.set(slot.host, slots);
  }
  const holders = new Set([...held.values()].flatMap((slots) => [...slots.values()].map((l) => l.holder)));
  const line = queue.waiting(now).filter((w) => !holders.has(w.agent));
  // An agent that waits for any host waits for each host (NeoTech/agent-swarm#668).
  const waited = (host: string): boolean => line.some((w) => w.host === null || w.host === host);
  return { hosts: limits.resolve(groups, waited), held, line, messages: listed.messages };
}

/** The slots of one agent, the first one taken first: that is the one that a heartbeat renews (lease_table.ts). */
function slotsOf(state: Live, holder: string): LeaseInfo[] {
  const taken = (l: LeaseInfo): number => (l.taken_at === undefined ? 0 : Date.parse(l.taken_at));
  return [...state.held.values()]
    .flatMap((slots) => [...slots.values()])
    .filter((l) => l.holder === holder)
    .sort((a, b) => taken(a) - taken(b) || (a.key < b.key ? -1 : 1));
}

const used = (state: Live, host: string): number => state.held.get(host)?.size ?? 0;

/**
 * The builds that a host can probably still start: it orders the hosts. The number of the host counts the builds that ran
 * at its report, so only a slot that was taken at that time or later comes off it (NeoTech/agent-swarm#679). Without the
 * number it is the guess of the broker less the used slots.
 */
function rankOf(state: Live, h: BuildHost): number {
  const { free } = h;
  if (free === null) return h.guess - used(state, h.host);
  const later = [...(state.held.get(h.host)?.values() ?? [])].filter(
    (l) => l.taken_at !== undefined && Date.parse(l.taken_at) >= free.at,
  );
  return free.builds - later.length;
}

/** `free`: the slots that the host can still give. `rank`: the slots that it can probably still run; it only orders the hosts, and can be below 0 on a host with no limit. */
interface Room {
  free: number;
  rank: number;
}

/** The lowest slot number of a host that has no lease. With fewer leases than the limit it is at most the limit. */
function freeSlot(state: Live, host: string): number {
  const slots = state.held.get(host);
  let n = 1;
  while (slots?.has(n) === true) n++;
  return n;
}

const summary = (state: Live): object[] =>
  state.hosts.map((h) => ({ host: h.host, limit: h.limit, used: used(state, h.host) }));

function takeSlot(
  desk: LeaseDesk,
  channel: string,
  holder: string,
  key: string,
  now: number,
  maxHeld: number | null,
  before: Envelope[],
): DeskAnswer {
  const answer = desk.take(channel, holder, { key, kind: "file", modules: [], pr: null, branch: null }, now, maxHeld);
  return { ...answer, messages: [...before, ...answer.messages] };
}

/** Choose the host for a wish (a named host, or any) from the hosts with a free slot; the highest rank wins, the label breaks a tie. */
function choose(hosts: readonly BuildHost[], rooms: Map<string, Room>, wish: string | null): BuildHost | undefined {
  const of = (h: BuildHost): Room => rooms.get(h.host) ?? { free: 0, rank: 0 };
  return hosts
    .filter((h) => (wish === null || h.host === wish) && of(h).free > 0)
    .sort((a, b) => of(b).rank - of(a).rank || (a.host < b.host ? -1 : 1))[0];
}

/**
 * The free room of each host once the agents that wait ahead of `holder` have their slots. The waiting line is first
 * come first served: a slot that frees goes to the head of the line, not to the next caller. An agent that is not in
 * the line is behind all of it.
 */
function roomBehind(state: Live, ahead: readonly Waiting[]): Map<string, Room> {
  const rooms = new Map<string, Room>();
  for (const h of state.hosts) {
    rooms.set(h.host, { free: h.limit - used(state, h.host), rank: rankOf(state, h) });
  }
  for (const w of ahead) {
    const pick = choose(state.hosts, rooms, w.host);
    const room = pick && rooms.get(pick.host);
    if (room === undefined) continue;
    room.free -= 1;
    room.rank -= 1;
  }
  return rooms;
}

/**
 * Give a build slot. An agent that holds a slot gets it again with a renewed expiry (one slot for each agent). Else
 * the host is the named one, or the host with most room (the label breaks a tie). A host with the setting `off` has
 * no limit: its slot is a record of who builds where (NeoTech/agent-swarm#677). Never two holders of one slot: the
 * lease table owns the key. A slot that frees goes to the head of the waiting line first. A full fleet
 * answers `409 build_full` with the limits, or with `wait` a place in the line (`202`); the agent asks again.
 */
export function buildTake(
  desk: LeaseDesk,
  limits: BuildLimits,
  queue: BuildQueue,
  groups: readonly HostGroup[],
  channel: string,
  holder: string,
  input: BuildInput,
  now: number,
  maxHeld: number | null,
): DeskAnswer {
  const state = live(desk, limits, queue, groups, channel, now);
  const refuseWith = (status: number, code: string, message: string): DeskAnswer => ({
    status,
    body: { error: { code, message }, hosts: summary(state) },
    messages: state.messages,
  });
  const own = slotsOf(state, holder)[0];
  if (own !== undefined) {
    if (input.host !== null && parseSlotKey(own.key)?.host !== input.host)
      return refuseWith(409, "build_held", `you hold ${own.key}: release it first`);
    queue.leave(holder);
    return takeSlot(desk, channel, holder, own.key, now, maxHeld, state.messages);
  }
  if (input.host !== null && !state.hosts.some((h) => h.host === input.host))
    return refuseWith(404, "unknown_host", `no host ${input.host} has a snapshot`);
  const mine = state.line.findIndex((w) => w.agent === holder);
  const ahead = mine < 0 ? state.line : state.line.slice(0, mine);
  const pick = choose(state.hosts, roomBehind(state, ahead), input.host);
  if (pick === undefined) {
    if (!input.wait || state.hosts.length === 0)
      return refuseWith(409, "build_full", "no build slot is free: ask again later");
    queue.join(holder, input.host, now);
    return {
      status: 202,
      body: { queued: true, position: ahead.length + 1, hosts: summary(state) },
      messages: state.messages,
    };
  }
  const answer = takeSlot(
    desk,
    channel,
    holder,
    slotKey(pick.host, freeSlot(state, pick.host)),
    now,
    maxHeld,
    state.messages,
  );
  // A take that the token limit refused keeps the place in the line.
  if (answer.status === 201) queue.leave(holder);
  return answer;
}

/** Free the slot of the caller and leave the waiting line (`lineOnly`: leave the line only). `released` says what changed; a call with nothing to free is `200`. */
export function buildRelease(
  desk: LeaseDesk,
  limits: BuildLimits,
  queue: BuildQueue,
  groups: readonly HostGroup[],
  channel: string,
  holder: string,
  now: number,
  lineOnly = false,
): DeskAnswer {
  const state = live(desk, limits, queue, groups, channel, now);
  const left = queue.leave(holder);
  // A line-only leave never frees a slot: a client that leaves after a refusal must not free a slot that it holds.
  if (lineOnly) return { status: 200, body: { released: null, left_queue: left }, messages: state.messages };
  const [own, ...more] = slotsOf(state, holder);
  if (own === undefined) return { status: 200, body: { released: null, left_queue: left }, messages: state.messages };
  const answer = desk.release(channel, holder, own.key, now);
  // An agent has one slot. With an older broker it could have more: they end with it.
  const rest = more.flatMap((slot) => desk.release(channel, holder, slot.key, now).messages);
  return {
    ...answer,
    body: answer.status === 200 ? { released: own.key, left_queue: left } : answer.body,
    messages: [...state.messages, ...answer.messages, ...rest],
  };
}

/** The hosts with their limits, the slots that are held and the waiting line. */
export function buildList(
  desk: LeaseDesk,
  limits: BuildLimits,
  queue: BuildQueue,
  groups: readonly HostGroup[],
  channel: string,
  now: number,
): DeskAnswer {
  const state = live(desk, limits, queue, groups, channel, now);
  const hosts = state.hosts.map((h) => ({
    host: h.host,
    mode: h.mode,
    limit: h.limit,
    max: h.max,
    stale: h.stale,
    load_1m: h.load_1m,
    cores: h.cores,
    used: used(state, h.host),
    slots: [...(state.held.get(h.host) ?? [])]
      .sort(([a], [b]) => a - b)
      .map(([n, l]) => ({
        n,
        holder: l.holder,
        expires_at: l.expires_at,
        // The age and the hard limit come from the broker clock (NeoTech/agent-swarm#409).
        taken_at: l.taken_at ?? null,
        hard_limit: l.hard_limit ?? null,
        age_s: l.taken_at === undefined ? null : Math.max(0, Math.floor((now - Date.parse(l.taken_at)) / 1000)),
      })),
  }));
  const waiting = state.line.map((w, i) => ({ position: i + 1, agent: w.agent, host: w.host }));
  return { status: 200, body: { hosts, waiting, now: new Date(now).toISOString() }, messages: state.messages };
}
