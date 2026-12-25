// Queue service for issue #96; broker authorization and Cloudflare SQLite transactions fence each operation.
import type { Gate } from "./gate.js";
import { AUTH_HEADER } from "./forward.js";
import type { MessageLog, LogStorage } from "./log.js";
import type { WorkflowDesk } from "./workflow_desk.js";
import { parseWorkflow } from "./workflow_rules.js";
import { COORDINATOR_KEY } from "./lease_rules.js";
import { isCoordinator } from "./coordinator_lease.js";
import { BROKER_AGENT, errorResponse, refusalResponse, type Envelope } from "./protocol.js";
import { withLinks } from "./lease_links.js";
import { record } from "./github_login.js";
import { type WriteBudget, endsWork } from "./write_budget.js";

/** The answer of the lease list: the leases with their link chain (NeoTech/agent-swarm#188), and the queue snapshot. */
export function leaseListBody(body: unknown, queue: unknown): unknown {
  const list = typeof body === "object" && body !== null ? (body as Record<string, unknown>) : {};
  return { ...list, leases: withLinks(list["leases"], queue), queue };
}

export function legacyReviews(storage: LogStorage, now: number): boolean {
  return storage.sql.exec("SELECT key FROM leases WHERE key = 'review' AND expires_ms > ?", now).toArray().length > 0;
}
export async function serveQueue(
  request: Request,
  storage: LogStorage,
  workflow: WorkflowDesk,
  gate: Gate,
  writes: WriteBudget,
  broadcast: (m: Envelope, now: number) => void,
  schedule: () => Promise<void>,
): Promise<Response> {
  const value: unknown = await request.json();
  const raw =
    typeof value === "object" && value !== null && !Array.isArray(value) ? (value as Record<string, unknown>) : null;
  const channel = raw?.["channel"],
    input = parseWorkflow(JSON.stringify(raw?.["input"] ?? null));
  if (typeof channel !== "string" || !input.ok) return errorResponse(400, "bad_request", "invalid queue command");
  const i = input.value;
  const action =
    i.op === "main_result" || i.op === "train_started" || i.op === "train_result"
      ? // The post-merge workflow (#190) and the train gate (#349): the narrow role ci-reporter, or an admin. The desk
        // checks the role again.
        "report_main"
      : i.op === "rules" || i.op === "priority" || i.op === "main_clear" || (i.op === "cancel" && i.agent !== undefined)
        ? "admin"
        : i.op === "hold"
          ? // A worker token can hold the coordinator lease; the desk checks the lease or the role (NeoTech/agent-swarm#189).
            "lease"
          : i.op === "list"
            ? "read"
            : "lease";
  const header = request.headers.get(AUTH_HEADER);
  const now = Date.now(),
    admitted = gate.admit(header, action, now);
  if (!admitted.ok) return refusalResponse(admitted.refusal);
  const path = `/workflow/${i.op}`;
  // A hold on top of a hold stops nothing more, so it has the limit of the other calls.
  const held = i.op === "hold" && record(workflow.snapshot())["manual"] !== null;
  const over = writes.refuse(admitted.value, request.method, path, now, !held && endsWork(path, { input: i }));
  if (over !== null) return over;
  const result = storage.transactionSync(() => {
    const legacy = legacyReviews(storage, now);
    const answer = workflow.run(
      channel,
      i,
      admitted.value,
      now,
      legacy,
      storage.sql
        // The coordinator lease does not count against the token lease limit (NeoTech/agent-swarm#192).
        .exec(
          "SELECT key FROM leases WHERE holder = ? AND key <> ? AND expires_ms > ?",
          admitted.value.agent,
          COORDINATOR_KEY,
          now,
        )
        .toArray().length,
      // The lease check and the hold are in one transaction: a lease that expires cannot set a hold after.
      // A train stop (#349) is open to the coordinator too, as the hold.
      (i.op === "hold" || i.op === "train_stop") && isCoordinator(storage, admitted.value, now),
    );
    return answer;
  });
  if (result.auditLine !== undefined) console.log(result.auditLine);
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
        legacyReviews(storage, now),
      ).messages;
}
