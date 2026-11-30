// Durable Object alarm scheduling for retained messages, lease expiry, review reservations and GitHub retries; Cloudflare alarms API.
import type { LeaseDesk } from "./lease_desk.js";
import type { MessageLog } from "./log.js";
import type { GitHubMirror } from "./github_mirror.js";
import type { WorkflowDesk } from "./workflow_desk.js";
import { RETENTION_MS } from "./protocol.js";
export async function scheduleChannelAlarm(
  storage: DurableObjectStorage,
  log: MessageLog,
  desk: LeaseDesk,
  queue: WorkflowDesk,
  mirror: GitHubMirror | undefined,
  notBefore: number,
  replace: boolean,
): Promise<void> {
  try {
    const oldest = log.oldestTs(),
      expiry = desk.nextExpiry();
    const times = [
      oldest === null ? null : oldest + RETENTION_MS + 1,
      expiry === null ? null : expiry + 1,
      queue.nextExpiry(),
      mirror?.nextAlarm(Date.now()) ?? null,
    ].filter((time): time is number => time !== null);
    if (times.length === 0) return;
    const wanted = Math.max(Math.min(...times), notBefore),
      current = await storage.getAlarm();
    if (replace || current === null || wanted < current) await storage.setAlarm(wanted);
  } catch (error) {
    console.error("coor: the alarm was not set:", error instanceof Error ? error.name : "unknown error");
  }
}
