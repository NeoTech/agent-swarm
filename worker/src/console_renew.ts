// Renewal of the GitHub sign-in of a console session with its refresh token (GitHub docs, "Refreshing user access tokens"; RFC 6749 section 6; Durable Objects SQLite storage); NeoTech/agent-swarm#381.

import type { AuditLog } from "./audit.js";
import { CallerWindow } from "./caller_window.js";
import { ACCESS_TOKEN_RE, type Grant, REFRESH_TOKEN_RE, grantText, sealer } from "./console_seal.js";
import type { ConsoleSessions } from "./console_sessions.js";
import { CHECK_ACTOR } from "./console_suspend.js";
import { type GitHubIdentity, type LoginEnv, record } from "./github_login.js";
import type { LogStorage } from "./log.js";
import { type Refusal, type Result, errorResponse, refusalResponse, refuse } from "./protocol.js";
import type { Credential } from "./token_rules.js";
import type { TokenTable } from "./token_table.js";

/** Renew when the access token ends within this time: four 15-minute checks of a console in use can try. */
export const RENEW_MARGIN_MS = 60 * 60_000;

/** A renewal that the person asked for is not repeated within this time. */
const RENEW_THROTTLE_MS = 5 * 60_000;

/** True when the last renewal (time `last`) is too recent to ask GitHub again. */
export const renewThrottled = (last: number | undefined, now: number): boolean =>
  last !== undefined && now >= last && now - last < RENEW_THROTTLE_MS;

/** The suspension reasons of a renewal that failed after the access token ended. */
export const REASON = {
  refused: "GitHub refused the renewal of the sign-in (expired, revoked or lost in an interrupted renewal)",
  config: "the broker cannot renew GitHub sign-ins",
} as const;

/**
 * The answer of GitHub to a refresh. `refused`: the refresh token is dead.
 * `config`: the OAuth app of the broker is wrong. `unavailable`: no usable
 * answer, so a later try can succeed.
 */
export type Renewal =
  { kind: "ok"; access: string; refresh: string } | { kind: "refused" } | { kind: "config" } | { kind: "unavailable" };

/** The GitHub refresh call. Tests give a fake. */
export type Renew = (refreshToken: string) => Promise<Renewal>;

/**
 * What a check did about the sign-in. `none`: no stored refresh token, or no
 * renewal was due. `unreadable`: only a new sign-in can repair the session.
 */
export type Outcome = "renewed" | "refused" | "config" | "unavailable" | "none" | "unreadable";

/** Ask GitHub for a new pair. A log line has the kind of failure and the HTTP status only. */
export async function refreshGitHub(clientId: string, secret: string, refresh: string): Promise<Renewal> {
  const failed = (kind: "refused" | "config" | "unavailable", status: number | string): Renewal => {
    console.warn(`coor: GitHub sign-in renewal failed: ${kind} (HTTP ${status})`);
    return { kind };
  };
  let status: number | string = "none";
  try {
    const answer = await fetch("https://github.com/login/oauth/access_token", {
      method: "POST",
      redirect: "manual",
      signal: AbortSignal.timeout(15_000),
      headers: { Accept: "application/json", "User-Agent": "coor" },
      body: new URLSearchParams({
        client_id: clientId,
        client_secret: secret,
        grant_type: "refresh_token",
        refresh_token: refresh,
      }),
    });
    status = answer.status;
    if (answer.status === 429 || answer.status >= 500) return failed("unavailable", status);
    // GitHub reports an OAuth error in the body, with HTTP 200 or 4xx.
    const { error, access_token: access, refresh_token: next } = record(await answer.json());
    if (error === "bad_refresh_token") return failed("refused", status);
    if (error === "incorrect_client_credentials" || error === "unsupported_grant_type") return failed("config", status);
    // Only the rate-limit codes of RFC 6749 and RFC 8628 are transient. Any other answer without a new pair is a refusal in a form that is not known.
    if (error === "slow_down" || error === "temporarily_unavailable") return failed("unavailable", status);
    if (
      error !== undefined ||
      !answer.ok ||
      typeof access !== "string" ||
      !ACCESS_TOKEN_RE.test(access) ||
      typeof next !== "string" ||
      !REFRESH_TOKEN_RE.test(next)
    )
      return failed("refused", status);
    return { kind: "ok", access, refresh: next };
  } catch {
    // A network error, a timeout or a body that is not JSON gives no answer. Never expose GitHub response content or exception messages.
    return failed("unavailable", status);
  }
}

/** The real refresh call with the OAuth app of the Worker. */
export function githubRenewer(env: LoginEnv): Renew {
  return (refresh) => {
    const { COOR_GITHUB_CLIENT_ID: id, COOR_GITHUB_CLIENT_SECRET: secret } = env;
    if (!id || !secret) return Promise.resolve({ kind: "config" });
    return refreshGitHub(id, secret, refresh);
  };
}

/** The session whose grant is renewed. `sealed` is the stored seal that `grant` came from. */
export interface Target {
  id: string;
  channel: string;
  key: string;
  sealed: string;
  grant: Grant;
  now: number;
}

interface Parts {
  storage: LogStorage;
  audit: AuditLog;
  renew: Renew;
}

type Answer = Result<GitHubIdentity>;

/**
 * The renewal step of a permission check. It rotates before the access token
 * ends, after GitHub refused it, or when the person asks (`asked`). `answer`
 * is the check of the old access token; the result has the answer that the
 * session rules then use. A failed renewal changes nothing while the access
 * token is good: a suspension would end at the next check.
 */
export async function renewIfDue(
  parts: Parts & { verify: (access: string, channel: string) => Promise<Answer> },
  target: Target,
  answer: Answer,
  asked: boolean,
  live: () => { ok: boolean },
): Promise<{ outcome: Outcome; answer: Answer } | "dropped"> {
  const { grant, channel, now } = target;
  const expired = !answer.ok && answer.refusal.code === "github_token";
  const ending = answer.ok && (answer.value.expiresAt ?? Infinity) - now < RENEW_MARGIN_MS;
  if (grant.refresh === null || !(asked || ending || expired))
    return { outcome: grant.refused ? "refused" : "none", answer };
  const renewed = await renewGrant(parts, target, grant.refresh, live);
  if (renewed.kind === "dropped") return "dropped";
  if (renewed.kind !== "ok") {
    // No answer: the rules of a permission check that cannot complete apply.
    if (expired && renewed.kind === "unavailable")
      return {
        outcome: renewed.kind,
        answer: refuse(502, "github_unavailable", "GitHub could not renew the sign-in"),
      };
    return { outcome: renewed.kind, answer };
  }
  // The old access token ended with the rotation. A good first answer still describes the account.
  if (answer.ok) return { outcome: "renewed", answer };
  const again = await parts.verify(renewed.access, channel);
  return live().ok ? { outcome: "renewed", answer: again } : "dropped";
}

/**
 * Rotate the pair of one session and save it. The save compares the old seal,
 * so an answer from a stale read never wins. `dropped` means that nothing
 * was saved: the session ended or changed while GitHub answered. A refused
 * refresh token is removed from the seal, so no later check sends it again.
 */
async function renewGrant(
  parts: Parts,
  { id, channel, key, sealed, grant, now }: Target,
  refresh: string,
  live: () => { ok: boolean },
): Promise<Renewal | { kind: "dropped" }> {
  const { storage, audit, renew } = parts;
  const sealGrant = await sealer(key, id);
  const renewed = await renew(refresh);
  if (!live().ok) {
    console.warn(`coor: console renewal of token ${id} dropped: the session ended`);
    return { kind: "dropped" };
  }
  if (renewed.kind !== "ok" && renewed.kind !== "refused") return renewed;
  const next = await sealGrant(
    renewed.kind === "ok" ? grantText(renewed.access, renewed.refresh) : grantText(grant.access, null, true),
  );
  const saved = storage.transactionSync(() => {
    const row = storage.sql.exec("SELECT sealed FROM console_session_state WHERE token_id = ?", id).toArray()[0];
    if (row?.["sealed"] !== sealed || !live().ok) return undefined;
    storage.sql.exec("UPDATE console_session_state SET sealed = ? WHERE token_id = ?", next, id);
    if (renewed.kind !== "ok") return "";
    const target = `token ${id} (console)`;
    return audit.record(CHECK_ACTOR, "console_renew", target, "renewed the GitHub sign-in", now, {
      channel,
      token_ids: [id],
    });
  });
  if (saved === undefined) {
    console.warn(`coor: console renewal of token ${id} not saved: the session changed`);
    return { kind: "dropped" };
  }
  if (saved !== "") console.log(saved);
  return renewed;
}

/** The renewals that one session can ask for in one minute: each one can make GitHub calls. */
const RENEWALS_PER_MINUTE = 10;
const asks = new CallerWindow(RENEWALS_PER_MINUTE, 60_000);

const signIn = (why: string) => errorResponse(409, "sign_in_needed", why);

/**
 * The `console/renew` route. The proof is the console token: its hash and its
 * seal key. No answer holds a GitHub token, and nothing here revokes.
 */
export async function serveRenewal(
  credential: Credential | null,
  now: number,
  tokens: TokenTable,
  sessions: ConsoleSessions | undefined,
  ended: (refusal: Refusal, id: string) => Result<unknown>,
): Promise<Response> {
  const forbidden = () => errorResponse(403, "forbidden", "only a console session can renew its GitHub sign-in");
  if (credential?.kind !== "token" || sessions === undefined) return forbidden();
  const live = () => {
    const token = tokens.check(credential.id, credential.hash, now);
    if (token.ok) return token.value.role === "console" ? null : forbidden();
    const why = ended(token.refusal, credential.id);
    return refusalResponse(why.ok ? token.refusal : why.refusal);
  };
  const before = live();
  if (before !== null) return before;
  const wait = asks.wait(credential.id, now);
  if (wait > 0) {
    const text = `this console session can renew ${RENEWALS_PER_MINUTE} times in one minute`;
    const response = errorResponse(429, "rate_limited", text);
    response.headers.set("Retry-After", String(wait));
    return response;
  }
  asks.count(credential.id, now);
  const outcome = await sessions.renewNow(credential, now);
  const after = live();
  if (after !== null) return after;
  if (outcome === "refused") return signIn("GitHub refused the stored renewal");
  if (outcome === "none") return signIn("this session has no stored renewal");
  if (outcome === "unreadable") return signIn("the stored sign-in cannot be used");
  if (outcome === "unavailable") return errorResponse(502, "github_unavailable", "GitHub could not renew the sign-in");
  if (outcome === "config") return errorResponse(403, "login_disabled", `${REASON.config}: ask the broker operator`);
  if (outcome === undefined) return errorResponse(500, "internal", "the broker could not complete the renewal");
  const held = sessions.held(credential.id);
  if (held !== undefined)
    return errorResponse(403, "session_suspended", `session suspended: ${held.reason}. ${held.hint}`);
  return Response.json({ state: "renewed" }, { headers: { "Cache-Control": "no-store" } });
}
