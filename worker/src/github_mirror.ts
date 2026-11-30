// Lease claim outbox and drift checks using the GitHub REST API for issues, labels and issue comments.

import { reconcileRecovery } from "./reconcile.js";
import { GitHubApi, GitHubHttpError, appOptions } from "./github_api.js";
import { GitHubCache } from "./github_cache.js";
import { type GitHubEnv, githubRepo, positiveInt, record } from "./github_webhook.js";
import type { LogStorage, MessageLog } from "./log.js";
import { BROKER_AGENT, type Envelope } from "./protocol.js";

const HOUR = 60 * 60 * 1000;
const RETRY_MS = 30_000;
const START_MS = 1000;
const EVENT = "github_claim_drift";

interface Claim {
  id: string;
  issue: number;
  holder: string;
  taken: number;
}

function claim(row: Record<string, unknown>): Claim {
  return {
    id: String(row["id"]),
    issue: Number(row["issue"]),
    holder: String(row["holder"]),
    taken: Number(row["taken"]),
  };
}

function claimText(item: Claim): string {
  const when = new Date(item.taken).toISOString();
  return `claimed: ${item.holder} · ${when} · branch pending · plan: work on issue #${item.issue}\n\n<!-- coor lease ${item.id} -->`;
}

export interface GitHubParts {
  cache: GitHubCache | undefined;
  mirror: GitHubMirror | undefined;
}

/** The issue cache and the claim mirror exist only in the channel of the configured repository. */
export function githubParts(storage: LogStorage, env: GitHubEnv, isChannel: (repo: string) => boolean): GitHubParts {
  const repo = githubRepo(env);
  if (repo === null || !isChannel(repo)) return { cache: undefined, mirror: undefined };
  const app = appOptions(env);
  const mirror = app === null ? undefined : new GitHubMirror(storage, new GitHubApi(repo, app), repo);
  return { cache: new GitHubCache(storage), mirror };
}

export class GitHubMirror {
  private driftAt = 0;

  constructor(
    private readonly storage: LogStorage,
    private readonly api: GitHubApi,
    private readonly repo: string,
  ) {
    storage.sql.exec(
      `CREATE TABLE IF NOT EXISTS github_claims (
        id TEXT PRIMARY KEY, seq INTEGER NOT NULL, issue INTEGER NOT NULL, holder TEXT NOT NULL,
        taken INTEGER NOT NULL, active INTEGER NOT NULL, started INTEGER NOT NULL DEFAULT 0,
        label_intent INTEGER NOT NULL DEFAULT 0, done INTEGER NOT NULL DEFAULT 0, next_try INTEGER NOT NULL DEFAULT 0
      )`,
    );
    storage.sql.exec("CREATE TABLE IF NOT EXISTS github_drift (id TEXT PRIMARY KEY)");
    storage.sql.exec("CREATE INDEX IF NOT EXISTS github_claims_issue ON github_claims (issue, seq)");
    const saved = storage.sql.exec("SELECT num FROM meta WHERE key = 'github_drift_at'").toArray()[0];
    this.driftAt = Number(saved?.["num"] ?? 0);
  }

  // Called from the transaction that writes the lease and its log entry.
  change(message: Envelope): void {
    const lease = message.lease;
    if (lease === undefined || (lease.kind !== "work" && lease.kind !== "research")) return;
    if (lease.op === "take") {
      this.storage.sql.exec(
        "INSERT INTO github_claims (id, seq, issue, holder, taken, active) VALUES (?, ?, ?, ?, ?, 1)",
        lease.lease_id,
        message.seq,
        Number(lease.key.slice("issue:".length)),
        lease.holder,
        Date.parse(message.ts),
      );
    } else {
      this.storage.sql.exec("UPDATE github_claims SET active = 0, next_try = 0 WHERE id = ?", lease.lease_id);
    }
  }

  private paused(): boolean {
    // Unit tests can construct the mirror without the operations module.
    const table = this.storage.sql
      .exec("SELECT name FROM sqlite_master WHERE type = 'table' AND name = 'outages'")
      .toArray();
    return table.length > 0 && this.storage.sql.exec("SELECT id FROM outages WHERE ended IS NULL").toArray().length > 0;
  }

  // Wait for earlier work on the same issue. A failure on one issue does not hold the others.
  private firstPending(): Record<string, unknown>[] {
    return this.storage.sql
      .exec(
        `SELECT c.* FROM github_claims AS c
       WHERE (c.active = 0 OR c.done = 0) AND NOT EXISTS (
         SELECT 1 FROM github_claims AS prior WHERE prior.issue = c.issue AND prior.seq < c.seq
         AND (prior.active = 0 OR prior.done = 0)
       )
       ORDER BY c.next_try, c.seq LIMIT 10`,
      )
      .toArray();
  }

  nextAlarm(now: number): number {
    const drift = Math.max(now + START_MS, this.driftAt);
    const first = this.firstPending()[0];
    return first === undefined ? drift : Math.min(drift, Math.max(now + START_MS, Number(first["next_try"])));
  }

  private state(id: string): Record<string, unknown> | undefined {
    return this.storage.sql
      .exec("SELECT active, started, label_intent FROM github_claims WHERE id = ?", id)
      .toArray()[0];
  }

  private async findComment(item: Claim): Promise<number | null> {
    const suffix = `\n\n<!-- coor lease ${item.id} -->`;
    for await (const comment of this.api.items(`/${item.issue}/comments`, true)) {
      if (
        typeof comment["body"] === "string" &&
        comment["body"].endsWith(suffix) &&
        record(comment["performed_via_github_app"])?.["id"] === this.api.appId &&
        positiveInt(comment["id"])
      ) {
        return comment["id"];
      }
    }
    return null;
  }

  private async publish(item: Claim): Promise<void> {
    if (this.paused()) return;
    const path = `/${item.issue}`;
    const response = await this.api.issue(path);
    if (!response.ok) {
      await response.body?.cancel();
      return;
    }
    const issue = record(await response.json());
    if (issue === null || !Array.isArray(issue["labels"])) throw new Error("bad GitHub issue");
    const current = this.state(item.id);
    if (current?.["active"] !== 1 || issue["state"] !== "open" || issue["pull_request"] !== undefined) return;
    const labels: unknown[] = issue["labels"];
    const claimed = labels.some((label) => record(label)?.["name"] === "claimed");
    const inReview = labels.some((label) => record(label)?.["name"] === "in-review");
    if (inReview || (claimed && current["label_intent"] !== 1)) return;
    const comment = current["started"] === 1 ? await this.findComment(item) : null;
    if (this.paused() || this.state(item.id)?.["active"] !== 1) return;
    if (comment === null) {
      this.storage.sql.exec("UPDATE github_claims SET started = 1 WHERE id = ?", item.id);
      const posted = await this.api.issue(`${path}/comments`, "POST", { body: claimText(item) });
      await posted.body?.cancel();
      if (!posted.ok) return;
    }
    if (!this.paused() && !claimed && this.state(item.id)?.["active"] === 1) {
      this.storage.sql.exec("UPDATE github_claims SET label_intent = 1 WHERE id = ?", item.id);
      const added = await this.api.issue(`${path}/labels`, "POST", { labels: ["claimed"] });
      await added.body?.cancel();
    }
  }

  private async remove(item: Claim, row: Record<string, unknown>): Promise<void> {
    if (row["started"] !== 1) return;
    if (this.paused()) return;
    const path = `/${item.issue}`;
    const comment = await this.findComment(item);
    if (comment === null || this.paused()) return;
    // Require the App's claim comment as a marker of ownership. If a maintainer
    // removed that marker, preserve the label and let GitHub keep its state.
    if (row["label_intent"] === 1) {
      const removed = await this.api.issue(`${path}/labels/claimed`, "DELETE");
      this.storage.sql.exec("UPDATE github_claims SET label_intent = 0 WHERE id = ?", item.id);
      await removed.body?.cancel();
    }
    const removed = await this.api.issue(`/comments/${comment}`, "DELETE");
    await removed.body?.cancel();
  }

  private async drain(now: number): Promise<void> {
    for (const row of this.firstPending()) {
      if (this.paused() || Number(row["next_try"]) > now) break;
      const item = claim(row);
      try {
        if (row["active"] === 1) {
          await this.publish(item);
          this.storage.sql.exec("UPDATE github_claims SET done = 1 WHERE id = ?", item.id);
        } else {
          await this.remove(item, row);
          this.storage.sql.exec("DELETE FROM github_claims WHERE id = ?", item.id);
        }
      } catch (error) {
        this.storage.sql.exec("UPDATE github_claims SET next_try = ? WHERE id = ?", now + RETRY_MS, item.id);
        reportFailure("claim update", error);
      }
    }
  }

  private async reconcile(log: MessageLog, now: number): Promise<Envelope[]> {
    if (now < this.driftAt) return [];
    const keys = new Set<string>();
    for (const label of ["claimed", "in-review"]) {
      for await (const issue of this.api.items(`?state=all&labels=${label}`)) {
        if (positiveInt(issue["number"])) keys.add(`issue:${issue["number"]}`);
      }
    }
    const nextCheck = now + HOUR;
    const messages = this.storage.transactionSync(() => {
      const sql = this.storage.sql;
      sql.exec(
        "INSERT INTO meta (key, num) VALUES ('github_drift_at', ?) ON CONFLICT (key) DO UPDATE SET num = excluded.num",
        nextCheck,
      );
      const rows = sql
        .exec(
          `SELECT l.key, l.lease_id FROM leases AS l LEFT JOIN github_claims AS c ON l.lease_id = c.id
        WHERE l.kind IN ('work', 'research') AND l.expires_ms > ? AND (c.id IS NULL OR c.done = 1)`,
          now,
        )
        .toArray();
      sql.exec("DELETE FROM github_drift WHERE id NOT IN (SELECT lease_id FROM leases)");
      const messages: Envelope[] = [];
      for (const row of rows) {
        const key = String(row["key"]);
        const id = String(row["lease_id"]);
        if (keys.has(key)) {
          sql.exec("DELETE FROM github_drift WHERE id = ?", id);
        } else if (sql.exec("INSERT OR IGNORE INTO github_drift VALUES (?) RETURNING id", id).toArray().length > 0) {
          messages.push(
            log.append(
              {
                channel: this.repo,
                from: BROKER_AGENT,
                to: "all",
                kind: "event",
                event: EVENT,
                body: `GitHub has no claim label for lease ${key}`,
                nonce: null,
              },
              now,
            ).message,
          );
        }
      }
      return messages;
    });
    this.driftAt = nextCheck;
    return messages;
  }

  recover(log: MessageLog, now: number, admitted: () => boolean = () => true): Promise<Envelope[]> {
    return reconcileRecovery(this.storage, this.api, this.repo, log, now, admitted);
  }

  async run(log: MessageLog, now: number): Promise<Envelope[]> {
    // A lease can end while the App configuration is disabled.
    this.storage.sql.exec(
      "UPDATE github_claims SET active = 0, next_try = 0 WHERE active = 1 AND id NOT IN (SELECT lease_id FROM leases)",
    );
    await this.drain(now);
    try {
      return await this.reconcile(log, now);
    } catch (error) {
      this.driftAt = now + RETRY_MS;
      reportFailure("drift check", error);
      return [];
    }
  }
}

function reportFailure(operation: string, error: unknown): void {
  const status =
    error instanceof GitHubHttpError ? ` (HTTP ${error.status})` : error instanceof Error ? ` (${error.name})` : "";
  console.error(`coor: GitHub ${operation} failed${status}`);
}
