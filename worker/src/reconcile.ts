// Read-only outage claim comparison from issue #20; GitHub REST API issue labels and comments.

import type { GitHubApi } from "./github_api.js";
import type { LogStorage, MessageLog } from "./log.js";
import { BROKER_AGENT, type Envelope } from "./protocol.js";
import { positiveInt, record } from "./github_webhook.js";

export async function reconcileRecovery(
  storage: LogStorage,
  api: GitHubApi,
  repo: string,
  log: MessageLog,
  now: number,
  admitted: () => boolean = () => true,
): Promise<Envelope[]> {
  const claimed = new Set<number>(),
    review = new Set<number>();
  for (const [label, set] of [
    ["claimed", claimed],
    ["in-review", review],
  ] as const) {
    for await (const issue of api.items(`?state=open&labels=${label}`)) {
      if (positiveInt(issue["number"]) && (label === "in-review" || issue["pull_request"] === undefined))
        set.add(issue["number"]);
    }
  }
  const holders = new Map<number, string>();
  for (const issue of claimed) {
    let latest = 0;
    for await (const comment of api.items(`/${issue}/comments`)) {
      const trusted =
        ["OWNER", "MEMBER", "COLLABORATOR"].includes(String(comment["author_association"])) ||
        record(comment["performed_via_github_app"])?.["id"] === api.appId;
      if (!trusted || typeof comment["body"] !== "string" || !positiveInt(comment["id"])) continue;
      const match = /^claimed: ([a-z0-9][a-z0-9._-]{0,63})[ \t]*·/m.exec(comment["body"]);
      if (match?.[1] !== undefined && comment["id"] > latest) {
        latest = comment["id"];
        holders.set(issue, match[1]);
      }
    }
  }
  if (!admitted()) throw new Error("recovery caller or marker changed");
  return storage.transactionSync(() => {
    const rows = storage.sql
      .exec("SELECT key, kind, holder, pr, lease_id FROM leases WHERE expires_ms > ?", now)
      .toArray();
    // Expiry during the outage must not remove a surviving GitHub work claim.
    storage.sql.exec(
      "UPDATE github_claims SET done = 1, started = 0, label_intent = 0 WHERE id NOT IN (SELECT lease_id FROM leases WHERE expires_ms > ?)",
      now,
    );
    const messages: Envelope[] = [];
    const report = (id: string, description: string): void => {
      if (storage.sql.exec("INSERT OR IGNORE INTO github_drift VALUES (?) RETURNING id", id).toArray().length === 0)
        return;
      const message = log.append(
        {
          channel: repo,
          from: BROKER_AGENT,
          to: "all",
          kind: "event",
          event: "github_claim_drift",
          body: `${description}; keep the GitHub claim and check it before work starts`,
          nonce: null,
        },
        now,
      ).message;
      messages.push(message);
      console.warn("coor: GitHub claim recovery found a difference");
    };
    const brokerIssues = new Set<number>(),
      brokerReviews = new Set<number>();
    for (const row of rows) {
      const key = String(row["key"]),
        id = String(row["lease_id"]);
      const issue = key.startsWith("issue:") ? Number(key.slice(6)) : null;
      if (issue !== null) brokerIssues.add(issue);
      if (row["kind"] === "review") brokerReviews.add(Number(row["pr"]));
      const matches =
        row["kind"] === "review"
          ? review.has(Number(row["pr"]))
          : issue === null || (claimed.has(issue) && holders.get(issue) === row["holder"]);
      if (matches) continue;
      // Suppress pending writes and cleanup of the claim on GitHub. A coordinator resolves the difference.
      storage.sql.exec("UPDATE github_claims SET done = 1, started = 0, label_intent = 0 WHERE id = ?", id);
      report(id, `GitHub differs from lease ${key}`);
    }
    for (const issue of claimed)
      if (!brokerIssues.has(issue)) report(`github:issue:${issue}`, `GitHub claim issue:${issue} has no broker lease`);
    for (const pr of review)
      if (!brokerReviews.has(pr)) report(`github:review:${pr}`, `GitHub review ${pr} has no broker lock`);
    return messages;
  });
}
