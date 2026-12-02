// The queue gauges of the broker metrics (NeoTech/agent-swarm#86) from the queue state of worker/src/workflow_desk.ts, with the red-main hold of NeoTech/agent-swarm#190; broker clock only.
import { redHoldText } from "./main_result.js";
import type { Entry, State } from "./workflow_state.js";

/** Review slots, queue depth and age, and the effective merge hold at `now`: the manual hold first, then a red base. */
export function queueGauges(state: State, now: number) {
  const red = state.main?.find((r) => r.hold);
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
      : red !== undefined
        ? { hold: true, reason: redHoldText(red), source: "main_red" }
        : { hold: false, reason: null, source: null },
  };
}
