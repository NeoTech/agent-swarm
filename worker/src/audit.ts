// Audit lines of the broker log: who did what, why and when, for each forced release, token issue, token revoke and kill switch (docs/permissions.md, section 5); NeoTech/agent-swarm#24, NeoTech/agent-swarm#19 (item 3). The line is one JSON object after a fixed prefix, as the structured logs of Cloudflare Workers read it.

/** The operations that get an audit line. A role change is a `token_revoke` and a `token_issue`. */
export type AuditWhat = "forced_release" | "token_issue" | "token_revoke" | "kill_switch" | "token_login";

/** The start of each audit line. A log search for this text finds each of them. */
export const AUDIT_PREFIX = "coor: audit ";

/** Token audit details use the channel key and public token ids. */
interface TokenAudit {
  channel: string;
  token_ids: string[];
}

/**
 * Make one audit line. `who` is the actor of the token table (an agent with
 * its token id, or "admin secret"). `target` says what changed. `why` is the
 * reason of the caller, or "" when the caller gave none. `when` is the broker
 * time. No field holds a token: the token rules refuse a reason with the form
 * of a token, and the other fields come from the token table.
 */
export function auditLine(
  who: string,
  what: AuditWhat,
  target: string,
  why: string | null | undefined,
  when: number,
  tokens?: TokenAudit,
): string {
  return (
    AUDIT_PREFIX + JSON.stringify({ who, what, target, why: why ?? "", when: new Date(when).toISOString(), ...tokens })
  );
}

/** Write one audit line to the broker log. */
export function audit(
  who: string,
  what: AuditWhat,
  target: string,
  why: string | null | undefined,
  when: number,
  tokens?: TokenAudit,
): void {
  console.log(auditLine(who, what, target, why, when, tokens));
}
