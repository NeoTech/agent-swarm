// The channel notes of NeoTech/agent-swarm#338: rules and an agent id pattern that the channel admin sets and each token reads; docs/protocol.md section 27, Cloudflare Durable Objects SQLite storage.
import { agentFits, isAgentPattern } from "./agent_pattern.js";
import type { AuditLog } from "./audit.js";
import type { LogStorage } from "./log.js";
import { errorResponse } from "./protocol.js";

/** The largest notes text, in bytes of UTF-8. */
export const MAX_NOTES_BYTES = 4096;

/** The SQL part of the storage that the notes use. */
type Sql = LogStorage["sql"];

export interface NotesInput {
  text: string;
  agent_pattern: string | null;
}

/** Make the table. The login desk reads it too, so both constructors call this. */
export function ensureNotes(sql: Sql): void {
  sql.exec(
    "CREATE TABLE IF NOT EXISTS channel_notes (id INTEGER PRIMARY KEY, text TEXT NOT NULL, pattern TEXT, updated_ms INTEGER NOT NULL)",
  );
}

/** Line feed and tab are the only control characters in a text. A carriage return is not. */
function isNotesText(value: unknown): value is string {
  return (
    typeof value === "string" &&
    new TextEncoder().encode(value).length <= MAX_NOTES_BYTES &&
    // eslint-disable-next-line no-control-regex -- the rule is about control characters
    !/[\u0000-\u0008\u000b-\u001f\u007f-\u009f\u2028\u2029]/.test(value)
  );
}

export function notesInput(value: unknown): value is NotesInput {
  if (typeof value !== "object" || value === null || Array.isArray(value)) return false;
  const row = value as Record<string, unknown>;
  return (
    Object.keys(row).length === 2 &&
    isNotesText(row["text"]) &&
    (row["agent_pattern"] === null || isAgentPattern(row["agent_pattern"]))
  );
}

/** The stored pattern, or null. */
export function storedPattern(sql: Sql): string | null {
  const pattern = sql.exec("SELECT pattern FROM channel_notes WHERE id = 1").toArray()[0]?.["pattern"];
  return typeof pattern === "string" ? pattern : null;
}

/** The refusal of a new login id that does not match the pattern, or null when it matches or no pattern is set. */
export function patternRefusal(sql: Sql, agent: string): Response | null {
  const pattern = storedPattern(sql);
  if (agentFits(pattern, agent)) return null;
  return errorResponse(
    400,
    "agent_pattern",
    `the channel notes ask for agent names of the form ${pattern}; use --agent <name> of that form (coor notes shows the rules)`,
  );
}

export class ChannelNotes {
  constructor(private readonly storage: LogStorage) {
    ensureNotes(storage.sql);
  }

  read(): { text: string; agent_pattern: string | null; updated_at: string | null } {
    const row = this.storage.sql.exec("SELECT text, pattern, updated_ms FROM channel_notes WHERE id = 1").toArray()[0];
    if (row === undefined) return { text: "", agent_pattern: null, updated_at: null };
    return {
      text: String(row["text"]),
      agent_pattern: typeof row["pattern"] === "string" ? row["pattern"] : null,
      updated_at: new Date(Number(row["updated_ms"])).toISOString(),
    };
  }

  show(): Response {
    return Response.json(this.read(), { headers: { "Cache-Control": "no-store" } });
  }

  /** Store or clear the notes. The row and its audit entry commit together; the caller logs the line after the commit. */
  set(value: unknown, actor: string, now: number, audit: AuditLog): { response: Response; auditLine?: string } {
    if (!notesInput(value))
      return {
        response: errorResponse(
          400,
          "bad_request",
          `notes need a text of at most ${MAX_NOTES_BYTES} bytes with no control character except line feed and tab, and an agent_pattern or null`,
        ),
      };
    return this.storage.transactionSync(() => {
      const clear = value.text === "" && value.agent_pattern === null;
      if (clear) this.storage.sql.exec("DELETE FROM channel_notes WHERE id = 1");
      else
        this.storage.sql.exec(
          "INSERT INTO channel_notes VALUES (1, ?, ?, ?) ON CONFLICT(id) DO UPDATE SET text = excluded.text, pattern = excluded.pattern, updated_ms = excluded.updated_ms",
          value.text,
          value.agent_pattern,
          now,
        );
      const why = clear ? "cleared" : value.agent_pattern === null ? "no pattern" : `pattern ${value.agent_pattern}`;
      const auditLine = audit.record(actor, "notes_set", "channel notes", why, now);
      return { response: Response.json(this.read(), { headers: { "Cache-Control": "no-store" } }), auditLine };
    });
  }
}
