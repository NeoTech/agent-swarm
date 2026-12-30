// Durable message acceptance and console audit per Cloudflare SQLite output gates; docs/protocol.md and docs/console.md.
import type { LogStorage, MessageLog } from "./log.js";
import type { Gate } from "./gate.js";
import type { ConsoleDesk } from "./console_desk.js";
import type { AuditLog } from "./audit.js";
import { type Caller, permits } from "./token_rules.js";
import { isAgentId } from "./validate.js";
import { isCoordinator } from "./coordinator_lease.js";
import { internalSend } from "./commands.js";
import { type Authority, type Envelope, errorResponse, refusalResponse } from "./protocol.js";
import { UPDATE_COMMAND, isUpdateTarget, updateAuthority } from "./update_order.js";
import { freezeRefusal, freezeWord } from "./freeze_rule.js";
import { WEB_MESSAGES_PER_MINUTE } from "./web_send_rate.js";

export function sendChannel(
  command: unknown,
  caller: Caller,
  now: number,
  storage: LogStorage,
  log: MessageLog,
  gate: Gate,
  desk: ConsoleDesk,
  audit: AuditLog,
  broadcast: (message: Envelope, now: number) => void,
): Response {
  const input = internalSend(command);
  if (input === null) {
    console.error("coor: the Worker sent a bad send command");
    return errorResponse(500, "internal", "the broker could not complete the request");
  }
  if (!isAgentId(caller.agent)) return errorResponse(400, "bad_request", "the sender is not an agent id");
  // Who can give an order: a typed command, or a FREEZE and its end (#523).
  // Only a web login has a legacy sender; tokens cannot use the web-console- prefix.
  const canOrder = (): boolean =>
    caller.role === "admin" ||
    caller.role === "coordinator" ||
    (caller.role === "console" && caller.legacySender !== undefined) ||
    // The holder of coordinator:main sends orders as the coordinator (NeoTech/agent-swarm#192).
    isCoordinator(storage, caller, now);
  // The same question as in append(): a message past the retention is no retry, also before the cleanup.
  const retry = log.hasNonce(caller.agent, input.nonce, now, caller.legacySender);
  const freeze = freezeWord(input);
  const mayFreeze = freeze !== null && canOrder();
  // A retry stores nothing: the answer is the stored message.
  if (freeze !== null && !mayFreeze && !retry) return errorResponse(403, "forbidden", freezeRefusal(freeze));
  if (input.kind === "command" && !canOrder() && !retry)
    return errorResponse(403, "forbidden", "this role cannot send commands");
  // An update order makes agents install a release, so only an admin or the maintainer can send it (#274).
  let authority: Authority | undefined;
  if (input.kind === "command" && input.command?.cmd === UPDATE_COMMAND) {
    const granted = updateAuthority(caller);
    if (granted === null)
      return errorResponse(
        403,
        "forbidden",
        "only an admin token or the maintainer web console can send an update order",
      );
    if (!isUpdateTarget(input.command.args))
      return errorResponse(400, "bad_request", "an update order has one argument: all or an agent id");
    authority = granted;
  }
  // A console message rings the bell without the flag, so only worker and up can set it (NeoTech/agent-swarm#228).
  if (input.notify === true && !permits(caller.role, "notify"))
    return errorResponse(403, "forbidden", "this role cannot send a notify message; it needs worker or higher");
  if (input.kind === "ack" && caller.role !== "console")
    return errorResponse(403, "forbidden", "only a person in the console can acknowledge a message");
  if (input.reply_to !== undefined && !retry) {
    const target = log.replay(input.reply_to - 1, 1, now).messages[0];
    if (!target || target.seq !== input.reply_to || (target.kind !== "msg" && target.kind !== "command"))
      return errorResponse(400, "bad_request", "reply_to must name a kept message");
  }
  if (caller.role === "console" && input.kind === undefined) input.human = true;
  const limited = gate.sendRefusal(caller, new TextEncoder().encode(input.body).length, now);
  if (limited !== null) {
    const response = refusalResponse(limited.refusal);
    if (limited.retryAfter !== undefined) response.headers.set("Retry-After", String(limited.retryAfter));
    return response;
  }
  // The write is synchronous and the runtime holds the answer and the
  // WebSocket frames until the write is durable (output gate). Thus the
  // message is in the log before the sender or a reader sees its seq.
  // The sender is the agent of the token, never a value of the client.
  const operator = desk.operator(caller);
  // A retry of a stored message stores nothing, so no console limit refuses it.
  if (caller.role === "console" && !log.hasNonce(caller.agent, input.nonce, now, caller.legacySender)) {
    const tooMany = (wait: number, message: string): Response => {
      const response = errorResponse(429, "rate_limited", message);
      response.headers.set("Retry-After", String(wait));
      return response;
    };
    // A web login has no token, so the gate does not limit it (#525). This limit is for each target.
    const webWait = desk.webRate.wait(caller, now);
    if (webWait > 0)
      return tooMany(webWait, `this web console login can send ${WEB_MESSAGES_PER_MINUTE} messages in one minute`);
    const wait = input.to === "all" ? desk.broadcastWait(now) : 0;
    if (wait > 0) return tooMany(wait, "console permits six fleet broadcasts per channel per minute");
  }
  const result = storage.transactionSync(() => {
    const stored = log.append(
      {
        ...input,
        from: caller.agent,
        ...(operator === undefined ? {} : { operator }),
        ...(caller.legacySender === undefined ? {} : { legacySender: caller.legacySender }),
        ...(authority === undefined ? {} : { authority }),
        ...(mayFreeze ? { mayFreeze } : {}),
      },
      now,
    );
    if (stored.created && input.kind === "command")
      audit.record(
        caller.legacySender ?? caller.agent,
        "command",
        `message ${stored.message.seq} to ${stored.message.to}`,
        "operator command",
        now,
      );
    if (stored.created && caller.role === "console") {
      desk.webRate.count(caller, now);
      if (input.to === "all") desk.countBroadcast(now);
      audit.record(
        operator === undefined ? caller.actor : `github:${operator.login}`,
        "console_message",
        `message ${stored.message.seq} to ${stored.message.to}`,
        "operator message",
        now,
      );
    }
    return stored;
  });
  desk.seen(caller.agent, caller.role, now, result.created ? "message" : undefined);
  if (result.created) {
    gate.sent(caller, now);
    broadcast(result.message, now);
  }
  return Response.json(result.message, { status: result.created ? 201 : 200 });
}
