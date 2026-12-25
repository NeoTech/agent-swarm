// The queue event writer of worker/src/workflow_desk.ts (issues #82, #185 and #349): one broker event in the log, in the transaction of the queue change.
import type { MessageLog } from "./log.js";
import { BROKER_AGENT, type Envelope } from "./protocol.js";
import { reviewFields } from "./review_record.js";
import { appendFirst } from "./stored_text.js";
import type { Caller } from "./token_rules.js";
import type { Entry, Event, State } from "./workflow_state.js";

/** The event of a new entry: the only one that brings names which are not in the queue yet. */
const NEW_ENTRY = "queue_enqueued";

/**
 * The event function of one queue command: each event goes to the agent of its entry, or to `all`. The names of a new
 * entry are checked in its event: an enqueue that the log does not store is refused. Each later event with such a
 * text goes out without the names of the entry, so one entry never stops the queue.
 */
export function queueEvents(
  log: MessageLog,
  channel: string,
  caller: Caller,
  state: State,
  now: number,
  messages: Envelope[],
): Event {
  return (name: string, e?: Entry, reason?: string, extra?: object) => {
    const event = (body: object) => ({
      channel,
      from: BROKER_AGENT,
      to: e?.agent ?? "all",
      kind: "event" as const,
      event: name,
      body: JSON.stringify(body),
      nonce: null,
    });
    const full = event({
      kind: e?.kind,
      key: e?.key,
      reserved_until: e?.reserved_until,
      pr: e?.pr,
      head: e?.head,
      base: e?.base,
      branch: e?.branch,
      after: e?.after,
      left_unmerged: e?.left_unmerged,
      lease_id: e?.lease_id,
      verdict: e?.verdict,
      review_warning: e === undefined ? undefined : reviewFields(state.reviews ?? [], e).review_warning,
      actor: caller.actor,
      reason,
      ...extra,
    });
    if (name === NEW_ENTRY) {
      messages.push(log.append(full, now).message);
      return;
    }
    const { kind, reserved_until, pr, head, lease_id } = e ?? {};
    const short = { kind, reserved_until, pr, head, lease_id };
    const stored = appendFirst(log, [full, event({ ...short, reason }), event(short)], now);
    if (stored !== null) messages.push(stored);
  };
}
