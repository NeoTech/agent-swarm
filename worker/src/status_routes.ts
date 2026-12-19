// The agent status route of NeoTech/agent-swarm#268 (docs/protocol.md, section "Agent status"); RFC 9110 methods, validated at the Worker edge.
import { parseStatusInput } from "./agent_status.js";
import { parseJobInput } from "./job_status.js";
import { containsAdminSecret } from "./auth.js";
import { readJsonText } from "./body.js";
import { command } from "./forward.js";
import type { Env } from "./index.js";
import { errorResponse, refusalResponse } from "./protocol.js";
import type { Credential } from "./token_rules.js";
import { containsWebSecret } from "./web_console.js";

/** `POST .../status` sets the status of the caller; `DELETE .../status[?only=<state>]` clears it. */
export async function statusRoute(
  request: Request,
  url: URL,
  stub: DurableObjectStub,
  credential: Credential,
  env: Env,
): Promise<Response> {
  if (request.method === "DELETE") {
    const keys = [...url.searchParams.keys()];
    if (keys.some((key) => key !== "only") || url.searchParams.getAll("only").length > 1)
      return errorResponse(400, "bad_request", "the status clear takes only the query parameter only");
    const only = url.searchParams.get("only");
    const input = parseStatusInput({ op: "clear", ...(only === null ? {} : { only }) }, Date.now());
    if (!input.ok) return refusalResponse(input.refusal);
    return command(stub, "/status", credential, input.value);
  }
  if (request.method !== "POST") return errorResponse(405, "method_not_allowed", "status needs POST or DELETE");
  if (url.search !== "") return errorResponse(400, "bad_request", "the status route takes no query parameter");
  const text = await readJsonText(request, 2048);
  if (!text.ok) return refusalResponse(text.refusal);
  let value: unknown;
  try {
    value = JSON.parse(text.value);
  } catch {
    return errorResponse(400, "bad_request", "the status must be JSON");
  }
  // Issue #420: a job change has its own checks; the object checks it again.
  const job = parseJobInput(value);
  if (job !== null) {
    if (!job.ok) return refusalResponse(job.refusal);
    // The name goes into the notice in the log and into the presence answer: no secret can be in it.
    const { name } = job.value;
    if (containsAdminSecret(env.COOR_ADMIN_SECRET, name) || containsWebSecret(request, env, name))
      return errorResponse(400, "bad_request", "the job name holds a secret");
    return command(stub, "/status", credential, value);
  }
  const input = parseStatusInput(value, Date.now());
  if (!input.ok) return refusalResponse(input.refusal);
  if (input.value.op === "set") {
    const fields = [input.value.text ?? "", input.value.last_result ?? ""];
    if (containsAdminSecret(env.COOR_ADMIN_SECRET, ...fields) || containsWebSecret(request, env, ...fields))
      return errorResponse(400, "bad_request", "the status holds a secret");
  }
  return command(stub, "/status", credential, value);
}
