// The Fleet role filter of the web console (issues #109, #202 and NeoTech/agent-swarm#190): one list for the chips of the page, the view script and the role tips.

/**
 * Each value of the Fleet role filter: `all`, each token role and `github-only` (an agent of the bridge without a
 * token). The page makes one chip for each value, and the view script filters and saves only these values. A test
 * checks that the list has each role of token_rules.ts ROLES and each key of role_help.json.
 */
export const FLEET_ROLES = [
  "all",
  "worker",
  "reader",
  "admin",
  "console",
  "sender",
  "coordinator",
  "channel-admin",
  "bridge",
  "ci-reporter",
  "github-only",
] as const;
