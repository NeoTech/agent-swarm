// coor lease routes of the channel Durable Object: take, next, release, heartbeat, list and the GitHub bridge lease (docs/protocol.md, sections 7 to 9); Cloudflare Durable Objects docs (SQLite storage).

import { bridgeLease } from "./bridge_desk.js";
import { BuildLimits } from "./build_limit.js";
import { BuildQueue } from "./build_queue.js";
import { parseBuildBody } from "./build_rules.js";
import { buildList, buildRelease, buildTake } from "./build_slots.js";
import type { HostDesk } from "./host_snapshot.js";
import { internalLease } from "./commands.js";
import { newKeyProblem } from "./file_key.js";
import type { DeskAnswer, LeaseDesk } from "./lease_desk.js";
import { EXACT_RELEASE } from "./lease_release.js";
import { START_TAKE, hasStart } from "./lease_start_route.js";
import type { MessageLog } from "./log.js";
import { parseNextBody } from "./next_rules.js";
import { errorResponse } from "./protocol.js";
import { type Caller, permits } from "./token_rules.js";
import type { WorkflowDesk } from "./workflow_desk.js";
import { leaseListBody, queueTick } from "./workflow_service.js";

/** True for a route that can make a new lease of a task: a take or a dispatcher pick. */
export const takesLease = (path: string): boolean =>
  path === "/lease/take" || path === START_TAKE || path === "/lease/next";

/** The parts of a channel that a lease route uses. */
export interface LeaseParts {
  readonly storage: DurableObjectStorage;
  readonly log: MessageLog;
  readonly desk: LeaseDesk;
  readonly workflow: WorkflowDesk;
  readonly hosts: HostDesk;
}

/**
 * The answer of one lease route, or a refusal. Null is a bad command from the Worker.
 * The table and the log change in one synchronous step, so two takes cannot both succeed.
 */
export function leaseAnswer(
  parts: LeaseParts,
  path: string,
  value: unknown,
  caller: Caller,
  now: number,
): DeskAnswer | Response | null {
  const { storage, log, desk, workflow, hosts } = parts;
  const command = internalLease(value);
  let answer: DeskAnswer | null = null;
  const isRelease = path === "/lease/release" || path === EXACT_RELEASE;
  // The lease limit of the token, less the queue leases of its agent.
  const left = () =>
    caller.limits === null ? null : Math.max(0, caller.limits.leases - workflow.held(caller.agent, now));
  // The GitHub bridge holds leases for `github:<login>` agents only (NeoTech/agent-swarm#202).
  if (path === "/bridge/lease") answer = bridgeLease(desk, value, caller, now);
  else if (path === "/lease/build" || path === "/lease/build/list" || path === "/lease/build/release") {
    // The build slots of #389. The Worker validated the request; a second parse here refuses a different form.
    const record = typeof value === "object" && value !== null ? (value as Record<string, unknown>) : {};
    const channel = record["channel"];
    const limits = new BuildLimits(storage); // the tables are created if they are absent; the classes hold no state
    const queue = new BuildQueue(storage);
    const input = parseBuildBody(JSON.stringify(record["build"] ?? {}));
    if (typeof channel !== "string" || !input.ok) console.error("coor: the Worker sent a bad build command");
    else if (path === "/lease/build/list") answer = buildList(desk, limits, queue, hosts.groups(now), channel, now);
    else if (path === "/lease/build/release")
      answer = buildRelease(
        desk,
        limits,
        queue,
        hosts.groups(now),
        channel,
        caller.agent,
        now,
        record["line_only"] === true,
      );
    else answer = buildTake(desk, limits, queue, hosts.groups(now), channel, caller.agent, input.value, now, left());
  } else if (command === null) {
    console.error("coor: the Worker sent a bad lease command");
  } else if (path === "/lease/next") {
    // The Worker validated the request. A second parse here refuses a command of a different form.
    const input = parseNextBody(JSON.stringify((value as Record<string, unknown>)["next"] ?? null));
    // The holder is the agent of the token. The lease limit of the token applies as for a take.
    if (input.ok) answer = desk.next(command.channel, caller.agent, input.value, now, left());
    else console.error("coor: the Worker sent a bad dispatcher command");
  } else if (
    (path === "/lease/take" || path === START_TAKE) &&
    command.take !== null &&
    // Only the route of #589 has a start field, and it always has one (lease_start_route.ts).
    (path === START_TAKE) === hasStart(command.take)
  ) {
    // The holder is the agent of the token. The token sets how many leases it can hold.
    if (command.take.key === "review" && workflow.hasReviews(now))
      return errorResponse(409, "lease_held", "review queue entries exist: use coor queue");
    // The rule is for a new lease only: the holder of a key of an older broker can still renew it.
    const problem = newKeyProblem(command.take.key);
    if (problem !== null && !desk.holds(command.take.key, caller.agent, now))
      return errorResponse(400, "bad_request", problem);
    answer = desk.take(command.channel, caller.agent, command.take, now, left());
  } else if (isRelease && command.key !== null && (path === EXACT_RELEASE) === (command.leaseId !== null)) {
    // Only the exact route has an id, and it always has one (lease_release.ts).
    // A coordinator must say why it ends the lease of a different agent. An admin can (docs/permissions.md, section 1).
    const force = permits(caller.role, "force_release")
      ? { actor: caller.actor, reason: command.reason, needsReason: !permits(caller.role, "admin") }
      : null;
    // Issue #264: the holder can say why it releases its own lease; an old client sends no reason.
    answer = desk.release(
      command.channel,
      caller.agent,
      command.key,
      now,
      force,
      undefined,
      command.reason,
      command.leaseId,
    );
  } else if (path === "/lease/heartbeat") {
    answer = desk.heartbeat(command.channel, caller.agent, now);
    workflow.heartbeat(caller.agent, now);
  } else if (path === "/lease/list") {
    answer = desk.list(command.channel, now);
    answer.messages.push(...queueTick(storage, log, workflow, now));
    answer.body = leaseListBody(answer.body, workflow.snapshot());
  }
  if (answer !== null && isRelease) answer.messages.push(...queueTick(storage, log, workflow, now));
  return answer;
}
