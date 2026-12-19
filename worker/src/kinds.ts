// The versions of the message kinds and of the broker events (NeoTech/agent-swarm#516); the registry is schema/kinds.json, documented in docs/kinds.md.
import type { MessageKind } from "./protocol.js";

/** The version of the shape of each envelope kind. Keep it equal to schema/kinds.json ("kinds"). */
export const KIND_VERSIONS: Readonly<Record<MessageKind, number>> = {
  msg: 1,
  lease: 1,
  event: 1,
  command: 1,
  ack: 1,
};

/** The version of the body shape of each broker event. Keep it equal to schema/kinds.json ("events"). */
export const EVENT_VERSIONS: Readonly<Record<string, number>> = {
  github_recovery_unavailable: 1,
  job_stalled: 1,
  lease_overlap: 1,
  main_clear: 1,
  main_result: 1,
  merge_hold: 1,
  process_version: 1,
  queue_cancelled: 1,
  queue_enqueued: 1,
  queue_expired: 1,
  queue_priority: 1,
  queue_refreshed: 1,
  queue_released: 1,
  queue_rules: 1,
  queue_solo: 1,
  queue_taken: 1,
  refresh_ack: 1,
  refresh_order: 1,
  reservation_expired: 1,
  review_ready: 1,
  runner: 1,
  runner_secret: 1,
  train_formed: 1,
  train_landed: 1,
  train_removed: 1,
  train_result: 1,
  train_split: 1,
  train_taken: 1,
  train_testing: 1,
  train_untested: 1,
};

/**
 * The `kind_v` of one message: the version of its event for kind `event`,
 * else the version of its kind. An event name that the table does not have
 * gets the version of kind `event`; test/kinds.test.mjs keeps the table complete.
 */
export function kindVersion(kind: MessageKind, event?: string): number {
  if (kind === "event" && event !== undefined && Object.hasOwn(EVENT_VERSIONS, event)) {
    return EVENT_VERSIONS[event] ?? KIND_VERSIONS.event;
  }
  return KIND_VERSIONS[kind];
}
