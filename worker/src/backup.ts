// Consistent channel snapshots and empty-channel restore from issue #20; Cloudflare Durable Objects SQLite transaction API.

import {
  exportWorkflow,
  parseWorkflowState,
  restoreWorkflow,
  reviewsHeld,
  workflowIsEmpty,
} from "./backup_workflow.js";
import {
  PARTS_FORMAT,
  PART_BYTES,
  RestoreStaging,
  type Tail,
  exportTail,
  jsonBytes,
  logBytes,
  messageRun,
} from "./backup_parts.js";
import {
  BackupRefused,
  LEASE,
  LEASE_OPTIONAL,
  MESSAGE,
  MESSAGE_OPTIONAL,
  type Row,
  type Run,
  bad,
  checkMessages,
  exact,
  insertRows,
  isHolder,
  object,
  rows,
  stored,
  text,
  whole,
} from "./backup_rows.js";
import { parseSlotKey } from "./build_rules.js";
import { parseChannelName } from "./channel.js";
import type { LogStorage, MessageLog } from "./log.js";
import { CLOCK_SKEW_MS, MAX_COUNTER } from "./log_limits.js";
import { MAX_START_S, filePrNumber, parseTakeBody } from "./lease_rules.js";
import { BUILD_LIMIT_MS, MAX_LEASES, RETENTION_MS } from "./protocol.js";
import { legacyReviews } from "./workflow_service.js";

export const MAX_BACKUP_BYTES = 8 * 1024 * 1024;
/** The limit of a complete first part. It is a little lower, because the CLI refuses an answer of exactly 8 MiB. */
export const FIRST_PART_BYTES = MAX_BACKUP_BYTES - 1024;

/** Format 2 adds `workflow`, the queue state (NeoTech/agent-swarm#214). Restore still takes a format 1 snapshot. */
const FORMAT = 2;
const FIELDS = ["format", "channel", "exported_ms", "last_seq", "last_ts", "purged_through", "messages", "leases"];

interface Snapshot {
  /** Format 3 is the first part of a snapshot in parts (#630): it can have only the first messages. */
  format: 1 | 2 | 3;
  channel: string;
  exported_ms: number;
  last_seq: number;
  last_ts: number;
  purged_through: number;
  messages: Row[];
  leases: Row[];
  /** The `workflow_state` row: merge hold, queue rules and entries. Absent in format 1. */
  workflow?: Record<string, unknown>;
}

/** The answer of a restore. With `restored: false`, the broker waits for the part after the seq `after`. */
export type RestoreAnswer = { restored: true } | { restored: false; after: number };

/**
 * The liveness time of a restore: the export time, or `now` if the export time is later (clock skew). Each test
 * of what is live (two review holds) uses it. The upper time bounds of the rows use the export time instead: the
 * source broker clock wrote each row time, so a source clock ahead of `now` (at most 5 minutes) does not refuse
 * a snapshot with recent lease or queue activity (NeoTech/agent-swarm#224).
 */
function referenceTime(exported: number, now: number): number {
  return Math.min(exported, now);
}

function tooLarge(size: number): BackupRefused {
  return new BackupRefused(
    `the channel snapshot has at least ${size} bytes and the limit of one snapshot is ${MAX_BACKUP_BYTES} bytes; export it in parts (coor backup export of a CLI with the version of this broker)`,
    "backup_too_large",
  );
}

/** The refusal of a first part whose leases and queue state alone are over the limit. No export can hold them. */
function stateTooLarge(size: number): BackupRefused {
  return new BackupRefused(
    `the leases and the queue state alone have ${size} bytes and the limit of one backup part is ${FIRST_PART_BYTES} bytes; release leases that no agent uses, or take them with fewer modules, then export again`,
    "backup_too_large",
  );
}

/** Check a snapshot, or the first part of one. `run` says how far its messages go. */
function validate(value: unknown, channel: string, now: number): { snapshot: Snapshot; run: Run } {
  const input = object(value);
  const format = input["format"];
  if (format !== 1 && format !== FORMAT && format !== PARTS_FORMAT) return bad();
  exact(input, format === 1 ? FIELDS : [...FIELDS, "workflow"]);
  const parsed = parseChannelName(text(input["channel"]));
  const target = parseChannelName(channel);
  if (!parsed.ok || !target.ok || parsed.key !== target.key) return bad();
  const exported = whole(input["exported_ms"]);
  if (exported > now + CLOCK_SKEW_MS) return bad();
  // A snapshot can be dated up to 5 minutes after `now` (source clock ahead). Each upper time bound of a row is
  // checked against the export time, so a restore need not wait for the target clock to catch up (#224). The
  // liveness tests in `restore` stay at referenceTime.
  const last = whole(input["last_seq"]);
  const lastTs = whole(input["last_ts"]);
  const purged = whole(input["purged_through"]);
  if (purged > last || last > MAX_COUNTER || lastTs > exported + CLOCK_SKEW_MS) return bad();
  const run = checkMessages(input["messages"], purged, last, lastTs);
  // Only a snapshot in parts can stop before its last message.
  if (run.seq !== last && format !== PARTS_FORMAT) return bad();
  const leases = rows(input["leases"], LEASE, LEASE_OPTIONAL);
  if (leases.length > MAX_LEASES) return bad();
  const keys = new Set<string>(),
    ids = new Set<string>();
  for (const row of leases) {
    const key = text(row["key"]),
      id = text(row["lease_id"]);
    const modules = JSON.parse(text(row["modules"])) as unknown;
    const shape = { key, kind: row["kind"], modules, lane: row["lane"], pick: row["pick"] };
    if (keys.has(key) || ids.has(id) || !/^[a-zA-Z0-9_-]{1,100}$/.test(id) || !isHolder(text(row["holder"]), shape))
      return bad();
    keys.add(key);
    ids.add(id);
    const take = parseTakeBody(
      JSON.stringify({
        key,
        kind: row["kind"],
        modules,
        ...(row["pr"] === null ? {} : { pr: row["pr"] }),
        ...(row["branch"] === undefined || row["branch"] === null ? {} : { branch: row["branch"] }),
      }),
    );
    if (!take.ok) return bad();
    const taken = whole(row["taken_ms"]),
      expires = whole(row["expires_ms"]);
    if (taken > exported || expires < taken || expires > exported + 4 * 60 * 60_000 + 15 * 60_000) return bad();
    if (key === "review") {
      const hard = whole(row["hard_ms"]);
      if (hard > taken + 90 * 60_000 || expires > hard) return bad();
    } else if (parseSlotKey(key) !== null && row["hard_ms"] !== null) {
      // A build slot (NeoTech/agent-swarm#409). A lease from before the limit has no hard time.
      const hard = whole(row["hard_ms"]);
      if (hard > taken + BUILD_LIMIT_MS || expires > hard) return bad();
    } else if (row["hard_ms"] !== null) return bad();
    // The start limit of #589: only on a PR take, and the lease ends at it or before.
    const start = row["start_ms"] === undefined || row["start_ms"] === null ? null : whole(row["start_ms"]);
    if (start !== null && (filePrNumber(key) === null || expires > start || start > taken + MAX_START_S * 1000)) bad();
    if (row["pick"] !== null && !/^[A-Za-z0-9_-]{8,64}$/.test(text(row["pick"]))) return bad();
    if (row["lane"] !== null && !/^[a-z][a-z0-9_-]{0,63}$/.test(text(row["lane"]))) return bad();
  }
  const snapshot: Snapshot = {
    format,
    channel: parsed.display,
    exported_ms: exported,
    last_seq: last,
    last_ts: lastTs,
    purged_through: purged,
    messages: run.messages,
    leases,
    ...(format === 1 ? {} : { workflow: parseWorkflowState(input["workflow"], exported) }),
  };
  return { snapshot, run };
}

export class ChannelBackup {
  private readonly staging: RestoreStaging<Snapshot>;

  constructor(
    private readonly storage: LogStorage,
    private readonly log: MessageLog,
  ) {
    this.staging = new RestoreStaging(storage);
  }

  /** The channel at `now` with no message yet. Call it inside a transaction, after the purge. */
  private state(format: 2 | 3, channel: string, now: number): Snapshot {
    const num = (key: string): number =>
      Number(this.storage.sql.exec("SELECT num FROM meta WHERE key = ?", key).toArray()[0]?.["num"] ?? 0);
    return {
      format,
      channel: this.log.channelName() ?? channel,
      exported_ms: now,
      last_seq: this.log.lastSeq(),
      last_ts: num("last_ts"),
      purged_through: num("purged_through"),
      messages: [],
      // A lease with no branch has no branch field, so that the snapshot of a lease with no link stays as before.
      leases: (
        this.storage.sql
          .exec(`SELECT ${[...LEASE, ...LEASE_OPTIONAL].join(",")} FROM leases ORDER BY key`)
          .toArray() as Row[]
      ).map((row) => stored(row, LEASE_OPTIONAL)),
      // The merge hold and the queues: without them a restore frees the one-merge-per-base slot (#214, finding 5).
      workflow: exportWorkflow(this.storage),
    };
  }

  /** The complete channel in one snapshot, or the refusal `backup_too_large` with the size and the limit. */
  export(channel: string, now: number): Snapshot {
    return this.storage.transactionSync(() => {
      this.log.purge(now);
      // Count first: a log of many times the limit must not fill the memory of the channel object (#630).
      const least = logBytes(this.storage);
      if (least > MAX_BACKUP_BYTES) throw tooLarge(least);
      const snapshot = this.state(FORMAT, channel, now);
      snapshot.messages = messageRun(this.storage, snapshot.purged_through, snapshot.last_seq, Infinity);
      const size = jsonBytes(snapshot);
      if (size > MAX_BACKUP_BYTES) throw tooLarge(size);
      return snapshot;
    });
  }

  /**
   * One part of a snapshot (#630). `{}` asks for the first part: the sequence state, all leases and the queue state
   * from one transaction, and the first messages that fit beside them (none, if that state fills the part). A request
   * with `after` asks for the next messages.
   */
  exportPart(channel: string, value: unknown, now: number): Snapshot | Tail {
    const input = object(value);
    if (Object.keys(input).length > 0)
      return exportTail(this.storage, this.log.channelName() ?? channel, input, this.log.lastSeq());
    return this.storage.transactionSync(() => {
      this.log.purge(now);
      const first = this.state(PARTS_FORMAT, channel, now);
      const size = jsonBytes(first);
      // The leases can change between two requests, so they cannot go into a later part.
      if (size > FIRST_PART_BYTES) throw stateTooLarge(size);
      const budget = Math.min(PART_BYTES, FIRST_PART_BYTES - size);
      first.messages = messageRun(this.storage, first.purged_through, first.last_seq, budget, 0);
      return first;
    });
  }

  restore(value: unknown, channel: string, now: number): RestoreAnswer {
    const input = object(value);
    if (input["format"] === PARTS_FORMAT) {
      try {
        return this.storage.transactionSync(() => this.restorePart(input, channel, now));
      } catch (error) {
        // A refused part ends the restore: the channel stays empty, and no message stays in the staging tables.
        this.staging.clear();
        throw error;
      }
    }
    const { snapshot } = validate(value, channel, now);
    this.storage.transactionSync(() => {
      this.write(snapshot, now, () =>
        insertRows(this.storage, "messages", [...MESSAGE, ...MESSAGE_OPTIONAL], snapshot.messages),
      );
      // The channel is full now, so a restore in parts that was in progress cannot end. Do not keep its messages.
      this.staging.clear();
    });
    return { restored: true };
  }

  /** Keep one part. The last part writes the complete snapshot in the same transaction. */
  private restorePart(input: Record<string, unknown>, channel: string, now: number): RestoreAnswer {
    let head: Snapshot;
    let seq: number;
    if (Object.hasOwn(input, "after")) ({ head, seq } = this.staging.add(input));
    else {
      const first = validate(input, channel, now);
      this.requireEmpty();
      this.staging.begin(first.snapshot, first.run);
      head = first.snapshot;
      seq = first.run.seq;
    }
    if (seq < head.last_seq) return { restored: false, after: seq };
    this.write(head, now, () => this.staging.commit());
    this.staging.clear();
    return { restored: true };
  }

  private requireEmpty(): void {
    if (
      this.log.lastSeq() !== 0 ||
      this.log.channelName() !== null ||
      Number(this.storage.sql.exec("SELECT COUNT(*) AS n FROM leases").toArray()[0]?.["n"]) !== 0 ||
      !workflowIsEmpty(this.storage)
    )
      throw new BackupRefused("restore needs an empty channel; this channel has messages, leases or queue state");
  }

  /** Write a checked snapshot into the empty channel. Call it inside the restore transaction. */
  private write(snapshot: Snapshot, now: number, writeMessages: () => void): void {
    const sql = this.storage.sql;
    this.requireEmpty();
    writeMessages();
    insertRows(this.storage, "leases", [...LEASE, ...LEASE_OPTIONAL], snapshot.leases);
    for (const [key, value] of [
      ["last_seq", snapshot.last_seq],
      ["last_ts", snapshot.last_ts],
      ["purged_through", snapshot.purged_through],
    ] as const) {
      sql.exec(
        "INSERT INTO meta (key, num) VALUES (?, ?) ON CONFLICT(key) DO UPDATE SET num = excluded.num",
        key,
        value,
      );
    }
    // A format 1 snapshot has no queue state: the target keeps its empty queue and no merge hold.
    if (snapshot.workflow !== undefined) {
      restoreWorkflow(this.storage, snapshot.workflow);
      // A live legacy `review` lease stops the review reservations (channel_object.ts, workflow_desk.ts reserve):
      // the two never hold a review at once. A throw here rolls back each write of the restore. Both tests fall
      // with time, so a check at the reference time also covers `now` and each later time.
      const ref = referenceTime(snapshot.exported_ms, now);
      if (legacyReviews(this.storage, ref) && reviewsHeld(snapshot.workflow, ref)) bad();
    }
    sql.exec("INSERT INTO meta (key, txt) VALUES ('channel', ?)", snapshot.channel);
    // Restored leases keep their original broker times. Never give a stale lease a new life.
    this.log.purge(now);
    if (now - snapshot.exported_ms > RETENTION_MS)
      console.warn("coor: restored backup is older than message retention");
  }
}
