// The stalled job rule of NeoTech/agent-swarm#420 (the model is the stalled session of #387): a registered job is stalled when its log did not grow for N minutes or when it ran past its limit; Cloudflare Durable Objects SQLite docs, broker clock only.
import { MAX_STALL_MIN, MIN_STALL_MIN } from "./agent_status.js";
import type { LogStorage, MessageLog } from "./log.js";
import { BROKER_AGENT, type Envelope, RETENTION_MS, type Result, refusalResponse, refuse } from "./protocol.js";
import { appendFirst, checkStorable } from "./stored_text.js";

/** The default stall limit of a job with a log, in minutes (the same as a watched session). */
export const DEFAULT_JOB_STALL_MIN = 20;
/** The largest time limit of a job, in minutes (7 days). */
export const MAX_JOB_LIMIT_MIN = 7 * 24 * 60;
/** The most running jobs of one owner. */
export const MAX_JOBS_PER_OWNER = 32;
/** The event name of the one notice to the owner of a stalled job. */
export const JOB_STALLED_EVENT = "job_stalled";

const NAME = /^[a-z0-9][a-z0-9._-]{0,63}$/;
const JOB_KEYS: Record<string, readonly string[]> = {
  job_start: ["op", "name", "stall_min", "limit_min"],
  job_progress: ["op", "name", "age_s"],
  job_end: ["op", "name"],
};
const MAX_PROGRESS_AGE_S = 24 * 60 * 60;

/** A validated job change. The owner is the agent of the token, never a field. */
export type JobInput =
  | { op: "job_start"; name: string; stall_min: number | null; limit_min: number | null }
  | { op: "job_progress"; name: string; age_s: number }
  | { op: "job_end"; name: string };

/** Why a job is stalled: its log did not grow, or it ran past its limit. */
export type JobReason = "no_growth" | "over_time";

/** One running job as the console and the presence route show it. */
export interface JobView {
  owner: string;
  name: string;
  started_at: string;
  /** The last growth of the log (the later of the report and the start); null for a job with no log. */
  progress_at: string | null;
  stall_min: number | null;
  limit_min: number | null;
  stalled: boolean;
  reason: JobReason | null;
}

const BAD = (message: string): Result<JobInput> => refuse(400, "bad_request", message);

/** Check a job change. `null` means that the body is not a job change (a status change). */
export function parseJobInput(value: unknown): Result<JobInput> | null {
  if (typeof value !== "object" || value === null || Array.isArray(value)) return null;
  const record = value as Record<string, unknown>;
  const op = record["op"];
  if (typeof op !== "string" || !Object.hasOwn(JOB_KEYS, op)) return null;
  const allowed = JOB_KEYS[op] ?? [];
  if (Object.keys(record).some((key) => !allowed.includes(key))) return BAD(`${op} takes ${allowed.join(", ")} only`);
  const name = record["name"];
  if (typeof name !== "string" || !NAME.test(name))
    return BAD("name must be 1 to 64 characters: a to z, 0 to 9, dot, underscore, hyphen");
  if (op === "job_end") return { ok: true, value: { op, name } };
  if (op === "job_progress") {
    const age = record["age_s"];
    if (typeof age !== "number" || !Number.isInteger(age) || age < 0 || age > MAX_PROGRESS_AGE_S)
      return BAD("age_s must be a whole number of seconds from 0 to 86400");
    return { ok: true, value: { op, name, age_s: age } };
  }
  const stall = record["stall_min"] ?? null;
  const limit = record["limit_min"] ?? null;
  const whole = (value: unknown, min: number, max: number): value is number =>
    typeof value === "number" && Number.isInteger(value) && value >= min && value <= max;
  if (stall !== null && !whole(stall, MIN_STALL_MIN, MAX_STALL_MIN))
    return BAD(`stall_min must be a whole number of minutes from ${MIN_STALL_MIN} to ${MAX_STALL_MIN}`);
  if (limit !== null && !whole(limit, 1, MAX_JOB_LIMIT_MIN))
    return BAD(`limit_min must be a whole number of minutes from 1 to ${MAX_JOB_LIMIT_MIN}`);
  if (stall === null && limit === null) return BAD("a job needs stall_min (a log to watch), limit_min, or both");
  return { ok: true, value: { op: "job_start", name, stall_min: stall, limit_min: limit } };
}

/** One stored row as the console shows it. Only the broker clock decides on stalled. */
export function jobView(row: Record<string, unknown>, now: number): JobView {
  const started = Number(row["started_ms"]);
  const stall = typeof row["stall_min"] === "number" ? row["stall_min"] : null;
  const limit = typeof row["limit_min"] === "number" ? row["limit_min"] : null;
  const reported = typeof row["progress_ms"] === "number" ? row["progress_ms"] : 0;
  const progress = Math.max(reported, started);
  // The time of each trigger; a trigger is on when the broker time is past it.
  const stallAt = stall === null ? null : progress + stall * 60_000;
  const limitAt = limit === null ? null : started + limit * 60_000;
  const triggers: { at: number | null; reason: JobReason }[] = [
    { at: stallAt, reason: "no_growth" },
    { at: limitAt, reason: "over_time" },
  ];
  const on = triggers
    .filter((trigger): trigger is { at: number; reason: JobReason } => trigger.at !== null && now > trigger.at)
    .sort((a, b) => a.at - b.at)[0];
  return {
    owner: String(row["owner"]),
    name: String(row["name"]),
    started_at: new Date(started).toISOString(),
    progress_at: stall === null ? null : new Date(progress).toISOString(),
    stall_min: stall,
    limit_min: limit,
    stalled: on !== undefined,
    reason: on?.reason ?? null,
  };
}

type NoticeView = Pick<JobView, "owner" | "name" | "stall_min" | "limit_min" | "reason">;

const noticeReason = (view: NoticeView): string =>
  view.reason === "over_time"
    ? `it ran past its limit of ${view.limit_min ?? 0} minutes`
    : `its log did not grow for ${view.stall_min ?? 0} minutes`;

/** The one line of the notice to the owner. It has no path: a log path stays on the host. */
export function noticeBody(view: NoticeView): string {
  return `the job ${view.name} of ${view.owner} is stalled: ${noticeReason(view)}`;
}

/** The job table of one channel. One row for each running job: the key is the owner and the name. */
export class JobTable {
  constructor(private readonly storage: LogStorage) {
    storage.sql.exec(
      "CREATE TABLE IF NOT EXISTS jobs (owner TEXT NOT NULL, name TEXT NOT NULL, started_ms INTEGER NOT NULL, stall_min INTEGER, limit_min INTEGER, progress_ms INTEGER, notified_ms INTEGER, PRIMARY KEY (owner, name))",
    );
  }

  /** Delete a job that nobody ended for the retention time. */
  purge(now: number): void {
    this.storage.sql.exec("DELETE FROM jobs WHERE started_ms < ?", now - RETENTION_MS);
  }

  /** Each running job, oldest first. */
  views(now: number): JobView[] {
    const rows = this.storage.sql
      .exec("SELECT * FROM jobs WHERE started_ms >= ? ORDER BY started_ms, owner, name", now - RETENTION_MS)
      .toArray();
    return rows.map((row) => jobView(row, now));
  }

  /** The time of the next trigger of a job without a notice, or null. The alarm runs one millisecond after it. */
  nextDeadline(): number | null {
    const rows = this.storage.sql.exec("SELECT * FROM jobs WHERE notified_ms IS NULL").toArray();
    const times = rows.flatMap((row) => {
      const started = Number(row["started_ms"]);
      const progress = Math.max(typeof row["progress_ms"] === "number" ? row["progress_ms"] : 0, started);
      const stall = typeof row["stall_min"] === "number" ? progress + row["stall_min"] * 60_000 : null;
      const limit = typeof row["limit_min"] === "number" ? started + row["limit_min"] * 60_000 : null;
      return [stall, limit].filter((time): time is number => time !== null);
    });
    return times.length === 0 ? null : Math.min(...times) + 1;
  }

  /**
   * Mark each stalled job without a notice as noticed, and give the notices. A job gets one notice for one run:
   * the mark is set in the same transaction as the caller writes the message, so a retry or a second tick sends none.
   */
  takeNotices(now: number): JobView[] {
    const fresh = this.storage.sql.exec("SELECT * FROM jobs WHERE notified_ms IS NULL").toArray();
    const stalled = fresh.map((row) => jobView(row, now)).filter((view) => view.stalled);
    for (const view of stalled)
      this.storage.sql.exec(
        "UPDATE jobs SET notified_ms = ? WHERE owner = ? AND name = ? AND notified_ms IS NULL",
        now,
        view.owner,
        view.name,
      );
    return stalled;
  }

  /** Change one job of the caller. */
  serve(owner: string, input: JobInput, now: number): Response {
    const sql = this.storage.sql;
    const find = () => sql.exec("SELECT * FROM jobs WHERE owner = ? AND name = ?", owner, input.name).toArray()[0];
    if (input.op === "job_progress") {
      // The monitor sends an age, never a time: the broker clock gives the progress time.
      const row = find();
      const watched = row !== undefined && row["stall_min"] !== null;
      if (watched) {
        const at = now - input.age_s * 1000;
        const old = typeof row["progress_ms"] === "number" ? row["progress_ms"] : 0;
        if (at > old) sql.exec("UPDATE jobs SET progress_ms = ? WHERE owner = ? AND name = ?", at, owner, input.name);
      }
      const after = find();
      return Response.json({ applied: watched, job: after === undefined ? null : jobView(after, now) });
    }
    if (input.op === "job_end") {
      const ended = find() !== undefined;
      sql.exec("DELETE FROM jobs WHERE owner = ? AND name = ?", owner, input.name);
      return Response.json({ ended });
    }
    // The name is checked in the form in which each notice stores it. A name that an older broker stored can fail
    // this check, so only a start has it: such a job still takes its progress and its end.
    for (const reason of ["no_growth", "over_time"] as const) checkStorable(noticeBody({ ...input, owner, reason }));
    const count = Number(sql.exec("SELECT COUNT(*) AS n FROM jobs WHERE owner = ?", owner).toArray()[0]?.["n"] ?? 0);
    if (find() === undefined && count >= MAX_JOBS_PER_OWNER)
      return refusalResponse({
        status: 413,
        code: "too_large",
        message: `an agent can have ${MAX_JOBS_PER_OWNER} running jobs: end one first`,
      });
    // A new start of the same name replaces the old run: the times and the notice start again.
    sql.exec(
      "INSERT INTO jobs (owner, name, started_ms, stall_min, limit_min, progress_ms, notified_ms) VALUES (?, ?, ?, ?, ?, NULL, NULL) ON CONFLICT(owner, name) DO UPDATE SET started_ms = excluded.started_ms, stall_min = excluded.stall_min, limit_min = excluded.limit_min, progress_ms = NULL, notified_ms = NULL",
      owner,
      input.name,
      now,
      input.stall_min,
      input.limit_min,
    );
    const row = find();
    return Response.json({ job: row === undefined ? null : jobView(row, now) });
  }
}

/**
 * One notice to the owner of each job that became stalled. The mark and the message are one transaction,
 * so a job gets one notice for one run, however often this runs. A name that the log does not store is left out of
 * the notice of its own job, and each other job gets its notice. The caller sends the messages to the readers.
 */
export function appendJobNotices(storage: LogStorage, log: MessageLog, jobs: JobTable, now: number): Envelope[] {
  const channel = log.channelName();
  if (channel === null) return [];
  return storage.transactionSync(() =>
    jobs.takeNotices(now).flatMap((view) => {
      const forms = [noticeBody(view), `a job of ${view.owner} is stalled: ${noticeReason(view)}`].map((body) => ({
        channel,
        from: BROKER_AGENT,
        to: view.owner,
        body,
        nonce: null,
        kind: "event" as const,
        event: JOB_STALLED_EVENT,
      }));
      return appendFirst(log, forms, now) ?? [];
    }),
  );
}
