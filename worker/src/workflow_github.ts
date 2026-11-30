// Fresh queue facts from the GitHub REST API: pull requests, reviews and open issues; no client priority claims are trusted.
import { GitHubApi, appOptions } from "./github_api.js";
import { githubRepo, positiveInt, record, type GitHubEnv } from "./github_webhook.js";
import type { WorkflowFacts, PullFact } from "./workflow_rules.js";

export function workflowGitHub(env: GitHubEnv): WorkflowGitHub | undefined {
  const repo = githubRepo(env),
    options = appOptions(env);
  return repo === null || options === null ? undefined : new WorkflowGitHub(new GitHubApi(repo, options, true));
}
export class WorkflowGitHub {
  constructor(private readonly api: GitHubApi) {}
  async facts(prs: number[]): Promise<WorkflowFacts> {
    const deadline = Date.now() + 20_000;
    const holds: number[] = [];
    for await (const issue of this.api.items("?state=open", false, deadline)) {
      if (!positiveInt(issue["number"]) || typeof issue["title"] !== "string" || issue["state"] !== "open")
        throw new Error("bad GitHub hold facts");
      if (issue["pull_request"] === undefined && issue["title"] === "main is red") holds.push(issue["number"]);
    }
    const pulls = new Map<number, PullFact>();
    for (const pr of prs) {
      const response = await this.api.pull(`/${pr}`, deadline);
      if (response.status === 404) {
        await response.body?.cancel();
        pulls.set(pr, { head: "", base: "", open: false, changes: false, fixes: [] });
        continue;
      }
      const p = record(await response.json());
      const head = record(p?.["head"])?.["sha"],
        base = record(p?.["base"])?.["ref"];
      if (
        typeof head !== "string" ||
        !/^[a-f0-9]{40}$/.test(head) ||
        typeof base !== "string" ||
        (typeof p?.["body"] !== "string" && p?.["body"] !== null) ||
        (p?.["state"] !== "open" && p?.["state"] !== "closed")
      )
        throw new Error("bad GitHub PR facts");
      // Keep the latest non-comment review of each reviewer. A dismissed review no longer blocks.
      const reviews = new Map<number, string>();
      for await (const review of this.api.pullItems(`/${pr}/reviews`, deadline)) {
        const id = record(review["user"])?.["id"],
          state = review["state"];
        if (
          !positiveInt(id) ||
          typeof state !== "string" ||
          !["APPROVED", "CHANGES_REQUESTED", "COMMENTED", "DISMISSED", "PENDING"].includes(state)
        )
          throw new Error("bad GitHub review facts");
        if (state !== "COMMENTED" && state !== "PENDING") reviews.set(id, state);
      }
      const fixes = [...String(p["body"] ?? "").matchAll(/\bFixes #([1-9][0-9]*)\b/gi)].map((m) => Number(m[1]));
      pulls.set(pr, {
        head,
        base,
        open: p["state"] === "open",
        changes: [...reviews.values()].includes("CHANGES_REQUESTED"),
        fixes,
      });
    }
    return { mode: "github", pulls, holds };
  }
}
