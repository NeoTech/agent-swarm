// Explicit outage grace on broker time from issue #20; Cloudflare Durable Objects SQLite transactions and alarms.

import type { LogStorage } from "./log.js";

const CAP = 4 * 60 * 60_000;
export class Recovery {
  constructor(private readonly storage: LogStorage) {
    storage.sql.exec(
      "CREATE TABLE IF NOT EXISTS outages (id TEXT PRIMARY KEY, started INTEGER NOT NULL, ended INTEGER)",
    );
    storage.sql.exec("CREATE TABLE IF NOT EXISTS outage_leases (id TEXT PRIMARY KEY, expires INTEGER NOT NULL)");
  }

  active(): boolean {
    return this.storage.sql.exec("SELECT id FROM outages WHERE ended IS NULL").toArray().length > 0;
  }

  status(id: string): "active" | "ended" | null {
    const row = this.storage.sql.exec("SELECT ended FROM outages WHERE id = ?", id).toArray()[0];
    return row === undefined ? null : row["ended"] === null ? "active" : "ended";
  }

  begin(id: string, now: number): void {
    this.storage.transactionSync(() => {
      if (this.storage.sql.exec("SELECT id FROM outages WHERE id = ?", id).toArray().length > 0) return;
      if (this.active()) throw new Error("an outage is already active");
      this.storage.sql.exec("INSERT INTO outages VALUES (?, ?, NULL)", id, now);
      this.storage.sql.exec("DELETE FROM outage_leases");
      // Only leases live at the marker can get grace. The review hard limit and the start limit of #589 are unchanged.
      this.storage.sql.exec(
        "INSERT INTO outage_leases SELECT lease_id, expires_ms FROM leases WHERE expires_ms > ?",
        now,
      );
      this.storage.sql.exec(
        "UPDATE leases SET expires_ms = MIN(expires_ms + ?, COALESCE(hard_ms, expires_ms + ?), COALESCE(start_ms, expires_ms + ?)) WHERE lease_id IN (SELECT id FROM outage_leases)",
        CAP,
        CAP,
        CAP,
      );
    });
  }

  end(id: string, now: number): number {
    return this.storage.transactionSync(() => {
      const row = this.storage.sql.exec("SELECT started, ended FROM outages WHERE id = ?", id).toArray()[0];
      if (row === undefined) throw new Error("unknown outage marker");
      if (row["ended"] !== null) return 0;
      const duration = Math.min(CAP, Math.max(0, now - Number(row["started"])));
      this.storage.sql.exec(
        "UPDATE leases SET expires_ms = MIN((SELECT expires + ? FROM outage_leases WHERE id = leases.lease_id), COALESCE(hard_ms, (SELECT expires + ? FROM outage_leases WHERE id = leases.lease_id)), COALESCE(start_ms, (SELECT expires + ? FROM outage_leases WHERE id = leases.lease_id))) WHERE lease_id IN (SELECT id FROM outage_leases)",
        duration,
        duration,
        duration,
      );
      this.storage.sql.exec("UPDATE outages SET ended = ? WHERE id = ?", now, id);
      this.storage.sql.exec("DELETE FROM outage_leases");
      return duration;
    });
  }
}
