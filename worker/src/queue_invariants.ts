// The invariants of the review and merge queues of issues #82 and #186: worker/src/workflow_desk.ts keeps them, and the restore of a snapshot checks them with the same functions (NeoTech/agent-swarm#214).

import { type OrderEntry, dependencyRefusal } from "./queue_order.js";

/** The most entries of the queue: `enqueue` refuses an eleventh entry. */
export const MAX_ENTRIES = 10;
/** The life of a review reservation that its agent did not take. */
export const RESERVE_MS = 60_000;
/** The heartbeat window of an active queue lease. */
export const QUEUE_TTL_MS = 900_000;

/** The fields of a queue entry that the invariants read. */
export interface QueueEntry extends OrderEntry {
  head: string;
  base: string;
  agent: string;
  state: "waiting" | "reserved" | "active";
  reserved_until?: number;
  expires_at?: number;
}

/** The hard limit of an active queue lease: 10 minutes for a merge, 90 minutes for a review. */
export function hardLimitMs(kind: QueueEntry["kind"]): number {
  return kind === "merge" ? 600_000 : 5_400_000;
}

/** True if `e` is the entry of this agent for this kind, PR, head and base. `enqueue` gives it back, it never adds a second one. */
export function sameEntry(
  e: QueueEntry,
  key: { kind: QueueEntry["kind"]; pr?: number; head?: string; base?: string; agent: string },
): boolean {
  return e.kind === key.kind && e.pr === key.pr && e.head === key.head && e.base === key.base && e.agent === key.agent;
}

/** True if the merge queue has an entry for this PR: one merge entry for each PR. */
export function mergeQueued(entries: readonly QueueEntry[], pr: number): boolean {
  return entries.some((e) => e.kind === "merge" && e.pr === pr);
}

/** True if a merge of this base is active: the one-merge-per-base slot. */
export function mergeSlotHeld(entries: readonly QueueEntry[], base: string): boolean {
  return entries.some((e) => e.kind === "merge" && e.base === base && e.state === "active");
}

/** True if a review of this PR is reserved or active: one review lease for each PR. */
export function reviewSlotHeld(entries: readonly QueueEntry[], pr: number): boolean {
  return entries.some((e) => e.kind === "review" && e.state !== "waiting" && e.pr === pr);
}

/** True if `e` is a review reservation or an active review lease that is still live at `now`. */
export function reviewHeld(e: QueueEntry, now: number): boolean {
  return e.kind === "review" && e.state !== "waiting" && (e.expires_at ?? e.reserved_until ?? 0) > now;
}

/**
 * The reason why a list of entries is not a state that the queue can be in,
 * or null. Each entry is checked against all the other entries by the rules
 * that `enqueue`, `next` and the reservation step keep.
 */
export function queueRefusal(entries: readonly QueueEntry[]): string | null {
  for (const e of entries) {
    const others = entries.filter((other) => other !== e);
    if (others.some((other) => sameEntry(other, e))) return `PR ${e.pr} has two equal ${e.kind} entries`;
    if (e.kind === "merge") {
      if (mergeQueued(others, e.pr)) return `PR ${e.pr} has two merge entries`;
      if (e.state === "active" && mergeSlotHeld(others, e.base)) return `the base ${e.base} has two active merges`;
      const refusal = e.after === undefined ? null : dependencyRefusal(others, e.pr, e.after);
      if (refusal !== null) return refusal;
    } else if (e.state !== "waiting" && reviewSlotHeld(others, e.pr)) return `PR ${e.pr} has two review leases`;
  }
  return null;
}
