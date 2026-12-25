// Channel metadata and token administration using Cloudflare SQLite transactions; issue #119 and docs/permissions.md.
import type { Aliases } from "./aliases.js";
import type { AuditLog } from "./audit.js";
import { type DeskResult, Gate, actionOf } from "./gate.js";
import type { LogStorage } from "./log.js";
import { Profiles } from "./profiles.js";
import { type Caller, parseIssueBody } from "./token_rules.js";
import { record } from "./github_login.js";
import { errorResponse } from "./protocol.js";
import { ConsoleAllowList } from "./console_allow.js";
import { AccessRequests, type EndedAccess } from "./access_requests.js";
import { endSignIn, endedText, ensureLoginPolicy, finishOldKillSwitch } from "./kill_switch.js";
import type { ConsoleSessions } from "./console_sessions.js";
import { ChannelNotes } from "./channel_notes.js";
import type { RunnerService } from "./runner_service.js";

export class ChannelAdmin {
  readonly profiles: Profiles;
  private readonly allowList: ConsoleAllowList;
  private readonly notes: ChannelNotes;
  private readonly access: AccessRequests;
  constructor(
    private readonly storage: LogStorage,
    private readonly gate: Gate,
    private readonly audit: AuditLog,
    private readonly aliases: Aliases,
    sessions?: ConsoleSessions,
    private readonly runners?: RunnerService,
  ) {
    this.profiles = new Profiles(storage);
    this.notes = new ChannelNotes(storage);
    this.allowList = new ConsoleAllowList(storage, audit, (login) => sessions?.checkSoon(login));
    this.access = new AccessRequests(storage, audit);
    ensureLoginPolicy(storage.sql);
    finishOldKillSwitch(storage, audit, this.access, Date.now());
  }
  /** The leak report of the Worker (#154): each revoke and its audit entry change in one transaction, or nothing changes. */
  seen(report: unknown, now: number): DeskResult {
    return this.storage.transactionSync(() => this.gate.seen(report, now));
  }

  serve(request: Request, value: unknown, caller: Caller, now: number): DeskResult | null {
    const url = new URL(request.url),
      path = url.pathname;
    if (path === "/profiles" || path === "/profile")
      return {
        response: this.profiles.serve(
          request.method,
          value,
          url.searchParams.get("agent_id"),
          caller,
          path === "/profile",
          now,
          this.audit,
        ),
        closeTokens: [],
        closeAll: false,
      };
    if (path === "/aliases")
      return {
        response: this.aliases.serve(request.method, value, caller.actor, now, this.audit),
        closeTokens: [],
        closeAll: false,
      };
    if (path === "/notes" && request.method === "GET")
      return { response: this.notes.show(), closeTokens: [], closeAll: false };
    if (path === "/notes/set" && request.method === "POST")
      return { ...this.notes.set(value, caller.actor, now, this.audit), closeTokens: [], closeAll: false };
    if (path === "/console/allow")
      return { ...this.allowList.serve(request.method, value, caller, now), closeTokens: [], closeAll: false };
    if (path === "/access/requests")
      return { ...this.access.serve(request.method, value, caller, now), closeAll: false };
    if (path === "/identity/revoke" && request.method === "POST")
      return this.storage.transactionSync(() => this.gate.revokeOwn(value, caller, now));
    if (actionOf(path) !== "admin") return null;
    return this.storage.transactionSync(() => {
      if (path === "/tokens/issue") {
        const input = parseIssueBody(JSON.stringify(record(value)["input"]));
        if (input.ok && input.value.owner !== undefined && !this.profiles.available(input.value.agent))
          return {
            response: errorResponse(409, "profile_limit", "the channel has too many profiles"),
            closeTokens: [],
            closeAll: false,
          };
      }
      const channel = String(record(value)["channel"]);
      let ended: EndedAccess | undefined;
      const result = this.gate.desk(path, value, caller, now, () => {
        // The kill switch also turns the sign-in off and ends the approvals of outside accounts (#642).
        ended = endSignIn(this.storage.sql, this.access, caller.actor, channel, now);
        return endedText(ended);
      });
      if (result.closeAll) {
        // The kill switch also takes the approval of each runner host (#304).
        const lines = this.runners?.revokeAll(channel, caller, now) ?? [];
        result.auditLine = [result.auditLine, ...(ended?.lines ?? []), ...lines]
          .filter((line) => line !== undefined)
          .join("\n");
        const answer = { revoked: result.closeTokens, login: "off", access_ended: ended?.logins ?? [] };
        result.response = Response.json(answer);
      }
      if (path === "/tokens/issue" && result.response.status === 201) {
        const input = (value as { input: { agent: string; owner?: string } }).input;
        if (input.owner !== undefined && this.profiles.assign(input.agent, input.owner)) {
          const profileLine = this.audit.record(caller.actor, "profile_set", input.agent, "owner", now);
          result.auditLine = result.auditLine === undefined ? profileLine : `${result.auditLine}\n${profileLine}`;
        }
      }
      return result;
    });
  }
}
