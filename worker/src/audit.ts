// Audit lines of the broker log: who did what, why and when, for each forced release, token issue, token revoke and kill switch (docs/permissions.md, section 5); NeoTech/agent-swarm#24, NeoTech/agent-swarm#19 (item 3). The line is one JSON object after a fixed prefix, as the structured logs of Cloudflare Workers read it.

import type { LogStorage } from "./log.js";

const MAX_AUDIT_ENTRIES = 1000;

/** The operations that get an audit line. A role change is a `token_revoke` and a `token_issue`. */
export type AuditWhat =
  | "profile_set"
  | "alias_set"
  | "alias_remove"
  | "console_login"
  | "console_message"
  | "command"
  | "forced_release"
  | "token_issue"
  | "token_revoke"
  | "kill_switch"
  | "token_login";

/** The start of each audit line. A log search for this text finds each of them. */
export const AUDIT_PREFIX = "coor: audit ";

/** Token audit details use the channel key and public token ids. */
interface TokenAudit {
  channel: string;
  token_ids: string[];
}

/** Channel audit history. The caller writes entries in the transaction for the operation. */
export class AuditLog {
  constructor(private readonly storage: LogStorage) {
    storage.sql.exec(`CREATE TABLE IF NOT EXISTS audit_entries (
      seq INTEGER PRIMARY KEY,
      entry TEXT NOT NULL
    )`);
  }

  record(
    who: string,
    what: AuditWhat,
    target: string,
    why: string | null | undefined,
    when: number,
    tokens?: TokenAudit,
  ): string {
    const entry = JSON.stringify({ who, what, target, why: why ?? "", when: new Date(when).toISOString(), ...tokens });
    this.storage.sql.exec("INSERT INTO audit_entries (entry) VALUES (?)", entry);
    this.storage.sql.exec(
      "DELETE FROM audit_entries WHERE seq <= (SELECT MAX(seq) FROM audit_entries) - ?",
      MAX_AUDIT_ENTRIES,
    );
    return AUDIT_PREFIX + entry;
  }

  read(): Response {
    const rows = this.storage.sql.exec("SELECT entry FROM audit_entries ORDER BY seq DESC").toArray();
    const entries = rows.map((row) => row["entry"]).join(",");
    return new Response(`{"entries":[${entries}]}`, {
      headers: { "Content-Type": "application/json", "Cache-Control": "no-store" },
    });
  }
}
