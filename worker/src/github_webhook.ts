// GitHub webhook verification and payload projection from GitHub Docs, "Validating webhook deliveries" and "Webhook events and payloads".

import { readBounded } from "./body.js";
import { parseChannelName } from "./channel.js";
import { OBJECT_ORIGIN } from "./forward.js";
import { errorResponse, refusalResponse } from "./protocol.js";
import { holdsToken } from "./token_rules.js";

export interface GitHubEnv {
  COOR_GITHUB_REPO?: string;
  COOR_GITHUB_WEBHOOK_SECRET?: string;
  COOR_GITHUB_APP_ID?: string;
  COOR_GITHUB_INSTALLATION_ID?: string;
  COOR_GITHUB_PRIVATE_KEY?: string;
}

export function githubRepo(env: GitHubEnv): string | null {
  const repo = parseChannelName(env.COOR_GITHUB_REPO ?? "");
  return repo.ok && !holdsToken(repo.display) ? repo.key : null;
}

export function record(value: unknown): Record<string, unknown> | null {
  return typeof value === "object" && value !== null && !Array.isArray(value)
    ? (value as Record<string, unknown>)
    : null;
}

export function positiveInt(value: unknown): value is number {
  return typeof value === "number" && Number.isSafeInteger(value) && value > 0;
}

const ISSUE_ACTIONS = new Set([
  "opened",
  "edited",
  "deleted",
  "transferred",
  "pinned",
  "unpinned",
  "closed",
  "reopened",
  "assigned",
  "unassigned",
  "labeled",
  "unlabeled",
  "locked",
  "unlocked",
  "milestoned",
  "demilestoned",
]);
const PR_ACTIONS = new Set([
  "opened",
  "edited",
  "closed",
  "reopened",
  "assigned",
  "unassigned",
  "labeled",
  "unlabeled",
  "locked",
  "unlocked",
  "synchronize",
  "converted_to_draft",
  "ready_for_review",
  "review_requested",
  "review_request_removed",
  "auto_merge_enabled",
  "auto_merge_disabled",
  "enqueued",
  "dequeued",
  "milestoned",
  "demilestoned",
]);
// Only the standard Pick labels cross the webhook boundary. A label can contain arbitrary text.
const PICK_LABEL =
  /^(?:claimed|blocked|in-review|needs-research|P[1-9?]|source:agent|bug|enhancement|effort:(?:low|medium|high|max))$/;
const GITHUB_TIME = /^\d{4}-\d\d-\d\dT\d\d:\d\d:\d\dZ$/;

export interface CachedIssue {
  number: number;
  open: boolean;
  created: string;
  updated: string;
  labels: string[];
}

interface GitHubEvent {
  delivery: string;
  channel: string;
  event: string;
  number: number;
  issue: CachedIssue | null;
}

function cachedIssue(item: Record<string, unknown>, number: number, action: string): CachedIssue | null {
  const { state, created_at: created, updated_at: updated, labels } = item;
  if (
    (state !== "open" && state !== "closed") ||
    typeof created !== "string" ||
    !GITHUB_TIME.test(created) ||
    typeof updated !== "string" ||
    !GITHUB_TIME.test(updated) ||
    !Array.isArray(labels)
  )
    return null;
  const safeLabels = new Set<string>();
  for (const label of labels) {
    const name = record(label)?.["name"];
    if (typeof name !== "string") return null;
    if (PICK_LABEL.test(name)) safeLabels.add(name);
  }
  return {
    number,
    open: state === "open" && action !== "deleted" && action !== "transferred",
    created,
    updated,
    labels: [...safeLabels].sort(),
  };
}

export async function webhook(
  request: Request,
  env: GitHubEnv & { CHANNEL: DurableObjectNamespace },
): Promise<Response> {
  if (request.method !== "POST") return errorResponse(405, "method_not_allowed", "the webhook needs POST");
  const channel = githubRepo(env);
  const secret = env.COOR_GITHUB_WEBHOOK_SECRET;
  if (channel === null || !secret) return errorResponse(404, "not_found", "unknown route");

  // Reject a missing or malformed signature before reading the stream. HMAC needs the exact raw bytes.
  const signature = /^sha256=([0-9a-f]{64})$/i.exec(request.headers.get("X-Hub-Signature-256") ?? "")?.[1];
  const badSignature = () => errorResponse(401, "unauthorized", "bad webhook signature");
  if (signature === undefined) return badSignature();
  const body = await readBounded(request, 1024 * 1024);
  if (!body.ok) return refusalResponse(body.refusal);
  const mac = Uint8Array.from({ length: 32 }, (_, i) => Number.parseInt(signature.slice(2 * i, 2 * i + 2), 16));
  const key = await crypto.subtle.importKey(
    "raw",
    new TextEncoder().encode(secret),
    { name: "HMAC", hash: "SHA-256" },
    false,
    ["verify"],
  );
  if (!(await crypto.subtle.verify("HMAC", key, mac, body.value))) return badSignature();

  const event = request.headers.get("X-GitHub-Event");
  if (event !== "issues" && event !== "pull_request") return new Response(null, { status: 204 });
  const delivery = request.headers.get("X-GitHub-Delivery")?.toLowerCase() ?? "";
  if (!/^[a-f0-9]{8}(?:-[a-f0-9]{4}){3}-[a-f0-9]{12}$/.test(delivery))
    return errorResponse(400, "bad_request", "bad webhook delivery id");
  let payload: Record<string, unknown> | null;
  try {
    payload = record(JSON.parse(new TextDecoder("utf-8", { fatal: true, ignoreBOM: true }).decode(body.value)));
  } catch {
    return errorResponse(400, "bad_request", "bad webhook JSON");
  }
  const repo = record(payload?.["repository"])?.["full_name"];
  if (typeof repo !== "string" || repo.toLowerCase() !== channel)
    return errorResponse(403, "forbidden", "the webhook repository does not match");
  const isIssue = event === "issues";
  const action = payload?.["action"];
  if (typeof action !== "string") return errorResponse(400, "bad_request", "bad webhook action");
  if (!(isIssue ? ISSUE_ACTIONS : PR_ACTIONS).has(action)) return new Response(null, { status: 204 });
  const item = record(payload?.[isIssue ? "issue" : "pull_request"]);
  const number = item?.["number"];
  if (item === null || !positiveInt(number)) return errorResponse(400, "bad_request", "bad webhook item");
  const issue = isIssue ? cachedIssue(item, number, action) : null;
  if (isIssue && issue === null) return errorResponse(400, "bad_request", "bad webhook issue");
  const input: GitHubEvent = {
    delivery,
    channel,
    event: `github_${isIssue ? "issue" : "pull_request"}_${action}`,
    number,
    issue,
  };
  return env.CHANNEL.get(env.CHANNEL.idFromName(channel)).fetch(`${OBJECT_ORIGIN}/github/webhook`, {
    method: "POST",
    body: JSON.stringify(input),
  });
}

export type { GitHubEvent };
