// The build slot queue of NeoTech/agent-swarm#389 on the lease table: `take` gives a free slot on a host whose limit is not reached; `list` shows the limits; a slot is released as any lease.

import { type BuildHost, BuildLimits } from "./build_limit.js";
import { type BuildInput, parseSlotKey, slotKey } from "./build_rules.js";
import type { HostGroup } from "./host_snapshot.js";
import type { DeskAnswer, LeaseDesk } from "./lease_desk.js";
import type { Envelope, LeaseInfo } from "./protocol.js";

interface Live {
  hosts: BuildHost[];
  /** The live slot leases of each host, by slot number. */
  held: Map<string, Map<number, LeaseInfo>>;
  messages: Envelope[];
}

function live(desk: LeaseDesk, limits: BuildLimits, groups: readonly HostGroup[], channel: string, now: number): Live {
  const listed = desk.list(channel, now);
  const held = new Map<string, Map<number, LeaseInfo>>();
  for (const lease of (listed.body as { leases: LeaseInfo[] }).leases) {
    const slot = parseSlotKey(lease.key);
    if (slot === null) continue;
    const slots = held.get(slot.host) ?? new Map<number, LeaseInfo>();
    slots.set(slot.n, lease);
    held.set(slot.host, slots);
  }
  return { hosts: limits.resolve(groups), held, messages: listed.messages };
}

const used = (state: Live, host: string): number => state.held.get(host)?.size ?? 0;
const room = (state: Live, h: BuildHost): number => h.limit - used(state, h.host);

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

/**
 * Give a build slot. An agent that holds a slot gets it again with a renewed expiry (one slot for each agent). Else
 * the host is the named one, or the host with most free slots (the label breaks a tie). Never two holders of one
 * slot: the lease table owns the key. A full fleet answers `409 build_full` with the limits; the agent asks again.
 */
export function buildTake(
  desk: LeaseDesk,
  limits: BuildLimits,
  groups: readonly HostGroup[],
  channel: string,
  holder: string,
  input: BuildInput,
  now: number,
  maxHeld: number | null,
): DeskAnswer {
  const state = live(desk, limits, groups, channel, now);
  const refuseWith = (status: number, code: string, message: string): DeskAnswer => ({
    status,
    body: { error: { code, message }, hosts: summary(state) },
    messages: state.messages,
  });
  const own = [...state.held.values()].flatMap((slots) => [...slots.values()]).find((l) => l.holder === holder);
  if (own !== undefined) {
    if (input.host !== null && parseSlotKey(own.key)?.host !== input.host)
      return refuseWith(409, "build_held", `you hold ${own.key}: release it first`);
    return takeSlot(desk, channel, holder, own.key, now, maxHeld, state.messages);
  }
  if (input.host !== null && !state.hosts.some((h) => h.host === input.host))
    return refuseWith(404, "unknown_host", `no host ${input.host} has a snapshot`);
  const pick = state.hosts
    .filter((h) => (input.host === null || h.host === input.host) && room(state, h) > 0)
    .sort((a, b) => room(state, b) - room(state, a) || (a.host < b.host ? -1 : 1))[0];
  if (pick === undefined) return refuseWith(409, "build_full", "no build slot is free: ask again later");
  return takeSlot(desk, channel, holder, slotKey(pick.host, freeSlot(state, pick.host)), now, maxHeld, state.messages);
}

/** The hosts with their limits and the slots that are held. */
export function buildList(
  desk: LeaseDesk,
  limits: BuildLimits,
  groups: readonly HostGroup[],
  channel: string,
  now: number,
): DeskAnswer {
  const state = live(desk, limits, groups, channel, now);
  const hosts = state.hosts.map((h) => ({
    ...h,
    used: used(state, h.host),
    slots: [...(state.held.get(h.host) ?? [])]
      .sort(([a], [b]) => a - b)
      .map(([n, l]) => ({ n, holder: l.holder, expires_at: l.expires_at })),
  }));
  return { status: 200, body: { hosts, now: new Date(now).toISOString() }, messages: state.messages };
}
