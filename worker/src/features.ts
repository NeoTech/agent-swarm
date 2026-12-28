// Broker feature list of NeoTech/agent-swarm#276 for GET /health; names and rules in docs/protocol.md, section 12.

/** The form of one feature name. */
export const FEATURE_NAME = /^[a-z][a-z0-9-]{0,31}$/;

/**
 * The optional features of this broker in protocol 1. A newer CLI checks a
 * name here before it calls the feature, and skips a feature that is not
 * listed. Add a name when its routes ship. Never remove a name in protocol 1.
 * Keep the list sorted.
 */
export const BROKER_FEATURES: readonly string[] = Object.freeze([
  "aliases",
  "audit",
  "bridge",
  "build-slots",
  "churn",
  "client-kind",
  "free-builds",
  "host-metrics",
  "inbox",
  "login",
  "metrics",
  "models",
  "next",
  "preflight",
  "presence",
  "profile-remove",
  "profiles",
  "recovery",
  "remote-update",
  "runners",
  "take-start",
  "workflow",
]);
