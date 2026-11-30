// Queue service for issue #96; broker authorization and Cloudflare SQLite transactions fence each operation.
import type { Gate } from "./gate.js";
import { AUTH_HEADER } from "./forward.js";
import type { MessageLog, LogStorage } from "./log.js";
import type { WorkflowDesk } from "./workflow_desk.js";
import { parseWorkflow } from "./workflow_rules.js";
import { BROKER_AGENT, errorResponse, refusalResponse, type Envelope } from "./protocol.js";

export function legacyReviews(storage: LogStorage, now: number): boolean {
  return storage.sql.exec("SELECT key FROM leases WHERE kind = 'review' AND expires_ms > ?", now).toArray().length > 0;
}
export async function serveQueue(
  request: Request,
  storage: LogStorage,
  workflow: WorkflowDesk,
  gate: Gate,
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
    i.op === "rules" || i.op === "priority"
      ? "admin"
      : i.op === "hold"
        ? "force_release"
        : i.op === "list"
          ? "read"
          : "lease";
  const header = request.headers.get(AUTH_HEADER);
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
        legacyReviews(storage, now),
      ).messages;
}
