// The queue event writer of worker/src/workflow_desk.ts (issues #82, #185 and #349): one broker event in the log, in the transaction of the queue change.
import type { MessageLog } from "./log.js";
import { BROKER_AGENT, type Envelope } from "./protocol.js";
import { reviewFields } from "./review_record.js";
import type { Caller } from "./token_rules.js";
import type { Entry, Event, State } from "./workflow_state.js";

/** The event function of one queue command: each event goes to the agent of its entry, or to `all`. */
export function queueEvents(
  log: MessageLog,
  channel: string,
  caller: Caller,
  state: State,
  now: number,
  messages: Envelope[],
): Event {
  return (name: string, e?: Entry, reason?: string, extra?: object) => {
    messages.push(
      log.append(
        {
          channel,
          from: BROKER_AGENT,
          to: e?.agent ?? "all",
          kind: "event",
          event: name,
          body: JSON.stringify({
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
          }),
          nonce: null,
        },
        now,
      ).message,
    );
  };
}
