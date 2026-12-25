// The lease object of an answer or a `lease` message, and the texts of the lease messages (docs/protocol.md, sections 7 to 9 and 11).

import type { LeaseRow } from "./lease_row.js";
import type { ErrorBody, LeaseInfo, LeaseOp } from "./protocol.js";

export function info(lease: LeaseRow, op: LeaseOp, overlap: string[] = []): LeaseInfo {
  const result: LeaseInfo = {
    op,
    key: lease.key,
    kind: lease.kind,
    holder: lease.holder,
    lease_id: lease.lease_id,
    modules: lease.modules,
    expires_at: new Date(lease.expires_ms).toISOString(),
    taken_at: new Date(lease.taken_ms).toISOString(),
    hard_limit: lease.hard_ms === null ? null : new Date(lease.hard_ms).toISOString(),
    overlap,
  };
  if (lease.pr !== null) result.pr = lease.pr;
  if (lease.branch !== null) result.branch = lease.branch;
  if (lease.lane !== null) result.lane = lease.lane;
  // A take that its holder has not confirmed (#589). An older client does not read the field.
  if (lease.start_ms !== null) result.start_limit = new Date(lease.start_ms).toISOString();
  return result;
}

export function refusal(code: string, message: string, lease?: LeaseRow): ErrorBody & { lease?: LeaseInfo } {
  return lease === undefined ? { error: { code, message } } : { error: { code, message }, lease: info(lease, "take") };
}

/** The branch and pull request of a lease in words, for a message body. */
export function linkText(lease: LeaseRow): string {
  const parts = [
    ...(lease.branch === null ? [] : [`branch ${lease.branch}`]),
    ...(lease.pr === null ? [] : [`pull request ${lease.pr}`]),
  ];
  return parts.length === 0 ? "nothing" : parts.join(" and ");
}

/** The link note of a take message: empty for a lease with no link. */
export function linkNote(lease: LeaseRow): string {
  return lease.branch === null && lease.pr === null ? "" : `, linked to ${linkText(lease)}`;
}

/** The body of the `expire` message of a lease. */
export const expiredText = (key: string, holder: string): string => `the lease ${key} of ${holder} expired`;

/** The start of the body of a `release` message. */
export const releasedText = (key: string, caller: string): string => `${caller} released ${key}`;

/**
 * The forms of the message that a lease ended, the full one first (`appendFirst` in stored_text.ts): then without the
 * key and the reason in the body, then without each optional field of the lease object. A reader still gets the key
 * and the id of the lease.
 */
export function endForms(body: string, lease: LeaseInfo): { body: string; lease: LeaseInfo }[] {
  const short = `a lease of ${lease.holder} ended (${lease.op})`;
  const plain: LeaseInfo = { ...lease, modules: [], overlap: [] };
  delete plain.branch;
  delete plain.lane;
  delete plain.reason;
  return [
    { body, lease },
    { body: short, lease },
    { body: short, lease: plain },
  ];
}

/** At most ten names in a message body, so that the body stays small. */
export function names(list: string[]): string {
  return list.length <= 10 ? list.join(", ") : `${list.slice(0, 10).join(", ")} and ${list.length - 10} more`;
}
