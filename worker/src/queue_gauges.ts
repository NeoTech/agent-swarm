// The queue gauges of the broker metrics (NeoTech/agent-swarm#86) from the queue state of worker/src/workflow_desk.ts.
import type { Entry, State } from "./workflow_state.js";

/** Review slots, queue depth and age, and the merge hold at `now`. */
export function queueGauges(state: State, now: number) {
  const live = state.entries.filter((e) => e.state !== "active" || (e.expires_at ?? 0) > now);
  const queues = (kind: Entry["kind"]) => {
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
      : { hold: false, reason: null, source: null },
  };
}
