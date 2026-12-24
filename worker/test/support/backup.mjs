// Test support for channel backups: a channel on local SQLite, a log over the snapshot limit, and a snapshot cut into parts (issue #630).

import { randomUUID } from "node:crypto";
import { ChannelBackup } from "../../dist/backup.js";
import { emptyWorkflow, restoreWorkflow } from "../../dist/backup_workflow.js";
import { LeaseTable } from "../../dist/lease_table.js";
import { MessageLog } from "../../dist/log.js";
import { storage } from "./sqlite.mjs";

export function channel() {
  const db = storage();
  const log = new MessageLog(db);
  const leases = new LeaseTable(db, { ttlMs: 900_000, reviewLimitMs: 5_400_000 }, randomUUID);
  return { db, log, leases, backup: new ChannelBackup(db, log) };
}

export function append(log, name, n, now, body = `message ${n}`) {
  return log.append({ channel: name, from: "admin", to: "all", body, nonce: `backup-part-${n}` }, now);
}

/** A channel with 1100 messages of 8000 bytes (more than 8 MiB), one lease and a merge hold. */
export function largeChannel(name, now) {
  const large = channel();
  for (let n = 1; n <= 1100; n += 1) append(large.log, name, n, now, String(n).padEnd(8000, "x"));
  large.leases.take({ key: "issue:20", kind: "work", holder: "agent", modules: ["cli"], pr: null }, now);
  restoreWorkflow(large.db, { ...emptyWorkflow(), manual: { hold: true, reason: "release" } });
  return large;
}

/** Each part of an export, as the CLI asks for them. `between` runs after the first part. */
export function exportParts(backup, name, now, between = () => {}) {
  const parts = [backup.exportPart(name, {}, now)];
  between();
  const { last_seq, exported_ms, purged_through } = parts[0];
  // A first part can have no message: its leases and queue state can fill it.
  let after = parts[0].messages.at(-1)?.seq ?? purged_through;
  while (after < last_seq) {
    parts.push(backup.exportPart(name, { after, last_seq, exported_ms }, now + 1));
    after = parts.at(-1).messages.at(-1).seq;
  }
  return parts;
}

/** Cut a small format 2 snapshot into parts of one message. */
export function cut(snapshot) {
  const { channel: name, exported_ms, last_seq, messages } = structuredClone(snapshot);
  return messages.map((message, index) =>
    index === 0
      ? { ...structuredClone(snapshot), format: 3, messages: [message] }
      : { format: 3, channel: name, exported_ms, last_seq, after: message.seq - 1, messages: [message] },
  );
}
