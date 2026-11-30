// Queue service for issue #82; GitHub reads precede a fresh broker authorization check and one SQLite transaction.
import type { Gate } from "./gate.js";
import { AUTH_HEADER } from "./forward.js";
import type { MessageLog, LogStorage } from "./log.js";
import type { WorkflowDesk } from "./workflow_desk.js";
import type { WorkflowGitHub } from "./workflow_github.js";
import { parseWorkflow, type WorkflowFacts } from "./workflow_rules.js";
import { record } from "./github_webhook.js";
import { BROKER_AGENT, errorResponse, refusalResponse, type Envelope } from "./protocol.js";

export function legacyReviews(storage: LogStorage, now: number): boolean {
  return storage.sql.exec("SELECT key FROM leases WHERE kind = 'review' AND expires_ms > ?", now).toArray().length > 0;
}
export async function serveQueue(
  request: Request,
  storage: LogStorage,
  workflow: WorkflowDesk,
  source: WorkflowGitHub | undefined | null,
  gate: Gate,
  broadcast: (m: Envelope, now: number) => void,
  schedule: () => Promise<void>,
): Promise<Response> {
  const raw = record(await request.json());
  const channel = raw?.["channel"],
    input = parseWorkflow(JSON.stringify(raw?.["input"] ?? null));
  if (typeof channel !== "string" || !input.ok) return errorResponse(400, "bad_request", "invalid queue command");
  const i = input.value;
  const action =
    i.op === "rules" || i.op === "priority"
      ? "admin"
      : i.op === "hold"
        ? "force_release"
        : i.op === "list"
          ? "read"
          : "lease";
  const header = request.headers.get(AUTH_HEADER);
  const first = gate.admit(header, action, Date.now());
  if (!first.ok) return refusalResponse(first.refusal);
  let facts: WorkflowFacts = { mode: source === undefined ? "agent" : "github", pulls: new Map(), holds: [] };
  // Release, cancellation and manual controls must remain available when GitHub is down.
  if (source !== undefined && ["enqueue", "next", "check", "list"].includes(i.op)) {
    if (source === null)
      return errorResponse(503, "github_unavailable", "queue GitHub checks are unavailable for this channel");
    try {
      facts = await source.facts([...new Set([...workflow.prs(), ...(i.pr === undefined ? [] : [i.pr])])]);
    } catch {
      console.error("coor: queue GitHub read failed");
      return errorResponse(503, "github_unavailable", "cannot verify queue state on GitHub");
    }
  }
  const now = Date.now(),
    admitted = gate.admit(header, action, now);
  if (!admitted.ok) return refusalResponse(admitted.refusal);
  const result = storage.transactionSync(() => {
    const legacy = legacyReviews(storage, now);
    const answer = workflow.run(
      channel,
      i,
      admitted.value,
      now,
      facts,
      legacy,
      storage.sql
        .exec("SELECT key FROM leases WHERE holder = ? AND expires_ms > ?", admitted.value.agent, now)
        .toArray().length,
    );
    return answer;
  });
  for (const message of result.messages) broadcast(message, now);
  await schedule();
  return Response.json(result.body, { status: result.status });
}

export function queueTick(storage: LogStorage, log: MessageLog, workflow: WorkflowDesk, now: number): Envelope[] {
  const channel = log.channelName();
  return channel === null
    ? []
    : workflow.run(
        channel,
        { op: "list", kind: "review" },
        { agent: BROKER_AGENT, role: "worker", token: null, expires: null, limits: null, actor: BROKER_AGENT },
        now,
        { mode: "github", pulls: new Map(), holds: [] },
        legacyReviews(storage, now),
      ).messages;
}
