// Admission in the channel object: makes the caller from the credential of the Worker, checks the role and the token limits, and serves the token routes (docs/protocol.md, section 13); NeoTech/agent-swarm#6, NeoTech/agent-swarm#19 (items 2 to 4).

import { parseChannelName } from "./channel.js";
import type { AuditLog } from "./audit.js";
import { type Refusal, type Result, errorResponse, refusalResponse, refuse } from "./protocol.js";
import {
  type Action,
  type Caller,
  HASH_RE,
  LOGIN_AGENT,
  TOKEN_ID_RE,
  decodeCredential,
  parseIssueBody,
  parseRevokeBody,
  type Role,
  permits,
} from "./token_rules.js";
import type { TokenInfo, TokenTable } from "./token_table.js";
import type { ConsoleSessions, SessionInfo } from "./console_sessions.js";
import { serveRenewal } from "./console_renew.js";
import { LEAK_ACTOR, parseSeenReport } from "./token_leaks.js";

/** The only roles that a channel-admin can issue (#214). */
const CHANNEL_ADMIN_ISSUES: readonly Role[] = ["reader", "sender", "worker", "coordinator"];

/** The WebSocket close code for a stream whose token is revoked or expired (a private code, RFC 6455 section 7.4.2). */
export const CLOSE_TOKEN_ENDED = 4401;

/** The action of each internal path of the channel object. */
const ACTIONS: Record<string, Action> = {
  "/backup/export": "recover",
  "/backup/restore": "recover",
  "/recovery/begin": "recover",
  "/recovery/end": "recover",
  "/console": "console",
  // The console allow-list (#121). A channel-admin can read it; only an admin can change it.
  "/console/allow": "admin",
  // The access requests of outside accounts (#336). A channel-admin can read them; only an admin can decide.
  "/access/requests": "admin",
  "/inbox": "read",
  "/send": "send",
  "/replay": "read",
  "/identity": "identify",
  // Each token can end itself: the CLI revokes a new token that it cannot store (#254).
  "/identity/revoke": "identify",
  "/presence": "presence",
  // Each agent token reports its own preflight result (#265).
  "/preflight": "preflight",
  // Each agent token reports its own host snapshot (#364) with the preflight rule; each reader of presence reads them.
  "/host": "preflight",
  "/host/read": "presence",
  // Issue #355: each reader reads the model records and the tally; each agent adds events for its own model.
  "/model": "presence",
  "/model/record": "preflight",
  "/stream": "stream",
  "/lease/take": "lease",
  "/lease/next": "lease",
  // The build slots of #389 are leases of the caller; the list is a lease list.
  "/lease/build": "lease",
  "/lease/build/list": "list_leases",
  "/lease/build/release": "lease",
  "/lease/release": "lease",
  "/lease/heartbeat": "lease",
  "/lease/list": "list_leases",
  // Issue #332: each reader reads the Churning box; an admin or a person clears one item.
  "/churn/list": "read",
  "/churn/clear": "churn_clear",
  "/bridge/lease": "bridge",
  "/profiles": "admin",
  "/profile": "profile",
  // An agent reports its own loop status (#268) with the same role rule as its own profile.
  "/status": "profile",
  "/aliases": "admin",
  "/audit": "audit",
  "/metrics": "metrics",
  "/login/config": "admin",
  // Each token reads the channel notes; an admin or a channel-admin sets them (#338).
  "/notes": "identify",
  "/notes/set": "admin",
  // Each token reads the process version (#517); process_version.ts checks the role of a set; each agent reports its own read.
  "/process": "identify",
  "/process/set": "identify",
  "/process/read": "preflight",
  "/runners": "presence", // #304: the list; runner_service.ts checks each other operation.
  "/runners/admin": "admin",
  "/tokens/issue": "admin",
  "/tokens/list": "admin",
  "/tokens/revoke": "admin",
};

/** Each internal path that `actionOf` knows. A test walks each one that a console session can use (#121). */
export const ACTION_PATHS: readonly string[] = Object.keys(ACTIONS);

export function actionOf(path: string): Action | undefined {
  return Object.hasOwn(ACTIONS, path) ? ACTIONS[path] : undefined;
}

/** What the channel object does after a token route: close the streams of these token ids, or each stream. */
export interface DeskResult {
  response: Response;
  closeTokens: string[];
  closeAll: boolean;
  auditLine?: string;
}

function isRecord(value: unknown): value is Record<string, unknown> {
  return typeof value === "object" && value !== null && !Array.isArray(value);
}

export class Gate {
  constructor(
    private readonly tokens: TokenTable,
    private readonly audit: AuditLog,
    private readonly onAdmit?: (caller: Caller, version: string | null, now: number) => void,
    private readonly sessions?: ConsoleSessions,
  ) {}

  /**
   * Check the GitHub permission of a console session in use again, every 15
   * minutes (#154). The channel object awaits it once before each route, so
   * a loss of permission refuses this request. `admit` refuses a session
   * whose check is still due (#121). It never throws.
   */
  recheck(header: string | null, now: number): Promise<void> {
    return this.sessions?.recheck(decodeCredential(header), now) ?? Promise.resolve();
  }

  /** The `console/renew` route (#381). It does not admit: a suspended session must be able to renew. */
  renew(header: string | null, now: number): Promise<Response> {
    const ended = (refusal: Refusal, id: string) => this.ended(refusal, id, now);
    return serveRenewal(decodeCredential(header), now, this.tokens, this.sessions, ended);
  }

  /** The refusal of an ended token. An ended console session says why (#154); an agent token keeps the old text. */
  private ended(refusal: Refusal, id: string, now: number): Result<Caller> {
    if (refusal.status !== 401 || refusal.message === "bad token" || this.sessions === undefined)
      return { ok: false, refusal };
    const why = this.sessions.endedReason(id, now, (token) => this.audit.revokeReasons(now).get(token));
    return why === undefined ? { ok: false, refusal } : refuse(401, "unauthorized", `session ended: ${why}`);
  }

  /**
   * Find the caller and check that its role permits the action. The token
   * check reads the table on each request, so a revocation works at once.
   * `ownRevoke` marks the revoke of the own token: it only lowers access, so a
   * suspended session can use it, with the "identify" action only (#303).
   */
  admit(header: string | null, action: Action, now: number, ownRevoke = false): Result<Caller> {
    const credential = decodeCredential(header);
    if (credential === null) {
      console.error("coor: the Worker sent no good credential");
      return refuse(500, "internal", "the broker could not complete the request");
    }
    let caller: Caller;
    if (credential.kind === "web") {
      if (action !== "console" && !((action === "send" || action === "churn_clear") && credential.writable))
        return refuse(403, "forbidden", "web console scope refuses this request");
      const actor = `web-console:${credential.user}`;
      caller = {
        agent: `web-console-${credential.user}`,
        role: "console",
        token: null,
        expires: null,
        limits: null,
        actor,
        legacySender: actor,
        fullDetails: credential.writable,
      };
    } else if (credential.kind === "secret") {
      // The admin secret is not an agent: it can use the token routes only.
      if (action !== "admin") return refuse(403, "forbidden", "the admin secret can use the token routes only");
      caller = { agent: "", role: "admin", token: null, expires: null, limits: null, actor: "admin secret" };
    } else if (credential.kind === "dev") {
      if (credential.role === "console") return refuse(403, "forbidden", "console requires GitHub login");
      caller = {
        agent: credential.agent,
        role: credential.role,
        token: null,
        expires: null,
        limits: null,
        actor: `dev:${credential.agent}`,
      };
    } else {
      const token = this.tokens.check(credential.id, credential.hash, now);
      if (!token.ok) return this.ended(token.refusal, credential.id, now);
      const { id, agent, role, expires, limits } = token.value;
      // A suspended console session gets no request served until a good GitHub check resumes it (#303).
      const held = this.sessions?.held(id);
      const ending = held !== undefined && ownRevoke && action === "identify";
      if (held !== undefined && !ending)
        return refuse(403, "session_suspended", `session suspended: ${held.reason}. ${held.hint}`);
      // The one point that admits a console session (#121): no route serves it while its GitHub check is due.
      // `recheck` before the admission makes the check; a route that skips it gets this refusal.
      if (!ending && this.sessions?.checkDue(id, now) === true)
        return refuse(401, "unauthorized", "the console permission check is due; send the request again");
      if (agent.startsWith("web-console.") || agent.startsWith("web-console-"))
        return refuse(403, "forbidden", "this agent name is reserved for the web console");
      caller = { agent, role, token: id, expires, limits, actor: `${agent} (token ${id})` };
    }
    if (!permits(caller.role, action)) {
      return refuse(403, "forbidden", `the role "${caller.role}" does not permit this request`);
    }
    if (caller.role === "console" && caller.token !== null) this.sessions?.used(caller.token, now);
    this.onAdmit?.(caller, credential.client_version ?? null, now);
    return { ok: true, value: caller };
  }

  /** The refusal of a send by the limits of the token, or null. `retryAfter` is in seconds. */
  sendRefusal(caller: Caller, bodyBytes: number, now: number): { refusal: Refusal; retryAfter?: number } | null {
    if (caller.token === null || caller.limits === null) return null;
    if (bodyBytes > caller.limits.body_bytes) {
      return {
        refusal: {
          status: 413,
          code: "too_large",
          message: `the message body is longer than the ${caller.limits.body_bytes} bytes of this token`,
        },
      };
    }
    const wait = this.tokens.sendWait(caller.token, caller.limits.messages_per_minute, now);
    if (wait === 0) return null;
    return {
      refusal: {
        status: 429,
        code: "rate_limited",
        message: `this token can send ${caller.limits.messages_per_minute} messages in one minute`,
      },
      retryAfter: wait,
    };
  }

  /** Count one stored message against the rate of the token. */
  sent(caller: Caller, now: number): void {
    if (caller.token !== null) this.tokens.countSend(caller.token, now);
  }

  /** The refusal of a new stream when the token has `open` streams, or null. */
  streamRefusal(caller: Caller, open: number): Refusal | null {
    if (caller.limits === null || open < caller.limits.streams) return null;
    return { status: 429, code: "rate_limited", message: `this token can have ${caller.limits.streams} open streams` };
  }

  /** The answer of the audit route. An agent filter also finds the token entries of each kept token of that agent. */
  auditHistory(params: URLSearchParams, now: number): Response {
    return this.audit.serve(params, now, (agent) => this.tokens.idsOf(agent));
  }

  /** The token list. An ended token says why: `expired`, or `revoked by <actor>` and the reason from the audit history (NeoTech/agent-swarm#155). */
  private tokenList(now: number): TokenInfo[] {
    const reasons = this.audit.revokeReasons(now);
    const consoles = this.sessions?.infos() ?? new Map<string, SessionInfo>();
    return this.tokens.list(now).map((listed) => {
      const info = consoles.get(listed.token_id);
      // A console session shows its GitHub login, last use and last check (#154).
      const token = info === undefined ? listed : { ...listed, console: info };
      if (token.state === "expired") return { ...token, ended: "expired" };
      if (token.state !== "revoked") return token;
      const reason = reasons.get(token.token_id);
      return {
        ...token,
        ended: `revoked by ${token.revoked_by ?? "unknown"}`,
        ...(reason === undefined ? {} : { revoke_reason: reason }),
      };
    });
  }

  /**
   * The leak check of the Worker found token texts in a request (#154). Each
   * one whose hash matches a live token is revoked now, with the place in the
   * reason of the audit entry. A text that is not a live token of this
   * channel changes nothing and is not named. Call it inside one storage
   * transaction (ChannelAdmin.seen), so that each revoke has its audit entry.
   */
  seen(report: unknown, now: number): DeskResult {
    const parsed = parseSeenReport(report);
    if (parsed === null) {
      console.error("coor: the Worker sent a bad leak report");
      return { response: errorResponse(500, "internal", "bad leak report"), closeTokens: [], closeAll: false };
    }
    const { channel, sender, parts } = parsed;
    // The sender is named only if its token is live: a request cannot put a false name in the audit history.
    // It is checked once, before any revoke, so a leak of its own token in one part keeps its name on each part.
    const from = sender === null ? undefined : this.tokens.check(sender.id, sender.hash, now);
    const by = from?.ok === true ? ` sent by ${from.value.agent}` : "";
    const ids: string[] = [];
    const lines: string[] = [];
    for (const { place, found } of parts) {
      for (const token of found) {
        const live = this.tokens.check(token.id, token.hash, now);
        if (!live.ok) continue;
        ids.push(...(this.tokens.revoke({ token_id: token.id }, LEAK_ACTOR, now) ?? []));
        const what = `token ${token.id} (${live.value.role})`;
        const why = `token seen in ${place}${by}`;
        lines.push(this.audit.record(LEAK_ACTOR, "token_revoke", what, why, now, { channel, token_ids: [token.id] }));
      }
    }
    return {
      response: Response.json({ revoked: ids }),
      closeTokens: ids,
      closeAll: false,
      ...(lines.length === 0 ? {} : { auditLine: lines.join("\n") }),
    };
  }

  /**
   * Revoke the token of the caller and no other token (#254). A credential
   * that is not a token (the admin secret, a dev identity) gets 400. The
   * channel object runs this in one storage transaction with its audit entry.
   */
  revokeOwn(command: unknown, caller: Caller, now: number): DeskResult {
    const done = (response: Response, closeTokens: string[] = []): DeskResult => ({
      response,
      closeTokens,
      closeAll: false,
    });
    if (caller.token === null) return done(errorResponse(400, "bad_request", "only a token can revoke itself"));
    const channel =
      isRecord(command) && typeof command["channel"] === "string" ? parseChannelName(command["channel"]) : null;
    if (channel === null || !channel.ok) {
      console.error("coor: the Worker sent a bad token command");
      return done(errorResponse(500, "internal", "the broker could not complete the request"));
    }
    const ids = this.tokens.revoke({ token_id: caller.token }, caller.actor, now) ?? [];
    const auditLine = this.audit.record(
      caller.actor,
      "token_revoke",
      `token ${caller.token}: ${ids.length} revoked`,
      "revoked by its holder",
      now,
      { channel: channel.key, token_ids: ids },
    );
    return { ...done(Response.json({ revoked: ids }), ids), auditLine };
  }

  /** Serve one token route. The Worker validated the input; the object checks its form again. */
  desk(path: string, command: unknown, caller: Caller, now: number): DeskResult {
    const done = (response: Response, closeTokens: string[] = [], closeAll = false): DeskResult => ({
      response,
      closeTokens,
      closeAll,
    });
    const bad = (): DeskResult => {
      console.error("coor: the Worker sent a bad token command");
      return done(errorResponse(500, "internal", "the broker could not complete the request"));
    };
    if (path === "/tokens/list") return done(Response.json({ tokens: this.tokenList(now) }));
    if (!isRecord(command) || typeof command["channel"] !== "string") return bad();
    const channel = parseChannelName(command["channel"]);
    if (!channel.ok) return bad();
    if (path === "/tokens/issue") {
      const { id, hash, input } = command;
      if (typeof id !== "string" || !TOKEN_ID_RE.test(id) || typeof hash !== "string" || !HASH_RE.test(hash))
        return bad();
      const checked = parseIssueBody(JSON.stringify(input));
      if (!checked.ok) return bad();
      if (LOGIN_AGENT.test(checked.value.agent))
        return done(errorResponse(400, "bad_request", "this agent name is reserved for GitHub login"));
      if (caller.role === "channel-admin" && !CHANNEL_ADMIN_ISSUES.includes(checked.value.role)) {
        // An allowlist: a new role is refused until it is added here. A bridge token takes leases
        // for any GitHub login, so only an admin issues it (#214).
        return done(errorResponse(403, "forbidden", "a channel-admin can issue agent roles only"));
      }
      const issued = this.tokens.issue(id, hash, checked.value, caller.actor, now);
      if (!issued.ok) return done(refusalResponse(issued.refusal));
      // The line has the token id and no secret.
      const auditLine = this.audit.record(
        caller.actor,
        "token_issue",
        `token ${id} (${issued.value.role}) for ${issued.value.agent}`,
        checked.value.reason,
        now,
        { channel: channel.key, token_ids: [id] },
      );
      return { ...done(Response.json(issued.value, { status: 201 })), auditLine };
    }
    const target = parseRevokeBody(JSON.stringify(command["target"]));
    if (!target.ok) return bad();
    const ids =
      "console_login" in target.value
        ? (this.sessions?.idsOfLogin(target.value.console_login) ?? []).flatMap(
            (id) => this.tokens.revoke({ token_id: id }, caller.actor, now) ?? [],
          )
        : this.tokens.revoke(target.value, caller.actor, now);
    if (ids === null) return done(errorResponse(404, "not_found", "the channel has no token with this id"));
    const all = "all" in target.value;
    const what =
      "all" in target.value
        ? "each token of the channel"
        : "agent" in target.value
          ? `each token of ${target.value.agent}`
          : "console_login" in target.value
            ? `each console session of ${target.value.console_login}`
            : `token ${target.value.token_id}`;
    const auditLine = this.audit.record(
      caller.actor,
      all ? "kill_switch" : "token_revoke",
      `${what}: ${ids.length} revoked`,
      target.value.reason,
      now,
      { channel: channel.key, token_ids: ids },
    );
    return { ...done(Response.json({ revoked: ids }), ids, all), auditLine };
  }
}
