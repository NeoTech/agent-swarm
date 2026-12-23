// The request and answer types of the lease table (worker/src/lease_table.ts; docs/protocol.md, sections 7 to 9 and 14).

import type { LeaseRow } from "./lease_row.js";
import type { LeaseKind } from "./protocol.js";

export interface LeaseTimes {
  /** A lease lives this long after its take or its last heartbeat. */
  ttlMs: number;
  /** The review lock lives at most this long after its take. */
  reviewLimitMs: number;
  /** A build slot lease lives at most this long after its take, whatever the heartbeats (NeoTech/agent-swarm#409). Absent: `BUILD_LIMIT_MS`. */
  buildLimitMs?: number;
}

export interface TakeRequest {
  key: string;
  kind: LeaseKind;
  holder: string;
  modules: string[];
  /** The review lock: its pull request. An issue or file lease: the linked pull request, or null for "no change". */
  pr: number | null;
  /** An issue lease: the linked branch, or null for "no change" (NeoTech/agent-swarm#188). Absent from an older caller. */
  branch?: string | null;
  /** True: a renewal sets `pr` and `branch` as given, so null clears the link (the GitHub bridge, NeoTech/agent-swarm#202). */
  exactLink?: boolean;
  /** A new `file:pr/<N>` lease ends this long after its take unless its holder confirms the start (#589). */
  startWithinMs?: number | null;
  /** True: the holder confirms the start. Only a renewal of the held key can confirm: a confirmation takes no free key. */
  started?: boolean;
}

/** Each answer lists the leases that the call found expired and deleted. */
export type TakeOutcome = { expired: LeaseRow[] } & (
  | { status: "taken"; lease: LeaseRow; overlap: LeaseRow[] }
  | { status: "renewed"; lease: LeaseRow }
  /** The holder confirmed the start of its take: the start limit is gone (#589). */
  | { status: "started"; lease: LeaseRow }
  /** The holder renewed its issue or file lease and set a new branch or pull request link. */
  | { status: "linked"; lease: LeaseRow }
  /** A different agent holds the key. */
  | { status: "held"; lease: LeaseRow }
  /** The caller holds the key with a different kind, pull request or module list. */
  | { status: "differs"; lease: LeaseRow }
  | { status: "full" }
  /** A confirmation of a start (#589) for a key that has no lease: the take ended, or it was never taken. */
  | { status: "not_found" }
);

/** One dispatcher request: the candidates in pick order (worker/src/next_rules.ts). */
export interface NextRequest {
  holder: string;
  candidates: readonly { issue: number; lane: string }[];
  limits: Readonly<Record<string, number>>;
  used: Readonly<Record<string, number>>;
  nonce: string;
}

export type NextOutcome = { expired: LeaseRow[] } & (
  | { status: "taken"; lease: LeaseRow }
  /** A request with this retry key already gave this lease to the caller. */
  | { status: "repeat"; lease: LeaseRow }
  /** No candidate is free: the issue numbers that have a lease, and those whose lane is full. */
  | { status: "none"; leased: number[]; laneFull: number[] }
  | { status: "full" }
);
