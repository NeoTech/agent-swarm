// The part of a channel table that one GitHub account can use (docs/protocol.md, section 13); agent ids of a GitHub login per issue #43.

import { LOGIN_AGENT } from "./token_rules.js";

/** The most agent profiles, and the most live tokens, of one GitHub account in one channel: half of the channel limit. */
export const ACCOUNT_SHARE = 256;

/** An account with at most this many rows is a small account. */
export const SMALL_ACCOUNT = 16;
/** The places of a table that only small accounts and agents of no account can use. */
export const RESERVE = 128;

/** `room`, or the limit that stops a new row: of the account, of the places without the reserve, or of the channel. */
export type TableRoom = "room" | "account" | "reserve" | "channel";

/** `gh-<id>` for an agent of a GitHub login, else null. */
function accountOf(agent: string): string | null {
  return LOGIN_AGENT.test(agent) ? (agent.split(".", 1)[0] ?? null) : null;
}

/**
 * The room for one more row of `agent` in a table with one row for each item
 * of `agents` and at most `max` rows. An account over its share, and larger
 * accounts that together use the reserve (a table of an older version), count
 * only as their part, so the other callers have their space.
 */
export function tableRoom(agents: readonly string[], agent: string, max: number): TableRoom {
  const accounts = new Map<string, number>();
  let small = 0;
  for (const name of agents) {
    const account = accountOf(name);
    if (account === null) small += 1;
    else accounts.set(account, (accounts.get(account) ?? 0) + 1);
  }
  let large = 0;
  for (const count of accounts.values()) {
    if (count > SMALL_ACCOUNT) large += Math.min(count, ACCOUNT_SHARE);
    else small += count;
  }
  const own = accounts.get(accountOf(agent) ?? "") ?? 0;
  if (own >= ACCOUNT_SHARE) return "account";
  if (own >= SMALL_ACCOUNT) return small + large < max - RESERVE ? "room" : "reserve";
  return small + Math.min(large, max - RESERVE) < max ? "room" : "channel";
}
