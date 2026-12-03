// coor channel Durable Object: one object for each channel holds the message log, the leases and the WebSocket readers (docs/protocol.md, sections 5 and 7 to 9); Cloudflare Durable Objects docs (SQLite storage, WebSocket Hibernation API, alarms), RFC 6455.

import { bridgeLease } from "./bridge_desk.js";
import { ChannelAdmin } from "./channel_admin.js";
import { Aliases } from "./aliases.js";
import { serveDirectory } from "./channel_directory.js";
import { sendChannel } from "./channel_send.js";
import { ConsoleDesk, leaseEvent } from "./console_desk.js";
import { ConsoleSessions, githubVerifier } from "./console_sessions.js";
import { AuditLog } from "./audit.js";
import { closeSocket, describe, sendFrame } from "./socket_output.js";
import { type SocketState, internalLease, leaseTimes, socketState } from "./commands.js";
import { AUTH_HEADER } from "./forward.js";
import { Gate, actionOf } from "./gate.js";
import type { Env } from "./index.js";
import { type DeskAnswer, LeaseDesk } from "./lease_desk.js";
import { LoginDesk } from "./login_desk.js";
import { MessageLog } from "./log.js";
import { Operations } from "./operations.js";
import { presence } from "./presence.js";
import { parseNextBody } from "./next_rules.js";
import { type Envelope, type Refusal, errorResponse, refusalResponse } from "./protocol.js";
import { type Caller, permits } from "./token_rules.js";
import { SEEN_PATH } from "./token_leaks.js";
import { TokenTable } from "./token_table.js";
import { parseClientFrame, parseReplayQuery } from "./validate.js";
import { subscribe } from "./stream_replay.js";
import { Metrics } from "./metrics.js";
import { serveHttpMetrics } from "./http_metrics.js";
import { WorkflowDesk } from "./workflow_desk.js";
import { runAlarmWork, scheduleChannelAlarm } from "./channel_alarm.js";
import { leaseListBody, serveQueue, queueTick } from "./workflow_service.js";

export class Channel implements DurableObject {
  private readonly admin: ChannelAdmin;
  private readonly aliases: Aliases;
  private readonly console: ConsoleDesk;
  private readonly metrics: Metrics;
  private readonly ops: Operations;
  private readonly audit: AuditLog;
  private readonly log: MessageLog;
  private readonly desk: LeaseDesk;
  private readonly gate: Gate;
  private readonly login: LoginDesk;
  private readonly workflow: WorkflowDesk;

  constructor(
    private readonly state: DurableObjectState,
    env: Env,
  ) {
    this.aliases = new Aliases(state.storage);
    this.metrics = new Metrics(state.storage);
    this.log = new MessageLog(state.storage);
    this.audit = new AuditLog(state.storage);
    this.workflow = new WorkflowDesk(state.storage, this.log, this.audit);
    this.ops = new Operations(state.storage, this.log);
    this.desk = new LeaseDesk(state.storage, this.log, leaseTimes(env), this.audit);
    const tokens = new TokenTable(state.storage);
    this.console = new ConsoleDesk(state.storage, this.log);
    const sessions = new ConsoleSessions(state.storage, tokens, this.audit, githubVerifier(env));
    this.gate = new Gate(tokens, this.audit, (c, version, now) => this.console.admitted(c, version, now), sessions);
    this.admin = new ChannelAdmin(state.storage, this.gate, this.audit, this.aliases, sessions);
    this.login = new LoginDesk(state.storage.sql, tokens, this.audit, this.admin.profiles, sessions);
  }

  async fetch(request: Request): Promise<Response> {
    const url = new URL(request.url);
    try {
      const directory = await serveDirectory(request, this.state.storage.sql);
      if (directory !== null) return directory;
      const telemetry = await serveHttpMetrics(request, this.metrics);
      if (telemetry !== null) return telemetry;
      const login = await this.login.serve(url.pathname, request, this.state.storage);
      if (login !== undefined) return login;
      // The GitHub check of a console session runs once here, before each route that admits a caller (#121).
      // Gate.admit refuses a session whose check is still due, so no route can skip this.
      const header = request.headers.get(AUTH_HEADER);
      await this.gate.recheck(header, Date.now());
      if (url.pathname === "/health" && request.method === "GET") {
        if (header !== null) {
          const admitted = this.gate.admit(header, "read", Date.now());
          if (!admitted.ok) return refusalResponse(admitted.refusal);
        }
        return Response.json({ last_seq: this.log.lastSeq(), broker_time: new Date().toISOString() });
      }
      if (url.pathname === "/workflow" && request.method === "POST")
        return await serveQueue(
          request,
          this.state.storage,
          this.workflow,
          this.gate,
          (message, now) => this.broadcast(message, now),
          () => this.scheduleAlarm(),
        );
      if (url.pathname === SEEN_PATH && request.method === "POST") {
        // The leak check of the Worker (#154). Only the Worker reaches this path; the token hashes are the proof.
        const seen = this.admin.seen(await request.json(), Date.now());
        if (seen.auditLine !== undefined) console.log(seen.auditLine);
        if (seen.closeTokens.length > 0) this.closeStreams(new Set(seen.closeTokens), "token revoked");
        return seen.response;
      }
      const action = actionOf(url.pathname);
      if (action === undefined) return errorResponse(404, "not_found", "unknown route");
      const command: unknown = request.method === "POST" ? await request.json() : null;
      // No await from here to the work: a revocation cannot go between the check of the token and the work.
      const now = Date.now();
      const admitted = this.gate.admit(header, action, now);
      if (!admitted.ok) return refusalResponse(admitted.refusal);
      const caller = admitted.value;
      if (url.pathname === "/inbox") {
        if (request.method !== "GET" && request.method !== "POST")
          return errorResponse(405, "method_not_allowed", "inbox needs GET or POST");
        this.console.seen(caller.agent, caller.role, now);
        const response = this.console.inbox(
          caller,
          url.searchParams,
          request.method === "POST" ? (command ?? {}) : null,
          now,
        );
        await this.scheduleAlarm();
        return response;
      }
      if (url.pathname === "/console" && request.method === "GET") {
        const query = parseReplayQuery(url.searchParams);
        if (!query.ok) return refusalResponse(query.refusal);
        return this.console.response(
          query.value.after,
          this.state.getWebSockets(),
          now,
          this.metrics,
          this.workflow,
          caller.fullDetails !== false,
        );
      }
      if (url.pathname === "/login/config")
        return request.method === "GET" ? this.login.config() : this.login.configure(command);
      if (action === "audit" && request.method === "GET") return this.gate.auditHistory(url.searchParams, now);
      if (action === "metrics" && request.method === "GET") {
        const streams = (await presence(this.state.getWebSockets(), now).json<{ streams: { agent_id: string }[] }>())
          .streams;
        return Response.json(
          { ...this.metrics.snapshot(now), gauges: this.metrics.gauges(streams, now, this.workflow) },
          { headers: { "Cache-Control": "no-store" } },
        );
      }
      if (url.pathname.startsWith("/backup/") || url.pathname.startsWith("/recovery/")) {
        const answer = this.ops.serve(
          url.pathname,
          command,
          now,
          (m) => this.broadcast(m, Date.now()),
          () => this.gate.admit(header, action, Date.now()).ok,
        );
        await this.scheduleAlarm();
        return answer;
      }
      if (this.ops.recovery.active() && (action === "lease" || action === "bridge" || action === "force_release"))
        return errorResponse(503, "outage_active", "use the GitHub claim rules until recovery ends");
      const admin = this.admin.serve(request, command, caller, now);
      if (admin !== null) {
        if (admin.auditLine !== undefined) console.log(admin.auditLine);
        if (admin.closeAll || admin.closeTokens.length > 0)
          this.closeStreams(admin.closeAll ? null : new Set(admin.closeTokens), "token revoked");
        return admin.response;
      }
      if (url.pathname === "/send" && request.method === "POST") {
        const response = sendChannel(
          command,
          caller,
          now,
          this.state.storage,
          this.log,
          this.gate,
          this.console,
          this.audit,
          (m, time) => this.broadcast(m, time),
        );
        await this.scheduleAlarm();
        return response;
      }
      if (url.pathname === "/identity" && request.method === "GET")
        return Response.json({ role: caller.role, agent: caller.agent }, { headers: { "Cache-Control": "no-store" } });
      if (url.pathname === "/preflight") {
        const answer = this.console.preflight.serve(
          request.method,
          command,
          caller,
          now,
          this.aliases.name(caller.agent),
          this.workflow.snapshot(),
        );
        if (answer.ok) this.console.seen(caller.agent, caller.role, now);
        return answer;
      }
      if (url.pathname === "/presence" && request.method === "GET")
        return presence(this.state.getWebSockets(), now, this.aliases, this.console.versions, () =>
          this.console.activityTimes(),
        );
      if (url.pathname === "/replay" && request.method === "GET") {
        const query = parseReplayQuery(url.searchParams);
        if (!query.ok) return refusalResponse(query.refusal);
        const replay = this.log.replay(query.value.after, query.value.limit, now);
        return Response.json({
          ...replay,
          messages: replay.messages.map((m) => this.aliases.message(m)),
          inbox_after: this.console.pendingAfter(caller.agent, now),
        });
      }
      if (url.pathname === "/stream" && request.method === "GET") {
        const response = this.openStream(request, caller, now);
        await this.scheduleAlarm();
        return response;
      }
      if ((url.pathname.startsWith("/lease/") || url.pathname === "/bridge/lease") && request.method === "POST") {
        const response = await this.lease(url.pathname, command, caller, now);
        if (response.ok) this.console.seen(caller.agent, caller.role, now, leaseEvent(url.pathname));
        return response;
      }
    } catch (error) {
      console.error("coor: channel request failed:", error instanceof Error ? error.name : "unknown error");
      return errorResponse(500, "internal", "the broker could not complete the request");
    }
    return errorResponse(404, "not_found", "unknown route");
  }

  /** The lease routes. The table and the log change in one synchronous step, so two takes cannot both succeed. */
  private async lease(path: string, value: unknown, caller: Caller, now: number): Promise<Response> {
    const command = internalLease(value);
    let answer: DeskAnswer | null = null;
    // The lease limit of the token, less the queue leases of its agent.
    const left = () =>
      caller.limits === null ? null : Math.max(0, caller.limits.leases - this.workflow.held(caller.agent, now));
    // The GitHub bridge holds leases for `github:<login>` agents only (NeoTech/agent-swarm#202).
    if (path === "/bridge/lease") answer = bridgeLease(this.desk, value, caller, now);
    else if (command === null) {
      console.error("coor: the Worker sent a bad lease command");
    } else if (path === "/lease/next") {
      // The Worker validated the request. A second parse here refuses a command of a different form.
      const input = parseNextBody(JSON.stringify((value as Record<string, unknown>)["next"] ?? null));
      // The holder is the agent of the token. The lease limit of the token applies as for a take.
      if (input.ok) answer = this.desk.next(command.channel, caller.agent, input.value, now, left());
      else console.error("coor: the Worker sent a bad dispatcher command");
    } else if (path === "/lease/take" && command.take !== null) {
      // The holder is the agent of the token. The token sets how many leases it can hold.
      if (command.take.key === "review" && this.workflow.hasReviews(now))
        return errorResponse(409, "lease_held", "review queue entries exist: use coor queue");
      answer = this.desk.take(command.channel, caller.agent, command.take, now, left());
    } else if (path === "/lease/release" && command.key !== null) {
      // A coordinator must say why it ends the lease of a different agent. An admin can (docs/permissions.md, section 1).
      const force = permits(caller.role, "force_release")
        ? { actor: caller.actor, reason: command.reason, needsReason: !permits(caller.role, "admin") }
        : null;
      // Issue #264: the holder can say why it releases its own lease; an old client sends no reason.
      answer = this.desk.release(command.channel, caller.agent, command.key, now, force, undefined, command.reason);
    } else if (path === "/lease/heartbeat") {
      answer = this.desk.heartbeat(command.channel, caller.agent, now);
      this.workflow.heartbeat(caller.agent, now);
    } else if (path === "/lease/list") {
      answer = this.desk.list(command.channel, now);
      answer.messages.push(...queueTick(this.state.storage, this.log, this.workflow, now));
      answer.body = leaseListBody(answer.body, this.workflow.snapshot());
    }
    if (answer === null) return errorResponse(500, "internal", "the broker could not complete the request");
    if (path === "/lease/release") answer.messages.push(...queueTick(this.state.storage, this.log, this.workflow, now));
    if (answer.auditLine !== undefined) console.log(answer.auditLine);
    for (const message of answer.messages) this.broadcast(message, now);
    await this.scheduleAlarm();
    return Response.json(answer.body, { status: answer.status });
  }

  private broadcast(message: Envelope, now: number): void {
    const frame = JSON.stringify(this.aliases.message(message));
    for (const ws of this.state.getWebSockets()) {
      const state = socketState(ws);
      if (state === null) {
        // A stream with no good state (from an older broker version) must not stay open and silent: the reader connects again and replays from its cursor.
        closeSocket(ws, "no reader state", 1011);
        continue;
      }
      if (!state.subscribed) continue;
      if (state.expires !== null && now >= state.expires) {
        closeSocket(ws, "token expired");
        continue;
      }
      sendFrame(ws, frame);
    }
  }

  /** Close the streams of the given token ids, or each stream for null. A revoked agent gets no more messages. */
  private closeStreams(tokens: Set<string> | null, reason: string): void {
    for (const ws of this.state.getWebSockets()) {
      const token = socketState(ws)?.token ?? null;
      if (tokens === null || (token !== null && tokens.has(token))) closeSocket(ws, reason);
    }
  }

  private sendRefusal(ws: WebSocket, refusal: Refusal): void {
    sendFrame(ws, JSON.stringify({ op: "error", error: { code: refusal.code, message: refusal.message } }));
  }

  private openStream(request: Request, caller: Caller, now: number): Response {
    if (request.headers.get("Upgrade")?.toLowerCase() !== "websocket") {
      return errorResponse(426, "upgrade_required", "the stream needs a WebSocket upgrade");
    }
    const open = this.state
      .getWebSockets()
      .filter((ws) => caller.token !== null && socketState(ws)?.token === caller.token).length;
    const limited = this.gate.streamRefusal(caller, open);
    if (limited !== null) return refusalResponse(limited);
    const pair = new WebSocketPair();
    const state: SocketState = {
      agent: caller.agent,
      subscribed: false,
      role: caller.role,
      token: caller.token,
      expires: caller.expires,
      connectedAt: now,
      lastSeen: now,
    };
    this.state.acceptWebSocket(pair[1]);
    pair[1].serializeAttachment(state);
    this.console.seen(caller.agent, caller.role, now, "connect");
    return new Response(null, { status: 101, webSocket: pair[0] });
  }

  async webSocketMessage(ws: WebSocket, frame: string | ArrayBuffer): Promise<void> {
    try {
      const state = socketState(ws);
      if (state === null) {
        ws.close(1011, "no reader state");
        return;
      }
      const now = Date.now();
      if (state.expires !== null && now >= state.expires) {
        closeSocket(ws, "token expired");
        return;
      }
      const parsed = parseClientFrame(frame);
      if (!parsed.ok) {
        this.sendRefusal(ws, parsed.refusal);
        return;
      }
      if (parsed.value.op === "heartbeat") {
        ws.serializeAttachment({ ...state, lastSeen: now } satisfies SocketState);
        this.console.seen(state.agent, state.role, now);
        // `coor monitor` sends the heartbeat with each role. A role that cannot hold a lease renews nothing.
        if (!permits(state.role, "lease") || this.ops.recovery.active()) {
          sendFrame(ws, JSON.stringify({ op: "heartbeat", leases: [], now: new Date(now).toISOString() }));
          return;
        }
        // One heartbeat renews each lease of this agent. Nothing goes into the log, except an expiry that the call finds.
        const answer = this.desk.heartbeat(null, state.agent, now);
        this.workflow.heartbeat(state.agent, now);
        for (const message of answer.messages) this.broadcast(message, now);
        sendFrame(ws, JSON.stringify({ op: "heartbeat", ...(answer.body as object) }));
        await this.scheduleAlarm();
        return;
      }
      subscribe(this.log, ws, state, parsed.value.after, sendFrame, this.sendRefusal.bind(this), this.aliases);
    } catch (error) {
      console.error("coor: a stream frame failed:", describe(error));
      this.sendRefusal(ws, { status: 500, code: "internal", message: "the broker could not complete the request" });
    }
  }

  webSocketClose(ws: WebSocket, code: number): void {
    const state = socketState(ws);
    if (state !== null) this.console.seen(state.agent, state.role, Date.now(), "disconnect");
    // 1005 and 1006 are not legal in a close frame (RFC 6455, section 7.4.1).
    closeSocket(ws, "closed", code === 1005 || code === 1006 ? 1000 : code);
  }

  webSocketError(ws: WebSocket, error: unknown): void {
    console.warn("coor: a stream reader had an error:", describe(error));
    closeSocket(ws, "error", 1011);
  }

  // Keep an earlier alarm. The handler replaces the alarm that just ran.
  private async scheduleAlarm(notBefore = 0, replace = false): Promise<void> {
    await scheduleChannelAlarm(
      this.state.storage,
      this.log,
      this.desk,
      this.workflow,
      notBefore,
      replace,
      this.console.nextExpiry(),
    );
  }

  /** The alarm deletes old messages and expires each lease whose heartbeat stopped. No agent has to ask. */
  async alarm(): Promise<void> {
    const now = Date.now();
    const failed = runAlarmWork(this.state.storage, this.log, this.desk, this.workflow, this.console, now, (m) =>
      this.broadcast(m, now),
    );
    // After a failure the next try is not immediate, so a fault cannot make a busy loop.
    await this.scheduleAlarm(failed ? now + 1000 : 0, true);
  }
}
