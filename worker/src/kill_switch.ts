// The sign-in part of the kill switch of a channel (docs/protocol.md, section 13; NeoTech/agent-swarm#642): GitHub sign-in goes off and each approval of an outside account ends; Cloudflare Durable Objects SQLite storage API docs.

import type { AccessRequests, EndedAccess } from "./access_requests.js";
import type { AuditLog } from "./audit.js";
import type { LogStorage } from "./log.js";
import { describe } from "./socket_output.js";

/** The actor of the changes that the first start after an update makes. */
export const UPDATE_ACTOR = "broker (update)";

export function ensureLoginPolicy(sql: LogStorage["sql"]): void {
  sql.exec(
    "CREATE TABLE IF NOT EXISTS login_policy (id INTEGER PRIMARY KEY, enabled INTEGER NOT NULL, minute INTEGER NOT NULL, attempts INTEGER NOT NULL)",
  );
}

/** The words of the log line of a kill switch about the sign-in. */
export function endedText(ended: EndedAccess): string {
  return `, sign-in off, ${ended.logins.length} approvals ended`;
}

/** Turn the sign-in off and end the approvals. Call it in the transaction of the kill switch. */
export function endSignIn(
  sql: LogStorage["sql"],
  access: AccessRequests,
  actor: string,
  channel: string,
  now: number,
  through = now,
): EndedAccess {
  // No row means that the sign-in was never on.
  sql.exec("UPDATE login_policy SET enabled = 0 WHERE id = 1");
  return access.endAll(actor, "kill switch of the channel", channel, now, through);
}

/**
 * A broker before #642 kept the sign-in and the approvals at a kill switch.
 * The first start after the update completes the newest kill switch that the
 * kept history has: sign-in off, and the end of each approval that is older
 * than that kill switch, with its tokens. It runs one time for each channel,
 * so a later decision of an admin stays.
 */
export function finishOldKillSwitch(storage: LogStorage, audit: AuditLog, access: AccessRequests, now: number): void {
  try {
    const lines = storage.transactionSync(() => {
      const sql = storage.sql;
      sql.exec("CREATE TABLE IF NOT EXISTS kill_switch_update (id INTEGER PRIMARY KEY)");
      if (sql.exec("SELECT id FROM kill_switch_update").toArray().length > 0) return [];
      sql.exec("INSERT INTO kill_switch_update VALUES (1)");
      const last = audit.entries({ op: "kill_switch" }, now)[0];
      if (last === undefined || typeof last["channel"] !== "string") return [];
      const channel = last["channel"];
      const when = String(last["when"]);
      const on = sql.exec("SELECT id FROM login_policy WHERE enabled = 1").toArray().length > 0;
      const ended = endSignIn(sql, access, UPDATE_ACTOR, channel, now, Date.parse(when));
      if (!on && ended.logins.length === 0) return [];
      const target = `each token of an ended approval: ${ended.tokens.length} revoked${endedText(ended)}`;
      const why = `completes the kill switch of ${when}`;
      const line = audit.record(UPDATE_ACTOR, "kill_switch", target, why, now, { channel, token_ids: ended.tokens });
      return [line, ...ended.lines];
    });
    for (const line of lines) console.log(line);
  } catch (error) {
    // The channel must start. The next start tries again.
    console.error("coor: the update of an earlier kill switch failed:", describe(error));
  }
}
