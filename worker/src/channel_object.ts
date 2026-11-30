// coor channel Durable Object: one object for each channel holds the message log, the leases and the WebSocket readers (docs/protocol.md, sections 5 and 7 to 9); Cloudflare Durable Objects docs (SQLite storage, WebSocket Hibernation API, alarms), RFC 6455.

import { AuditLog } from "./audit.js";
import { closeSocket, describe, sendFrame } from "./socket_output.js";
import { type SocketState, internalLease, internalSend, leaseTimes, socketState } from "./commands.js";
import { AUTH_HEADER } from "./forward.js";
import { Gate, actionOf } from "./gate.js";
import type { GitHubCache } from "./github_cache.js";
import { type GitHubMirror, githubParts } from "./github_mirror.js";
import { githubRepo, type GitHubEvent } from "./github_webhook.js";
import type { Env } from "./index.js";
import { type DeskAnswer, LeaseDesk } from "./lease_desk.js";
import { LoginDesk } from "./login_desk.js";
import { MessageLog } from "./log.js";
import { Operations } from "./operations.js";
import { presence } from "./presence.js";
import { parseNextBody } from "./next_rules.js";
import { type Envelope, type Refusal, errorResponse, refusalResponse } from "./protocol.js";
import { type Caller, permits } from "./token_rules.js";
import { TokenTable } from "./token_table.js";
import { parseClientFrame, parseReplayQuery } from "./validate.js";
import { subscribe } from "./stream_replay.js";
import { Metrics } from "./metrics.js";
import { serveHttpMetrics } from "./http_metrics.js";

import { WorkflowDesk } from "./workflow_desk.js";
import { workflowGitHub, type WorkflowGitHub } from "./workflow_github.js";
import { scheduleChannelAlarm } from "./channel_alarm.js";
import { serveQueue, queueTick } from "./workflow_service.js";

export class Channel implements DurableObject {
  private readonly metrics: Metrics;
  private readonly ops: Operations;
  private readonly audit: AuditLog;
  private readonly log: MessageLog;
  private readonly desk: LeaseDesk;
  private readonly gate: Gate;
  private readonly cache: GitHubCache | undefined;
  private readonly mirror: GitHubMirror | undefined;
  private readonly login: LoginDesk;
  private readonly workflow: WorkflowDesk;
  private readonly workflowSource: WorkflowGitHub | undefined | null;

  constructor(
    private readonly state: DurableObjectState,
    env: Env,
  ) {
    this.metrics = new Metrics(state.storage);
    this.log = new MessageLog(state.storage);
    this.audit = new AuditLog(state.storage);
    this.workflow = new WorkflowDesk(state.storage, this.log);
    this.ops = new Operations(state.storage, this.log);
    const isChannel = (repo: string): boolean => env.CHANNEL.idFromName(repo).toString() === state.id.toString();
    this.workflowSource =
      env.COOR_GITHUB_REPO || env.COOR_GITHUB_APP_ID || env.COOR_GITHUB_INSTALLATION_ID || env.COOR_GITHUB_PRIVATE_KEY
        ? githubRepo(env) !== null && isChannel(githubRepo(env) ?? "")
          ? (workflowGitHub(env) ?? null)
          : null
        : undefined;
    ({ cache: this.cache, mirror: this.mirror } = githubParts(state.storage, env, isChannel));
    this.desk = new LeaseDesk(state.storage, this.log, leaseTimes(env), this.audit, undefined, (message) =>
      this.mirror?.change(message),
    );
    const tokens = new TokenTable(state.storage);
    this.gate = new Gate(tokens, this.audit);
    this.login = new LoginDesk(state.storage.sql, tokens, this.audit);
  }

  async fetch(request: Request): Promise<Response> {
    const url = new URL(request.url);
    try {
      const telemetry = await serveHttpMetrics(request, this.metrics);
      if (telemetry !== null) return telemetry;
      if (url.pathname === "/github/webhook" && request.method === "POST" && this.cache !== undefined) {
        // Only the Worker can call this internal route. It verified and projected the delivery.
        const input = await request.json<GitHubEvent>();
        const now = Date.now();
        const message = this.cache.accept(this.log, input, now);
        if (message !== null) this.broadcast(message, now);
        await this.scheduleAlarm();
        return new Response(null, { status: 204 });
      }
      const login = await this.login.serve(url.pathname, request, this.state.storage);
      if (login !== undefined) return login;
      if (url.pathname === "/health" && request.method === "GET") {
        const header = request.headers.get(AUTH_HEADER);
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
          this.workflowSource,
          this.gate,
          (message, now) => this.broadcast(message, now),
          () => this.scheduleAlarm(),
        );
      const action = actionOf(url.pathname);
      if (action === undefined) return errorResponse(404, "not_found", "unknown route");
      const command: unknown = request.method === "POST" ? await request.json() : null;
      // No await from here to the work: a revocation cannot go between the
      // check of the token and the work.
      const now = Date.now();
      const admitted = this.gate.admit(request.headers.get(AUTH_HEADER), action, now);
      if (!admitted.ok) return refusalResponse(admitted.refusal);
      const caller = admitted.value;
      if (this.mirror !== undefined) this.state.waitUntil(this.scheduleAlarm());
      if (url.pathname === "/github/issues" && request.method === "GET" && this.cache !== undefined)
        return this.cache.openIssues();
      if (url.pathname === "/login/config")
        return request.method === "GET" ? this.login.config() : this.login.configure(command);
      if (action === "audit" && request.method === "GET") return this.audit.read();
      if (action === "metrics" && request.method === "GET") {
        const streams = (await presence(this.state.getWebSockets(), now).json<{ streams: { agent_id: string }[] }>())
          .streams;
        return Response.json(
          { ...this.metrics.snapshot(now), gauges: this.metrics.gauges(streams, now) },
          { headers: { "Cache-Control": "no-store" } },
        );
      }
      if (url.pathname.startsWith("/backup/") || url.pathname.startsWith("/recovery/")) {
        const answer = await this.ops.serve(
          url.pathname,
          command,
          now,
          this.mirror,
          (m) => this.broadcast(m, Date.now()),
          () => this.gate.admit(request.headers.get(AUTH_HEADER), action, Date.now()).ok,
        );
        await this.scheduleAlarm();
        return answer;
      }
      if (this.ops.recovery.active() && (action === "lease" || action === "force_release"))
        return errorResponse(503, "outage_active", "use the GitHub claim rules until recovery ends");
      if (action === "admin") {
        const result = this.state.storage.transactionSync(() => this.gate.desk(url.pathname, command, caller, now));
        if (result.auditLine !== undefined) console.log(result.auditLine);
        if (result.closeAll || result.closeTokens.length > 0)
          this.closeStreams(result.closeAll ? null : new Set(result.closeTokens), "token revoked");
        return result.response;
      }
      if (url.pathname === "/send" && request.method === "POST") return await this.send(command, caller, now);
      if (url.pathname === "/identity" && request.method === "GET") {
        return Response.json({ role: caller.role }, { headers: { "Cache-Control": "no-store" } });
      }
      if (url.pathname === "/presence" && request.method === "GET") return presence(this.state.getWebSockets(), now);
      if (url.pathname === "/replay" && request.method === "GET") {
        const query = parseReplayQuery(url.searchParams);
        if (!query.ok) return refusalResponse(query.refusal);
        return Response.json(this.log.replay(query.value.after, query.value.limit, now));
      }
      if (url.pathname === "/stream" && request.method === "GET") return this.openStream(request, caller, now);
      if (url.pathname.startsWith("/lease/") && request.method === "POST") {
        return await this.lease(url.pathname, command, caller, now);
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
    if (command === null) {
      console.error("coor: the Worker sent a bad lease command");
    } else if (path === "/lease/next") {
      // The Worker validated the request. A second parse here refuses a command of a different form.
      const input = parseNextBody(JSON.stringify((value as Record<string, unknown>)["next"] ?? null));
      // The holder is the agent of the token. The lease limit of the token applies as for a take.
      if (input.ok)
        answer = this.desk.next(
          command.channel,
          caller.agent,
          input.value,
          now,
          caller.limits === null ? null : Math.max(0, caller.limits.leases - this.workflow.held(caller.agent, now)),
        );
      else console.error("coor: the Worker sent a bad dispatcher command");
    } else if (path === "/lease/take" && command.take !== null) {
      // The holder is the agent of the token. The token sets how many leases it can hold.
      if (command.take.kind === "review" && this.workflow.hasReviews(now))
        return errorResponse(409, "lease_held", "review queue entries exist: use coor queue");
      answer = this.desk.take(
        command.channel,
        caller.agent,
        command.take,
        now,
        caller.limits === null ? null : Math.max(0, caller.limits.leases - this.workflow.held(caller.agent, now)),
      );
    } else if (path === "/lease/release" && command.key !== null) {
      // A coordinator must say why it ends the lease of a different agent. An admin can (docs/permissions.md, section 1).
      const force = permits(caller.role, "force_release")
        ? { actor: caller.actor, reason: command.reason, needsReason: !permits(caller.role, "admin") }
        : null;
      answer = this.desk.release(command.channel, caller.agent, command.key, now, force);
    } else if (path === "/lease/heartbeat") {
      answer = this.desk.heartbeat(command.channel, caller.agent, now);
      this.workflow.heartbeat(caller.agent, now);
    } else if (path === "/lease/list") {
      answer = this.desk.list(command.channel, now);
      answer.messages.push(...queueTick(this.state.storage, this.log, this.workflow, now));
      answer.body = { ...(answer.body as object), queue: this.workflow.snapshot() };
    }
    if (answer === null) return errorResponse(500, "internal", "the broker could not complete the request");
    if (path === "/lease/release") answer.messages.push(...queueTick(this.state.storage, this.log, this.workflow, now));
    if (answer.auditLine !== undefined) console.log(answer.auditLine);
    for (const message of answer.messages) this.broadcast(message, now);
    await this.scheduleAlarm();
    return Response.json(answer.body, { status: answer.status });
  }

  private async send(command: unknown, caller: Caller, now: number): Promise<Response> {
    const input = internalSend(command);
    if (input === null) {
      console.error("coor: the Worker sent a bad send command");
      return errorResponse(500, "internal", "the broker could not complete the request");
    }
    const limited = this.gate.sendRefusal(caller, new TextEncoder().encode(input.body).length, now);
    if (limited !== null) {
      const response = refusalResponse(limited.refusal);
      if (limited.retryAfter !== undefined) response.headers.set("Retry-After", String(limited.retryAfter));
      return response;
    }
    // The write is synchronous and the runtime holds the answer and the
    // WebSocket frames until the write is durable (output gate). Thus the
    // message is in the log before the sender or a reader sees its seq.
    // The sender is the agent of the token, never a value of the client.
    const result = this.log.append({ ...input, from: caller.agent }, now);
    if (result.created) {
      this.gate.sent(caller, now);
      this.broadcast(result.message, now);
    }
    await this.scheduleAlarm();
    return Response.json(result.message, { status: result.created ? 201 : 200 });
  }

  private broadcast(message: Envelope, now: number): void {
    const frame = JSON.stringify(message);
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
      subscribe(this.log, ws, state, parsed.value.after, sendFrame, this.sendRefusal.bind(this));
    } catch (error) {
      console.error("coor: a stream frame failed:", describe(error));
      this.sendRefusal(ws, { status: 500, code: "internal", message: "the broker could not complete the request" });
    }
  }

  webSocketClose(ws: WebSocket, code: number): void {
    // 1005 and 1006 are not legal in a close frame (RFC 6455, section 7.4.1).
    closeSocket(ws, "closed", code === 1005 || code === 1006 ? 1000 : code);
  }

  webSocketError(ws: WebSocket, error: unknown): void {
    console.warn("coor: a stream reader had an error:", describe(error));
    closeSocket(ws, "error", 1011);
  }

  // Keep an earlier alarm. The handler replaces the alarm that just ran.
  private async scheduleAlarm(notBefore = 0, replace = false): Promise<void> {
    // During an outage the GitHub mirror waits, as in the alarm handler.
    const mirror = this.ops.recovery.active() ? undefined : this.mirror;
    await scheduleChannelAlarm(this.state.storage, this.log, this.desk, this.workflow, mirror, notBefore, replace);
  }

  /** The alarm deletes old messages and expires each lease whose heartbeat stopped. No agent has to ask. */
  async alarm(): Promise<void> {
    const now = Date.now();
    let failed = false;
    try {
      const deleted = this.log.purge(now);
      if (deleted > 0) console.log(`coor: retention deleted ${deleted} messages`);
    } catch (error) {
      failed = true;
      console.error("coor: retention failed:", describe(error));
    }
    try {
      for (const message of this.desk.expire(now)) this.broadcast(message, now);
    } catch (error) {
      failed = true;
      console.error("coor: the lease expiry failed:", describe(error));
    }
    try {
      for (const message of this.ops.recovery.active() ? [] : ((await this.mirror?.run(this.log, now)) ?? []))
        this.broadcast(message, Date.now());
    } catch {
      failed = true;
      console.error("coor: GitHub alarm failed");
    }
    try {
      for (const message of queueTick(this.state.storage, this.log, this.workflow, now)) this.broadcast(message, now);
    } catch {
      failed = true;
      console.error("coor: queue alarm failed");
    }
    // After a failure the next try is not immediate, so a fault cannot make a busy loop.
    await this.scheduleAlarm(failed ? now + 1000 : 0, true);
  }
}
