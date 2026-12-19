// Durable Object alarm scheduling and alarm work for retained messages, lease expiry, review reservations; Cloudflare alarms API.
import type { ConsoleDesk } from "./console_desk.js";
import type { LeaseDesk } from "./lease_desk.js";
import type { LogStorage, MessageLog } from "./log.js";
import type { WorkflowDesk } from "./workflow_desk.js";
import { type Envelope, RETENTION_MS } from "./protocol.js";
import type { RunnerService } from "./runner_service.js";
import { describe } from "./socket_output.js";
import { queueTick } from "./workflow_service.js";

/**
 * The work of one alarm: retention, lease expiry and the queue tick. Each
 * step runs also when an earlier one fails. Returns true if a step failed.
 */
export function runAlarmWork(
  storage: LogStorage,
  log: MessageLog,
  desk: LeaseDesk,
  workflow: WorkflowDesk,
  consoleDesk: ConsoleDesk,
  now: number,
  publish: (message: Envelope) => void,
  runners?: RunnerService,
): boolean {
  let failed = false;
  try {
    runners?.expire(now, publish);
  } catch (error) {
    failed = true;
    console.error("coor: the runner secret expiry failed:", describe(error));
  }
  try {
    consoleDesk.purge(now);
    const deleted = log.purge(now);
    if (deleted > 0) console.log(`coor: retention deleted ${deleted} messages`);
  } catch (error) {
    failed = true;
    console.error("coor: retention failed:", describe(error));
  }
  try {
    for (const message of desk.expire(now)) publish(message);
  } catch (error) {
    failed = true;
    console.error("coor: the lease expiry failed:", describe(error));
  }
  try {
    // Issue #420: one notice to the owner of each job that became stalled.
    for (const message of consoleDesk.jobNotices(now)) publish(message);
  } catch (error) {
    failed = true;
    console.error("coor: the job stall notice failed:", describe(error));
  }
  try {
    for (const message of queueTick(storage, log, workflow, now)) publish(message);
  } catch {
    failed = true;
    console.error("coor: queue alarm failed");
  }
  return failed;
}
export async function scheduleChannelAlarm(
  storage: DurableObjectStorage,
  log: MessageLog,
  desk: LeaseDesk,
  queue: WorkflowDesk,
  notBefore: number,
  replace: boolean,
  ...others: (number | null)[]
): Promise<void> {
  try {
    const oldest = log.oldestTs(),
      expiry = desk.nextExpiry();
    const times = [
      oldest === null ? null : oldest + RETENTION_MS + 1,
      expiry === null ? null : expiry + 1,
      queue.nextExpiry(),
      ...others,
    ].filter((time): time is number => time !== null);
    if (times.length === 0) return;
    const wanted = Math.max(Math.min(...times), notBefore),
      current = await storage.getAlarm();
    if (replace || current === null || wanted < current) await storage.setAlarm(wanted);
  } catch (error) {
    console.error("coor: the alarm was not set:", error instanceof Error ? error.name : "unknown error");
  }
}
