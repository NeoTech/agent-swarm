// The UPDATE order of NeoTech/agent-swarm#274: who can send it and the authority that the broker stamps on it; docs/protocol.md, section 4.

import type { Authority } from "./protocol.js";
import type { Caller } from "./token_rules.js";
import { isAgentId } from "./validate.js";

/** The command name of the order. */
export const UPDATE_COMMAND = "update";

/** True for an authority value that the broker writes. A client cannot set the field. */
export function isAuthority(value: unknown): value is Authority {
  return value === "admin" || value === "maintainer";
}

/**
 * The authority of a caller for an update order, or null when the caller
 * cannot send one. Only an `admin` token and a full web console login (the
 * maintainer) can. A coordinator token, the holder of `coordinator:main`
 * and a GitHub console session cannot.
 */
export function updateAuthority(caller: Caller): Authority | null {
  if (caller.role === "admin") return "admin";
  if (caller.role === "console" && caller.legacySender !== undefined) return "maintainer";
  return null;
}

/** An update order has exactly one argument: `all` or an agent id. */
export function isUpdateTarget(args: readonly string[]): boolean {
  const [target] = args;
  return args.length === 1 && target !== undefined && (target === "all" || isAgentId(target));
}
