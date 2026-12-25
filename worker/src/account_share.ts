// The part of a channel table that one GitHub account can use (docs/protocol.md, section 13); agent ids of a GitHub login per issue #43.

import { LOGIN_AGENT } from "./token_rules.js";

/** The most agent profiles, and the most live tokens, of one GitHub account in one channel: half of the channel limit. */
export const ACCOUNT_SHARE = 256;

/** `gh-<id>` for an agent of a GitHub login, else null. */
function accountOf(agent: string): string | null {
  return LOGIN_AGENT.test(agent) ? (agent.split(".", 1)[0] ?? null) : null;
}

/**
 * The use of a table with one row for each item of `agents`: `own` is the
 * count of the account of `agent` (0 for an agent of no account), and `total`
 * is the count of the channel. An account over its share (a table of an older
 * version) counts only as its share, so the other callers have their space.
 */
export function tableUse(agents: readonly string[], agent: string): { own: number; total: number } {
  const accounts = new Map<string, number>();
  let total = 0;
  for (const name of agents) {
    const account = accountOf(name);
    if (account === null) total += 1;
    else accounts.set(account, (accounts.get(account) ?? 0) + 1);
  }
  for (const count of accounts.values()) total += Math.min(count, ACCOUNT_SHARE);
  const account = accountOf(agent);
  return { own: account === null ? 0 : (accounts.get(account) ?? 0), total };
}
