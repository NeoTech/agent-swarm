// Channel display names using Cloudflare Durable Objects SQLite transactions; protocol in docs/protocol.md, issue #111.
import type { AuditLog } from "./audit.js";
import type { LogStorage } from "./log.js";
import { type Envelope, errorResponse } from "./protocol.js";
import { isReason, isTokenAgent } from "./token_rules.js";

export function aliasInput(value: unknown): value is { agent_id: string; name: string | null } {
  if (typeof value !== "object" || value === null || Array.isArray(value)) return false;
  const row = value as Record<string, unknown>;
  return (
    Object.keys(row).length === 2 &&
    isTokenAgent(row["agent_id"]) &&
    (row["name"] === null || (isReason(row["name"]) && row["name"].length <= 80 && row["name"].trim() === row["name"]))
  );
}

export class Aliases {
  constructor(private readonly storage: LogStorage) {
    storage.sql.exec("CREATE TABLE IF NOT EXISTS agent_aliases (agent TEXT PRIMARY KEY, name TEXT NOT NULL)");
  }
  name(agent: string): string | undefined {
    const exact = this.storage.sql.exec("SELECT name FROM agent_aliases WHERE agent = ?", agent).toArray()[0]?.["name"];
    if (typeof exact === "string") return exact;
    const dot = agent.indexOf(".");
    if (dot < 0) return undefined;
    const base = this.storage.sql
      .exec("SELECT name FROM agent_aliases WHERE agent = ?", agent.slice(0, dot))
      .toArray()[0]?.["name"];
    return typeof base === "string" ? `${base} (${agent.slice(dot + 1)})` : undefined;
  }
  fields(agent: string): { display_name?: string } {
    const name = this.name(agent);
    return name === undefined ? {} : { display_name: name };
  }
  message(message: Envelope): Envelope {
    const from = this.name(message.from),
      to = this.name(message.to);
    return {
      ...message,
      ...(from === undefined ? {} : { from_display_name: from }),
      ...(to === undefined ? {} : { to_display_name: to }),
    };
  }
  list(): { agent_id: string; name: string }[] {
    return this.storage.sql
      .exec("SELECT agent, name FROM agent_aliases ORDER BY agent")
      .toArray()
      .map((row) => ({ agent_id: String(row["agent"]), name: String(row["name"]) }));
  }
  serve(method: string, value: unknown, actor: string, now: number, audit: AuditLog): Response {
    if (method === "GET") return Response.json({ aliases: this.list() }, { headers: { "Cache-Control": "no-store" } });
    if (method !== "POST") return errorResponse(405, "method_not_allowed", "aliases needs GET or POST");
    if (!aliasInput(value))
      return errorResponse(400, "bad_request", "alias needs an agent_id and a name of 1 to 80 characters, or null");
    return this.storage.transactionSync(() => {
      if (value.name === null) this.storage.sql.exec("DELETE FROM agent_aliases WHERE agent = ?", value.agent_id);
      else {
        if (!this.list().some((alias) => alias.agent_id === value.agent_id) && this.list().length >= 512)
          return errorResponse(409, "alias_limit", "the channel has too many aliases");
        this.storage.sql.exec(
          "INSERT INTO agent_aliases VALUES (?, ?) ON CONFLICT(agent) DO UPDATE SET name=excluded.name",
          value.agent_id,
          value.name,
        );
      }
      const line = audit.record(
        actor,
        value.name === null ? "alias_remove" : "alias_set",
        value.agent_id,
        value.name,
        now,
      );
      console.log(line);
      return Response.json({ agent_id: value.agent_id, name: value.name });
    });
  }
}
