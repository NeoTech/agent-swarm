// Client version reporting for issue #132, from SemVer 2.0.0 and Cloudflare SQLite storage docs.
import type { LogStorage } from "./log.js";
import { holdsToken } from "./token_rules.js";

export function clientVersion(value: unknown): string | null {
  if (typeof value !== "string" || value.length > 128 || holdsToken(value)) return null;
  const match =
    /^(0|[1-9]\d*)\.(0|[1-9]\d*)\.(0|[1-9]\d*)(?:-([0-9A-Za-z-]+(?:\.[0-9A-Za-z-]+)*))?(?:\+([0-9A-Za-z-]+(?:\.[0-9A-Za-z-]+)*))?$/.exec(
      value,
    );
  if (!match || match[4]?.split(".").some((id) => /^\d+$/.test(id) && id.length > 1 && id[0] === "0")) return null;
  return value;
}

export function userAgentVersion(header: string | null): string | null {
  return header?.startsWith("coor/") ? clientVersion(header.slice(5)) : null;
}

/** The request header of a stream with the version pin of its client (#532). */
export const PIN_HEADER = "X-Coor-Pinned-Version";

/** Read a version pin: a release `X.Y.Z`. Each other value gives null. Display only. */
export function pinnedVersion(value: unknown): string | null {
  const version = clientVersion(value);
  return version !== null && /^[\d.]+$/.test(version) ? version : null;
}

export class ClientVersions {
  constructor(private readonly storage: LogStorage) {
    storage.sql.exec("CREATE TABLE IF NOT EXISTS client_versions (agent TEXT PRIMARY KEY, version TEXT)");
  }
  get(agent: string): string | null {
    const row = this.storage.sql.exec("SELECT version FROM client_versions WHERE agent = ?", agent).toArray()[0];
    return typeof row?.["version"] === "string" ? row["version"] : null;
  }
  /** Return true only when the version changed. Equal reports do not write. */
  seen(agent: string, version: string | null): boolean {
    if (!agent || this.get(agent) === version) return false;
    this.storage.sql.exec(
      "INSERT INTO client_versions VALUES (?, ?) ON CONFLICT(agent) DO UPDATE SET version = excluded.version",
      agent,
      version,
    );
    return true;
  }
}
