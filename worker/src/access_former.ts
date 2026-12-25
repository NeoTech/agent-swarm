// The earlier GitHub logins of the accounts with an access request (NeoTech/agent-swarm#659; docs/protocol.md, section 17); Durable Objects SQLite storage API docs and the SQLite PRAGMA table_info docs.

import type { LogStorage } from "./log.js";

type Sql = LogStorage["sql"];

/**
 * One row for each account and each login that it had in `access_requests` before the login of now. A separate
 * table: an older broker reads the first one.
 */
const TABLE =
  "(account INTEGER NOT NULL, login TEXT NOT NULL COLLATE NOCASE, PRIMARY KEY (account, login)) WITHOUT ROWID";

/** Make the table. The table of #657 had one login for each account: its rows move to the new key. */
export function ensureFormerLogins(sql: Sql): void {
  const keys = sql
    .exec("PRAGMA table_info(access_former)")
    .toArray()
    .filter((column) => Number(column["pk"]) > 0);
  if (keys.length === 2) return;
  if (keys.length === 0) {
    sql.exec(`CREATE TABLE access_former ${TABLE}`);
    return;
  }
  const rows = sql.exec("SELECT account, login FROM access_former").toArray();
  sql.exec("DROP TABLE access_former");
  sql.exec(`CREATE TABLE access_former ${TABLE}`);
  for (const row of rows) addFormerLogin(sql, Number(row["account"]), String(row["login"]));
}

/** Record that `account` had `login`. The table keeps each earlier login, not only the last one. */
export function addFormerLogin(sql: Sql, account: number, login: string): void {
  sql.exec("INSERT OR REPLACE INTO access_former VALUES (?, ?)", account, login);
}

/** True if an account other than `account` had `login` before. */
export function hadLogin(sql: Sql, login: string, account: number): boolean {
  return (
    sql.exec("SELECT 1 FROM access_former WHERE login = ? AND account != ? LIMIT 1", login, account).toArray().length >
    0
  );
}
