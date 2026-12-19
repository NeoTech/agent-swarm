// coor channel Durable Object: one object for each channel holds the message log, the leases and the WebSocket readers (docs/protocol.md, sections 5 and 7 to 9); Cloudflare Durable Objects docs (SQLite storage, WebSocket Hibernation API, alarms), RFC 6455.

import { ChannelAdmin } from "./channel_admin.js";
import { Aliases } from "./aliases.js";
import { serveDirectory } from "./channel_directory.js";
import { sendChannel } from "./channel_send.js";
import { ConsoleDesk, leaseEvent } from "./console_desk.js";
import { serveChurn } from "./churn_clear.js";
import { ConsoleSessions, githubVerifier } from "./console_sessions.js";
import { githubRenewer } from "./console_renew.js";
import { AuditLog } from "./audit.js";
import { closeSocket, describe, sendFrame } from "./socket_output.js";
import { type SocketState, leaseTimes, socketState } from "./commands.js";
import { AUTH_HEADER } from "./forward.js";
import { Gate, actionOf } from "./gate.js";
import type { Env } from "./index.js";
import { LeaseDesk } from "./lease_desk.js";
import { leaseAnswer } from "./channel_lease.js";
import { LoginDesk } from "./login_desk.js";
import { MessageLog } from "./log.js";
import { Operations } from "./operations.js";
import { presence } from "./presence.js";
import { ModelTally } from "./agent_model.js";
import { metricsWithHosts, serveHost } from "./channel_host.js";
import { type Envelope, type Refusal, errorResponse, refusalResponse } from "./protocol.js";
import { type Caller, permits } from "./token_rules.js";
import { SEEN_PATH } from "./token_leaks.js";
import { TokenTable } from "./token_table.js";
import { parseClientFrame, parseReplayQuery } from "./validate.js";
import { RUNNERS_ADMIN_PATH, RUNNERS_PATH, RunnerService } from "./runner_service.js";
import { openStream } from "./stream_open.js";
import { subscribe } from "./stream_replay.js";
import { Metrics } from "./metrics.js";
import { serveHttpMetrics } from "./http_metrics.js";
import { WorkflowDesk } from "./workflow_desk.js";
import { runAlarmWork, scheduleChannelAlarm } from "./channel_alarm.js";
import { serveQueue } from "./workflow_service.js";
import { serveProcess } from "./process_version.js";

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
  private readonly tally: ModelTally;
  private readonly runners: RunnerService;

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
    this.tally = new ModelTally(state.storage);
    const sessions = new ConsoleSessions(state.storage, tokens, this.audit, githubVerifier(env), githubRenewer(env));
    this.gate = new Gate(tokens, this.audit, (c, version, now) => this.console.admitted(c, version, now), sessions);
    this.runners = new RunnerService(state.storage, this.audit, this.log);
    this.admin = new ChannelAdmin(state.storage, this.gate, this.audit, this.aliases, sessions, this.runners);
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
      if (url.pathname === "/console/renew" && request.method === "POST") return this.gate.renew(header, Date.now());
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
      const ownRevoke = url.pathname === "/identity/revoke" && request.method === "POST";
      const admitted = this.gate.admit(header, action, now, ownRevoke);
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
      if (url.pathname.startsWith("/churn/"))
        return serveChurn(url.pathname, command, caller, now, this.state.storage, this.workflow, this.audit);
      if (url.pathname === "/login/config")
        return request.method === "GET" ? this.login.config() : this.login.configure(command);
      if (action === "audit" && request.method === "GET") return this.gate.auditHistory(url.searchParams, now);
      // Issue #364: the /metrics answer has the host gauges of each agent, with the stale mark.
      if (action === "metrics" && request.method === "GET")
        return await metricsWithHosts(this.state.getWebSockets(), now, this.metrics, this.workflow, this.console);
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
      if ((url.pathname === RUNNERS_PATH || url.pathname === RUNNERS_ADMIN_PATH) && request.method === "POST") {
        // Runner enrolment (#304): the event with a wrapped unlock key goes to the readers after the commit.
        const answer = this.runners.serve(url.pathname, command, caller, now, (m) => this.broadcast(m, now));
        await this.scheduleAlarm();
        return answer;
      }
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
      // Issue #517: the process version; a new version appends one event to `all`.
      const process = serveProcess(url.pathname, request.method, command, caller, now, {
        process: this.console.process,
        audit: this.audit,
        log: this.log,
      });
      if (process !== null) {
        if (process.auditLine !== undefined) console.log(process.auditLine);
        for (const message of process.messages) this.broadcast(message, now);
        return process.response;
      }
      if (url.pathname === "/status" && request.method === "POST") {
        const response = this.console.status(caller, command, now);
        // Issue #420: a job that is already past a trigger when a request comes gets its notice at once.
        // The change is stored: a failed notice is a log line, not an error of the request. The alarm sends it later.
        try {
          for (const message of this.console.jobNotices(now)) this.broadcast(message, now);
        } catch (error) {
          console.error("coor: the job stall notice failed:", describe(error));
        }
        await this.scheduleAlarm();
        return response;
      }
      if (url.pathname === "/identity" && request.method === "GET")
        return Response.json({ role: caller.role, agent: caller.agent }, { headers: { "Cache-Control": "no-store" } });
      // Issue #364: the host snapshot of the caller, and the snapshots of the channel (channel_host.ts).
      const host = serveHost(url, request.method, command, caller, now, this.console);
      if (host !== null) return host;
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
        return presence(
          this.state.getWebSockets(),
          now,
          this.aliases,
          this.console.versions,
          () => this.console.activityTimes(),
          (agent) => this.console.preflight.model(agent),
          () => this.console.hosts.latest(now),
          () => this.console.stalledAgents(now),
          this.console.process,
          () => this.console.jobViews(now),
        );
      if (url.pathname === "/model" && request.method === "GET")
        return Response.json(
          { agents: this.console.preflight.models(), tally: this.tally.rows() },
          { headers: { "Cache-Control": "no-store" } },
        );
      if (url.pathname === "/model/record" && request.method === "POST")
        return this.tally.record(this.console.preflight.model(caller.agent), command);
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
        const response = openStream(request, caller, now, this.state, this.gate, this.console);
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

  /** The lease routes (channel_lease.ts). The answer goes to the readers before the caller gets it. */
  private async lease(path: string, value: unknown, caller: Caller, now: number): Promise<Response> {
    const parts = { storage: this.state.storage, log: this.log, desk: this.desk, workflow: this.workflow };
    const answer = leaseAnswer({ ...parts, hosts: this.console.hosts }, path, value, caller, now);
    if (answer instanceof Response) return answer;
    if (answer === null) return errorResponse(500, "internal", "the broker could not complete the request");
    if (answer.auditLine !== undefined) console.log(answer.auditLine);
    for (const message of answer.messages) this.broadcast(message, now);
    await this.scheduleAlarm();
    // Issue #355: a new lease is one task of its kind for the model of the holder. No lease reads the model.
    // The lease is stored and sent: a failed count is one log line, never a failed lease answer.
    if (answer.status === 201 && (path === "/lease/take" || path === "/lease/next")) {
      try {
        this.tally.taken(this.console.preflight.model(caller.agent), (answer.body as { kind?: unknown } | null)?.kind);
      } catch (error) {
        console.error("coor: model tally failed:", error instanceof Error ? error.name : "unknown error");
      }
    }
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
      this.runners.nextExpiry(),
      this.console.nextJobDeadline(),
    );
  }

  /** The alarm deletes old messages and expires each lease whose heartbeat stopped. No agent has to ask. */
  async alarm(): Promise<void> {
    const now = Date.now();
    const publish = (m: Envelope): void => this.broadcast(m, now);
    const { state, log, desk, workflow, runners } = this;
    const failed = runAlarmWork(state.storage, log, desk, workflow, this.console, now, publish, runners);
    // After a failure the next try is not immediate, so a fault cannot make a busy loop.
    await this.scheduleAlarm(failed ? now + 1000 : 0, true);
  }
}
