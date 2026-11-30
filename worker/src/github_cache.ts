// Store the verified GitHub issue projection and delivery IDs in SQLite with Cloudflare Durable Object transactions.

import type { GitHubEvent } from "./github_webhook.js";
import type { LogStorage, MessageLog } from "./log.js";
import { BROKER_AGENT, type Envelope } from "./protocol.js";

export class GitHubCache {
  constructor(private readonly storage: LogStorage) {
    storage.sql.exec("CREATE TABLE IF NOT EXISTS github_deliveries (id TEXT PRIMARY KEY)");
    storage.sql.exec(
      "CREATE TABLE IF NOT EXISTS github_issues (number INTEGER PRIMARY KEY, open INTEGER NOT NULL, created TEXT NOT NULL, updated TEXT NOT NULL, labels TEXT NOT NULL)",
    );
  }

  accept(log: MessageLog, input: GitHubEvent, now: number): Envelope | null {
    const sql = this.storage.sql;
    return this.storage.transactionSync(() => {
      if (sql.exec("SELECT id FROM github_deliveries WHERE id = ?", input.delivery).toArray().length > 0) return null;
      sql.exec("INSERT INTO github_deliveries (id) VALUES (?)", input.delivery);
      const issue = input.issue;
      if (issue !== null) {
        sql.exec(
          `INSERT INTO github_issues VALUES (?, ?, ?, ?, ?)
           ON CONFLICT (number) DO UPDATE SET open = excluded.open, updated = excluded.updated,
             labels = excluded.labels WHERE excluded.updated >= github_issues.updated`,
          issue.number,
          Number(issue.open),
          issue.created,
          issue.updated,
          JSON.stringify(issue.labels),
        );
      }
      return log.append(
        {
          channel: input.channel,
          from: BROKER_AGENT,
          to: "all",
          kind: "event",
          event: input.event,
          body: `GitHub item #${input.number}`,
          nonce: null,
        },
        now,
      ).message;
    });
  }

  openIssues(): Response {
    const rows = this.storage.sql
      .exec("SELECT number, created AS created_at, labels FROM github_issues WHERE open = 1 ORDER BY number")
      .toArray();
    return Response.json(rows.map((row) => ({ ...row, labels: JSON.parse(String(row["labels"])) as string[] })));
  }
}
