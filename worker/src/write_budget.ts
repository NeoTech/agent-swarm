// The limit of the calls that write, for each token (docs/protocol.md, section 13); HTTP 429 per RFC 6585 and Retry-After per RFC 9110.

import { CallerWindow } from "./caller_window.js";
import { type Refusal, refusalResponse } from "./protocol.js";
import type { Caller } from "./token_rules.js";

const WINDOW_MS = 60_000;
/** The calls that write in one minute, in addition to the message limit of the token. */
export const EXTRA_WRITES_PER_MINUTE = 240;

/** Commands of the Worker that only read. Each other command writes. */
const READS = new Set(["/lease/list", "/lease/build/list", "/tokens/list", "/backup/export", "/workflow/list"]);
/**
 * A call that ends something: a lease, a place in a line or a token. It counts,
 * but it is never refused, so a caller at its limit can still stop its work.
 */
const ENDS = new Set([
  "/lease/release",
  "/lease/release/exact",
  "/lease/build/release",
  "/identity/revoke",
  "/tokens/revoke",
  "/workflow/release",
  "/workflow/cancel",
]);

export class WriteBudget {
  private readonly calls = new CallerWindow(EXTRA_WRITES_PER_MINUTE, WINDOW_MS);

  /**
   * Count one call and give its refusal, or null. A caller with no token and
   * no web login (the admin secret, the local test identity) has no limit.
   */
  spend(caller: Pick<Caller, "token" | "legacySender" | "limits">, path: string, now: number) {
    const key = caller.token ?? caller.legacySender;
    if (key === undefined || READS.has(path)) return null;
    const limit = EXTRA_WRITES_PER_MINUTE + (caller.limits?.messages_per_minute ?? 0);
    const wait = ENDS.has(path) ? 0 : this.calls.wait(key, now, limit);
    if (wait === 0) {
      this.calls.count(key, now);
      return null;
    }
    const message = `this caller can make ${limit} calls that write in one minute`;
    return { status: 429, code: "rate_limited", message, wait } satisfies Refusal & { wait: number };
  }

  /** As `spend`, for one heartbeat frame of a stream. The frames have their own window. */
  frame(token: string | null, now: number): Refusal | null {
    return token === null ? null : this.spend({ token: `stream ${token}`, limits: null }, "heartbeat", now);
  }

  /** As `spend`, for an HTTP request to the channel object. A GET does not count, but a new stream does. */
  refuse(caller: Caller, method: string, path: string, now: number): Response | null {
    const over = method === "GET" && path !== "/stream" ? null : this.spend(caller, path, now);
    if (over === null) return null;
    const response = refusalResponse(over);
    response.headers.set("Retry-After", String(over.wait));
    return response;
  }
}
