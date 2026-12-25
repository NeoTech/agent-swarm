// Consistent channel snapshots and empty-channel restore from issue #20; Cloudflare Durable Objects SQLite transaction API.

import {
  exportWorkflow,
  parseWorkflowState,
  restoreWorkflow,
  reviewsHeld,
  workflowIsEmpty,
} from "./backup_workflow.js";
import { isBridgeHolder, isBridgeLease } from "./bridge_rules.js";
import { parseSlotKey } from "./build_rules.js";
import { githubLogin } from "./github_login.js";
import { parseChannelName } from "./channel.js";
import type { LogStorage, MessageLog } from "./log.js";
import { CLOCK_SKEW_MS, MAX_COUNTER } from "./log_limits.js";
import { MAX_START_S, filePrNumber, keyFamily, parseTakeBody } from "./lease_rules.js";
import { BUILD_LIMIT_MS, MAX_LEASES, RETENTION_MS } from "./protocol.js";
import { holdsToken, isReason } from "./token_rules.js";
import { isAgentId, isSenderId, isWellFormed, parseSendBody } from "./validate.js";
import { legacyReviews } from "./workflow_service.js";
import { UPDATE_COMMAND, isAuthority, isUpdateTarget } from "./update_order.js";

type Cell = string | number | null;
type Row = Record<string, Cell>;
const MESSAGE = ["seq", "ts_ms", "sender", "recipient", "body", "nonce", "kind", "extra"];
/** A message column that a snapshot has only when it is set: a snapshot of an older broker has no kind_v (NeoTech/agent-swarm#516). */
const MESSAGE_OPTIONAL = ["kind_v"];
const LEASE = [
  "key",
  "kind",
  "holder",
  "lease_id",
  "modules",
  "pr",
  "taken_ms",
  "expires_ms",
  "hard_ms",
  "lane",
  "pick",
];
/** Lease columns that a snapshot has only when set: an older broker has no branch (#188) and no start limit (#589). */
const LEASE_OPTIONAL = ["branch", "start_ms"];
export const MAX_BACKUP_BYTES = 8 * 1024 * 1024;

/** Format 2 adds `workflow`, the queue state (NeoTech/agent-swarm#214). Restore still takes a format 1 snapshot. */
const FORMAT = 2;
const FIELDS = ["format", "channel", "exported_ms", "last_seq", "last_ts", "purged_through", "messages", "leases"];

interface Snapshot {
  format: 1 | 2;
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

/**
 * A lease holder: a `coor` agent, or a `github:<login>` holder of the bridge on a lease of the bridge form
 * (`isBridgeLease`, docs/protocol.md section 24). NeoTech/agent-swarm#214, finding 1 and review of PR 217.
 */
function isHolder(value: string, lease: Parameters<typeof isBridgeLease>[0]): boolean {
  return isAgentId(value) || (isBridgeHolder(value) && isBridgeLease(lease));
}

/**
 * The liveness time of a restore: the export time, or `now` if the export time is later (clock skew). Each test
 * of what is live (two review holds) uses it. The upper time bounds of the rows use the export time instead: the
 * source broker clock wrote each row time, so a source clock ahead of `now` (at most 5 minutes) does not refuse
 * a snapshot with recent lease or queue activity (NeoTech/agent-swarm#224).
 */
function referenceTime(exported: number, now: number): number {
  return Math.min(exported, now);
}

function bad(): never {
  throw new Error("invalid channel backup");
}
function object(value: unknown): Record<string, unknown> {
  if (typeof value !== "object" || value === null || Array.isArray(value)) return bad();
  return value as Record<string, unknown>;
}
function whole(value: unknown): number {
  if (typeof value !== "number" || !Number.isSafeInteger(value) || value < 0) return bad();
  return value;
}
function text(value: unknown): string {
  if (typeof value !== "string" || !isWellFormed(value) || holdsToken(value)) return bad();
  return value;
}
function exact(row: Record<string, unknown>, keys: string[]): void {
  if (Object.keys(row).length !== keys.length || !keys.every((k) => Object.hasOwn(row, k))) bad();
}
function rows(value: unknown, fields: string[], optional: string[] = []): Row[] {
  if (!Array.isArray(value)) return bad();
  return value.map((item: unknown) => {
    const row = object(item);
    exact(row, [...fields, ...optional.filter((k) => Object.hasOwn(row, k))]);
    for (const value of Object.values(row)) {
      if (typeof value === "string") text(value);
      else if (value !== null) whole(value);
    }
    return row as Row;
  });
}

function validate(value: unknown, channel: string, now: number): Snapshot {
  const input = object(value);
  const format = input["format"];
  if (format !== 1 && format !== FORMAT) return bad();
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
  const messages = rows(input["messages"], MESSAGE, MESSAGE_OPTIONAL);
  let previous = purged;
  let previousTime = 0;
  const nonces = new Set<string>();
  for (const row of messages) {
    const seq = whole(row["seq"]),
      time = whole(row["ts_ms"]);
    if (seq !== previous + 1 || seq > last || time < previousTime || time > lastTs) return bad();
    const sender = text(row["sender"]);
    if (!isSenderId(sender)) return bad();
    const nonce = row["nonce"];
    const send = parseSendBody(
      JSON.stringify({ to: row["recipient"], body: row["body"], kind: "msg", nonce: nonce ?? "backup-check" }),
    );
    if (!send.ok) return bad();
    if (nonce !== null) {
      const key = JSON.stringify([sender, nonce]);
      if (nonces.has(key)) return bad();
      nonces.add(key);
    }
    if (row["kind_v"] !== undefined && whole(row["kind_v"]) < 1) return bad();
    const kind = row["kind"];
    if (kind === "msg" || kind === "command" || kind === "ack") {
      if (nonce === null) return bad();
      const details = row["extra"] === null ? {} : object(JSON.parse(text(row["extra"])) as unknown);
      const legacy = Object.hasOwn(details, "github_id");
      if (kind === "ack" && (legacy || details["reply_to"] === undefined)) return bad();
      const operator = legacy ? details : details["operator"];
      if (operator !== undefined) {
        const checked = object(operator);
        exact(checked, ["github_id", "login"]);
        if (whole(checked["github_id"]) === 0 || !githubLogin(checked["login"])) return bad();
      }
      if (
        !legacy &&
        Object.keys(details).some(
          (key) => !["operator", "command", "authority", "human", "notify", "reply_to"].includes(key),
        )
      )
        return bad();
      // Only an update order has the broker authority stamp (#274).
      if (!legacy && details["authority"] !== undefined) {
        const order = details["command"] as { cmd?: unknown; args?: unknown } | undefined;
        if (
          kind !== "command" ||
          order?.cmd !== UPDATE_COMMAND ||
          !Array.isArray(order.args) ||
          !order.args.every((arg): arg is string => typeof arg === "string") ||
          !isUpdateTarget(order.args) ||
          !isAuthority(details["authority"])
        )
          return bad();
      }
      // The log keeps only `notify: true` (NeoTech/agent-swarm#228).
      if (!legacy && details["notify"] !== undefined && details["notify"] !== true) return bad();
      const checked = parseSendBody(
        JSON.stringify({
          to: row["recipient"],
          body: row["body"],
          nonce,
          kind,
          ...(!legacy && details["command"] !== undefined ? { command: details["command"] } : {}),
          ...(!legacy && details["human"] !== undefined ? { human: details["human"] } : {}),
          ...(!legacy && details["notify"] !== undefined ? { notify: details["notify"] } : {}),
          ...(!legacy && details["reply_to"] !== undefined ? { reply_to: details["reply_to"] } : {}),
        }),
      );
      if (!checked.ok) return bad();
    } else if (kind === "event") {
      if (!/^[a-z][a-z0-9_]*$/.test(text(row["extra"]))) return bad();
    } else if (kind === "lease") {
      const lease = object(JSON.parse(text(row["extra"])) as unknown);
      if (
        !["take", "release", "expire"].includes(text(lease["op"])) ||
        !isHolder(text(lease["holder"]), lease as Parameters<typeof isBridgeLease>[0])
      )
        return bad();
      const take = parseTakeBody(
        JSON.stringify({
          key: lease["key"],
          kind: lease["kind"],
          modules: lease["modules"],
          ...(lease["pr"] === undefined ? {} : { pr: lease["pr"] }),
          ...(lease["branch"] === undefined ? {} : { branch: lease["branch"] }),
        }),
      );
      if (!take.ok) return bad();
      const fields = ["op", "key", "kind", "holder", "lease_id", "modules", "expires_at", "overlap"];
      if (lease["pr"] !== undefined) fields.push("pr");
      if (lease["branch"] !== undefined) fields.push("branch");
      if (lease["lane"] !== undefined) fields.push("lane");
      // A release event can have a reason (issue #264).
      if (lease["reason"] !== undefined) fields.push("reason");
      // Lease events from #82 also carry the take time and the hard limit.
      if (lease["taken_at"] !== undefined) fields.push("taken_at");
      if (lease["hard_limit"] !== undefined) fields.push("hard_limit");
      if (lease["start_limit"] !== undefined) fields.push("start_limit"); // #589
      exact(lease, fields);
      const time = (field: unknown): boolean => Number.isFinite(Date.parse(text(field)));
      if (
        !/^[A-Za-z0-9_-]{1,100}$/.test(text(lease["lease_id"])) ||
        !time(lease["expires_at"]) ||
        (lease["taken_at"] !== undefined && !time(lease["taken_at"])) ||
        (lease["hard_limit"] !== undefined && lease["hard_limit"] !== null && !time(lease["hard_limit"])) ||
        (lease["start_limit"] !== undefined && !time(lease["start_limit"]))
      )
        return bad();
      const overlap = lease["overlap"];
      if (
        !Array.isArray(overlap) ||
        overlap.length > MAX_LEASES ||
        !overlap.every((key: unknown) => keyFamily(text(key)) !== null)
      )
        return bad();
      const modules: unknown = lease["modules"];
      if (!Array.isArray(modules) || !modules.every((path: unknown) => typeof path === "string" && !holdsToken(path)))
        return bad();
      if (lease["lane"] !== undefined && !/^[a-z][a-z0-9-]{0,31}$/.test(text(lease["lane"]))) return bad();
      if (lease["reason"] !== undefined && (lease["op"] !== "release" || !isReason(lease["reason"]))) return bad();
    } else return bad();
    previous = seq;
    previousTime = time;
  }
  if (previous !== last) return bad();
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
  return {
    format,
    channel: parsed.display,
    exported_ms: exported,
    last_seq: last,
    last_ts: lastTs,
    purged_through: purged,
    messages,
    leases,
    ...(format === 1 ? {} : { workflow: parseWorkflowState(input["workflow"], exported) }),
  };
}

export class ChannelBackup {
  constructor(
    private readonly storage: LogStorage,
    private readonly log: MessageLog,
  ) {}

  export(channel: string, now: number): Snapshot {
    return this.storage.transactionSync(() => {
      this.log.purge(now);
      const num = (key: string): number =>
        Number(this.storage.sql.exec("SELECT num FROM meta WHERE key = ?", key).toArray()[0]?.["num"] ?? 0);
      const snapshot: Snapshot = {
        format: FORMAT,
        channel: this.log.channelName() ?? channel,
        exported_ms: now,
        last_seq: this.log.lastSeq(),
        last_ts: num("last_ts"),
        purged_through: num("purged_through"),
        // A message with no kind_v (written before #516) has no kind_v field, so that its snapshot stays as before.
        messages: (
          this.storage.sql
            .exec(`SELECT ${[...MESSAGE, ...MESSAGE_OPTIONAL].join(",")} FROM messages ORDER BY seq`)
            .toArray() as Row[]
        ).map((row) =>
          Object.fromEntries(Object.entries(row).filter(([k, v]) => !MESSAGE_OPTIONAL.includes(k) || v !== null)),
        ),
        // A lease with no branch has no branch field, so that the snapshot of a lease with no link stays as before.
        leases: (
          this.storage.sql
            .exec(`SELECT ${[...LEASE, ...LEASE_OPTIONAL].join(",")} FROM leases ORDER BY key`)
            .toArray() as Row[]
        ).map((row) =>
          Object.fromEntries(Object.entries(row).filter(([k, v]) => !LEASE_OPTIONAL.includes(k) || v !== null)),
        ),
        // The merge hold and the queues: without them a restore frees the one-merge-per-base slot (#214, finding 5).
        workflow: exportWorkflow(this.storage),
      };
      if (new TextEncoder().encode(JSON.stringify(snapshot)).length > MAX_BACKUP_BYTES)
        throw new Error("channel backup exceeds the export limit");
      return snapshot;
    });
  }

  restore(value: unknown, channel: string, now: number): void {
    const snapshot = validate(value, channel, now);
    this.storage.transactionSync(() => {
      const sql = this.storage.sql;
      if (
        this.log.lastSeq() !== 0 ||
        this.log.channelName() !== null ||
        Number(sql.exec("SELECT COUNT(*) AS n FROM leases").toArray()[0]?.["n"]) !== 0 ||
        !workflowIsEmpty(this.storage)
      )
        throw new Error("restore needs an empty channel");
      for (const row of snapshot.messages) {
        const columns = [...MESSAGE, ...MESSAGE_OPTIONAL];
        sql.exec(
          `INSERT INTO messages (${columns.join(",")}) VALUES (${columns.map(() => "?").join(",")})`,
          ...columns.map((k) => row[k] ?? null),
        );
      }
      for (const row of snapshot.leases) {
        const columns = [...LEASE, ...LEASE_OPTIONAL];
        sql.exec(
          `INSERT INTO leases (${columns.join(",")}) VALUES (${columns.map(() => "?").join(",")})`,
          ...columns.map((k) => row[k] ?? null),
        );
      }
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
    });
  }
}
