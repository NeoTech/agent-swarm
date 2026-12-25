// The stored `file:` lease keys by their text form, for the conflicts of the lease table (NeoTech/agent-swarm#659; docs/protocol.md, section 7); Cloudflare Durable Objects SQLite storage API docs.

import { parseSlotKey } from "./build_rules.js";
import { keyForm } from "./file_key.js";
import type { LogStorage } from "./log.js";

/** The stored keys of each form (`keyForm`). */
export type FileForms = ReadonlyMap<string, readonly string[]>;

/**
 * The `file:` keys of the agents other than `holder`, with no build slot. This reads and converts each key, so a
 * heartbeat calls it one time, not for each lease.
 */
export function fileForms(sql: LogStorage["sql"], holder: string): FileForms {
  const forms = new Map<string, string[]>();
  const query = "SELECT key FROM leases WHERE holder <> ? AND key LIKE 'file:%'";
  for (const row of sql.exec(query, holder).toArray()) {
    const key = String(row["key"]);
    if (parseSlotKey(key) !== null) continue;
    const form = keyForm(key);
    const same = forms.get(form);
    if (same === undefined) forms.set(form, [key]);
    else same.push(key);
  }
  return forms;
}
