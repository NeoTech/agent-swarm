// The queue gauges of the broker metrics (docs/protocol.md, section 19; NeoTech/agent-swarm#99), with the red-main hold of NeoTech/agent-swarm#190; broker clock only.
import { type MainResult, redHoldText } from "./main_result.js";
import type { QueueEntry } from "./queue_invariants.js";

/** The queue state that the gauges read. */
export interface GaugeState {
  entries: (QueueEntry & { enqueued_at?: number })[];
  rules: { review_limit: number };
  manual: { hold: boolean; reason: string } | null;
  main?: MainResult[];
}

/** Review slots, queue depth and age, and the effective merge hold: the manual hold first, then a red base. */
export function queueGauges(state: GaugeState, now: number) {
  const red = state.main?.find((r) => r.hold);
  const live = state.entries.filter((e) => e.state !== "active" || (e.expires_at ?? 0) > now);
  const queues = (kind: QueueEntry["kind"]) => {
    const pending = live.filter((e) => e.kind === kind && e.state !== "active");
    const times = pending.map((e) => e.enqueued_at);
    return {
      depth: pending.length,
      oldest_age_ms:
        times.length === 0 || times.some((time) => time === undefined)
          ? null
          : Math.max(0, now - Math.min(...(times as number[]))),
    };
  };
  return {
    review_slots: {
      used: live.filter((e) => e.kind === "review" && (e.state === "active" || (e.reserved_until ?? 0) > now)).length,
      limit: state.rules.review_limit,
    },
    queues: { review: queues("review"), merge: queues("merge") },
    hold: state.manual?.hold
      ? { hold: true, reason: state.manual.reason, source: "manual" }
      : red !== undefined
        ? { hold: true, reason: redHoldText(red), source: "main_red" }
        : { hold: false, reason: null, source: null },
  };
}
