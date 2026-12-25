// The limit of the calls that write, for each token (docs/protocol.md, section 13); HTTP 429 per RFC 6585 and Retry-After per RFC 9110.

import { CallerWindow } from "./caller_window.js";
import { record } from "./github_login.js";
import { type Refusal, refusalResponse } from "./protocol.js";
import type { Caller } from "./token_rules.js";

const WINDOW_MS = 60_000;
/** The calls that write in one minute, in addition to the message limit of the token. */
export const EXTRA_WRITES_PER_MINUTE = 240;

/** Commands of the Worker that only read. Each other command writes. */
const READS = new Set(["/lease/list", "/lease/build/list", "/tokens/list", "/backup/export", "/workflow/list"]);
/** Calls that only stop work or remove access. */
const ENDS = new Set([
  "/lease/release",
  "/lease/release/exact",
  "/lease/build/release",
  "/identity/revoke",
  "/tokens/revoke",
  "/workflow/release",
  "/workflow/cancel",
  "/workflow/train_stop",
]);

/**
 * True for a call that stops work or removes access: a lease, a place in a
 * line, a token, the merges, the sign-in, an approval or a runner. It counts,
 * but it is never refused, so a caller at its limit can still stop things. For
 * a path that can do both, the command decides.
 */
export function endsWork(path: string, command: unknown): boolean {
  if (ENDS.has(path)) return true;
  const fields = record(command);
  const input = record(fields["input"]);
  if (path === "/workflow/hold") return input["hold"] === true;
  if (path === "/bridge/lease") return input["op"] === "release";
  if (path === "/access/requests") return input["action"] === "revoke" || input["action"] === "deny";
  if (path === "/login/config") return fields["login"] === "off";
  if (path === "/console/allow") return fields["allow"] === false;
  if (path !== "/runners" && path !== "/runners/admin") return false;
  const { op, set } = record(fields["value"]);
  return op === "revoke" || op === "unenrol" || op === "remove" || (op === "config" && record(set)["creator"] === null);
}

export class WriteBudget {
  private readonly calls = new CallerWindow(EXTRA_WRITES_PER_MINUTE, WINDOW_MS);

  /**
   * Count one call and give its refusal, or null. A caller with no token and
   * no web login (the admin secret, the local test identity) has no limit.
   */
  spend(caller: Pick<Caller, "token" | "legacySender" | "limits">, path: string, now: number, ends = false) {
    const key = caller.token ?? caller.legacySender;
    if (key === undefined || READS.has(path)) return null;
    const limit = EXTRA_WRITES_PER_MINUTE + (caller.limits?.messages_per_minute ?? 0);
    const wait = ends ? 0 : this.calls.wait(key, now, limit);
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
  refuse(caller: Caller, method: string, path: string, now: number, ends: boolean): Response | null {
    const over = method === "GET" && path !== "/stream" ? null : this.spend(caller, path, now, ends);
    if (over === null) return null;
    const response = refusalResponse(over);
    response.headers.set("Retry-After", String(over.wait));
    return response;
  }
}
