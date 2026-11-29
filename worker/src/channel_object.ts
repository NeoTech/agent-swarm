// coor channel Durable Object: one object for each channel holds the message log, the leases and the WebSocket readers (docs/protocol.md, sections 5 and 7 to 9); Cloudflare Durable Objects docs (SQLite storage, WebSocket Hibernation API, alarms), RFC 6455.

import { DEV_AUTH_MODE } from "./auth.js";
import { type DeskAnswer, LeaseDesk } from "./lease_desk.js";
import { type TakeInput, keyFamily } from "./lease_rules.js";
import type { LeaseTimes } from "./lease_table.js";
import { parseNextBody } from "./next_rules.js";
import { type AppendInput, MessageLog } from "./log.js";
import {
  type Envelope,
  LEASE_KINDS,
  LEASE_TTL_MS,
  MAX_REPLAY_LIMIT,
  MAX_STREAM_BACKLOG,
  RETENTION_MS,
  REVIEW_LIMIT_MS,
  type Refusal,
  errorResponse,
} from "./protocol.js";
import { parseClientFrame, parseReplayQuery } from "./validate.js";

/** The header that carries the agent id from the Worker to the object. A client cannot set it: the Worker makes a new request. */
export const AGENT_HEADER = "x-coor-agent";

/** The state that each WebSocket keeps across hibernation. */
interface SocketState {
  agent: string;
  subscribed: boolean;
}

function describe(error: unknown): string {
  return error instanceof Error ? error.message : "unknown error";
}

function socketState(ws: WebSocket): SocketState | null {
  const value: unknown = ws.deserializeAttachment();
  if (typeof value !== "object" || value === null) return null;
  const record = value as Record<string, unknown>;
  const agent = record["agent"];
  const subscribed = record["subscribed"];
  if (typeof agent !== "string" || typeof subscribed !== "boolean") return null;
  return { agent, subscribed };
}

/** Read the send command that the Worker made after its validation. */
function internalSend(value: unknown): AppendInput | null {
  if (typeof value !== "object" || value === null) return null;
  const record = value as Record<string, unknown>;
  const { channel, from, to, body, nonce } = record;
  if (typeof channel !== "string" || typeof from !== "string" || typeof to !== "string" || typeof body !== "string") {
    return null;
  }
  if (nonce !== null && typeof nonce !== "string") return null;
  return { channel, from, to, body, nonce };
}

/**
 * The lease times. The values of docs/protocol.md are fixed. Only the local
 * test mode (COOR_DEV_AUTH = "insecure-local") can make them shorter, so that
 * a test can see an expiry by the alarm in less than 15 minutes.
 */
function leaseTimes(env: unknown): LeaseTimes {
  const times: LeaseTimes = { ttlMs: LEASE_TTL_MS, reviewLimitMs: REVIEW_LIMIT_MS };
  if (typeof env !== "object" || env === null) return times;
  const vars = env as Record<string, unknown>;
  if (vars["COOR_DEV_AUTH"] !== DEV_AUTH_MODE) return times;
  const short = (name: string, normal: number): number => {
    const value = vars[name];
    if (typeof value !== "string" || !/^[1-9][0-9]{0,8}$/.test(value)) return normal;
    return Math.min(Number(value), normal);
  };
  return { ttlMs: short("COOR_TEST_LEASE_TTL_MS", LEASE_TTL_MS), reviewLimitMs: short("COOR_TEST_REVIEW_LIMIT_MS", REVIEW_LIMIT_MS) };
}

/** Read a lease command that the Worker made after its validation. */
function internalLease(value: unknown): { channel: string; agent: string; key: string | null; take: TakeInput | null } | null {
  if (typeof value !== "object" || value === null) return null;
  const record = value as Record<string, unknown>;
  const { channel, agent, key, kind, modules, pr } = record;
  if (typeof channel !== "string" || typeof agent !== "string") return null;
  if (key === undefined) return { channel, agent, key: null, take: null };
  if (typeof key !== "string" || keyFamily(key) === null) return null;
  if (kind === undefined) return { channel, agent, key, take: null };
  const known = LEASE_KINDS.find((item) => item === kind);
  if (known === undefined || !Array.isArray(modules) || !modules.every((item): item is string => typeof item === "string")) return null;
  if (pr !== null && typeof pr !== "number") return null;
  return { channel, agent, key, take: { key, kind: known, modules, pr } };
}

export class Channel implements DurableObject {
  private readonly log: MessageLog;
  private readonly desk: LeaseDesk;

  constructor(
    private readonly state: DurableObjectState,
    env: unknown,
  ) {
    this.log = new MessageLog(state.storage);
    this.desk = new LeaseDesk(state.storage, this.log, leaseTimes(env));
  }

  /** The Worker is the only caller. It validated the channel, the token and the input. */
  async fetch(request: Request): Promise<Response> {
    const url = new URL(request.url);
    try {
      if (url.pathname === "/send" && request.method === "POST") {
        return await this.send(await request.json());
      }
      if (url.pathname === "/replay" && request.method === "GET") {
        const query = parseReplayQuery(url.searchParams);
        if (!query.ok) return errorResponse(query.refusal.status, query.refusal.code, query.refusal.message);
        return Response.json(this.log.replay(query.value.after, query.value.limit, Date.now()));
      }
      if (url.pathname === "/stream" && request.method === "GET") {
        return this.openStream(request);
      }
      if (url.pathname.startsWith("/lease/") && request.method === "POST") {
        return await this.lease(url.pathname, await request.json());
      }
    } catch (error) {
      console.error("coor: channel request failed:", describe(error));
      return errorResponse(500, "internal", "the broker could not complete the request");
    }
    return errorResponse(404, "not_found", "unknown route");
  }

  /** The lease routes. The table and the log change in one synchronous step, so two takes cannot both succeed. */
  private async lease(path: string, value: unknown): Promise<Response> {
    const command = internalLease(value);
    const now = Date.now();
    let answer: DeskAnswer | null = null;
    if (command === null) {
      console.error("coor: the Worker sent a bad lease command");
    } else if (path === "/lease/next") {
      // The Worker validated the request. A second parse here refuses a command of a different form.
      const input = parseNextBody(JSON.stringify((value as Record<string, unknown>)["next"] ?? null));
      if (input.ok) answer = this.desk.next(command.channel, command.agent, input.value, now);
      else console.error("coor: the Worker sent a bad dispatcher command");
    } else if (path === "/lease/take" && command.take !== null) {
      answer = this.desk.take(command.channel, command.agent, command.take, now);
    } else if (path === "/lease/release" && command.key !== null) {
      answer = this.desk.release(command.channel, command.agent, command.key, now);
    } else if (path === "/lease/heartbeat") {
      answer = this.desk.heartbeat(command.channel, command.agent, now);
    } else if (path === "/lease/list") {
      answer = this.desk.list(command.channel, now);
    }
    if (answer === null) return errorResponse(500, "internal", "the broker could not complete the request");
    for (const message of answer.messages) this.broadcast(message);
    await this.scheduleAlarm();
    return Response.json(answer.body, { status: answer.status });
  }

  private async send(command: unknown): Promise<Response> {
    const input = internalSend(command);
    if (input === null) {
      console.error("coor: the Worker sent a bad send command");
      return errorResponse(500, "internal", "the broker could not complete the request");
    }
    // The write is synchronous and the runtime holds the answer and the
    // WebSocket frames until the write is durable (output gate). Thus the
    // message is in the log before the sender or a reader sees its seq.
    const result = this.log.append(input, Date.now());
    if (result.created) this.broadcast(result.message);
    await this.scheduleAlarm();
    return Response.json(result.message, { status: result.created ? 201 : 200 });
  }

  private broadcast(message: Envelope): void {
    const frame = JSON.stringify(message);
    for (const ws of this.state.getWebSockets()) {
      const state = socketState(ws);
      if (state === null || !state.subscribed) continue;
      this.sendFrame(ws, frame);
    }
  }

  /** Send one frame. A reader that cannot take it is closed: it replays from its cursor after the reconnect. */
  private sendFrame(ws: WebSocket, frame: string): void {
    try {
      ws.send(frame);
    } catch (error) {
      console.warn("coor: a stream reader was closed after a failed send:", describe(error));
      try {
        ws.close(1011, "send failed");
      } catch {
        // The socket is already closed.
      }
    }
  }

  private sendRefusal(ws: WebSocket, refusal: Refusal): void {
    this.sendFrame(ws, JSON.stringify({ op: "error", error: { code: refusal.code, message: refusal.message } }));
  }

  private openStream(request: Request): Response {
    const agent = request.headers.get(AGENT_HEADER);
    if (agent === null || request.headers.get("Upgrade")?.toLowerCase() !== "websocket") {
      return errorResponse(426, "upgrade_required", "the stream needs a WebSocket upgrade");
    }
    const pair = new WebSocketPair();
    const state: SocketState = { agent, subscribed: false };
    this.state.acceptWebSocket(pair[1]);
    pair[1].serializeAttachment(state);
    return new Response(null, { status: 101, webSocket: pair[0] });
  }

  private subscribe(ws: WebSocket, state: SocketState, after: number): void {
    // A second backlog on a live socket would repeat frames for this reader.
    if (state.subscribed) {
      this.sendRefusal(ws, {
        status: 400,
        code: "bad_request",
        message: "this stream is already subscribed: open a new stream for a different cursor",
      });
      return;
    }
    const now = Date.now();
    const head = this.log.replay(after, 1, now);
    if (after > head.last_seq) {
      this.sendRefusal(ws, {
        status: 400,
        code: "bad_request",
        message: `"after" is ${after} but the newest seq of the channel is ${head.last_seq}`,
      });
      return;
    }
    if (this.log.countAfter(after) > MAX_STREAM_BACKLOG) {
      this.sendRefusal(ws, {
        status: 413,
        code: "too_large",
        message: `more than ${MAX_STREAM_BACKLOG} messages are after ${after}: replay with GET .../messages first`,
      });
      return;
    }
    const subscribed: Record<string, unknown> = {
      op: "subscribed",
      after,
      first_seq: head.first_seq,
      last_seq: head.last_seq,
    };
    if (head.gap !== undefined) subscribed["gap"] = head.gap;
    this.sendFrame(ws, JSON.stringify(subscribed));
    // No await from here to the end: a new message cannot go between the
    // backlog and the live stream.
    let cursor = after;
    for (;;) {
      const page = this.log.replay(cursor, MAX_REPLAY_LIMIT, now).messages;
      for (const message of page) {
        this.sendFrame(ws, JSON.stringify(message));
        cursor = message.seq;
      }
      if (page.length < MAX_REPLAY_LIMIT) break;
    }
    ws.serializeAttachment({ agent: state.agent, subscribed: true } satisfies SocketState);
  }

  async webSocketMessage(ws: WebSocket, frame: string | ArrayBuffer): Promise<void> {
    try {
      const state = socketState(ws);
      if (state === null) {
        ws.close(1011, "no reader state");
        return;
      }
      const parsed = parseClientFrame(frame);
      if (!parsed.ok) {
        this.sendRefusal(ws, parsed.refusal);
        return;
      }
      if (parsed.value.op === "heartbeat") {
        // One heartbeat renews each lease of this agent. Nothing goes into the log, except an expiry that the call finds.
        const answer = this.desk.heartbeat(null, state.agent, Date.now());
        for (const message of answer.messages) this.broadcast(message);
        this.sendFrame(ws, JSON.stringify({ op: "heartbeat", ...(answer.body as object) }));
        await this.scheduleAlarm();
        return;
      }
      this.subscribe(ws, state, parsed.value.after);
    } catch (error) {
      console.error("coor: a stream frame failed:", describe(error));
      this.sendRefusal(ws, { status: 500, code: "internal", message: "the broker could not complete the request" });
    }
  }

  webSocketClose(ws: WebSocket, code: number): void {
    try {
      // 1005 and 1006 are not legal in a close frame (RFC 6455, section 7.4.1).
      ws.close(code === 1005 || code === 1006 ? 1000 : code, "closed");
    } catch {
      // The socket is already closed.
    }
  }

  webSocketError(ws: WebSocket, error: unknown): void {
    console.warn("coor: a stream reader had an error:", describe(error));
    try {
      ws.close(1011, "error");
    } catch {
      // The socket is already closed.
    }
  }

  /**
   * Set the one alarm of the object to the earliest work: the retention of the
   * oldest message or the expiry of a lease. An alarm that is already earlier
   * stays. The alarm handler sets `replace`: it must always set the next
   * alarm, also if the runtime still reports the alarm that runs now. A
   * failure here does not lose a stored message or a lease: each request also
   * deletes expired leases and old messages.
   */
  private async scheduleAlarm(notBefore = 0, replace = false): Promise<void> {
    try {
      const oldest = this.log.oldestTs();
      const expiry = this.desk.nextExpiry();
      const times = [oldest === null ? null : oldest + RETENTION_MS + 1, expiry === null ? null : expiry + 1].filter(
        (time): time is number => time !== null,
      );
      if (times.length === 0) return;
      const wanted = Math.max(Math.min(...times), notBefore);
      const current = await this.state.storage.getAlarm();
      if (replace || current === null || wanted < current) await this.state.storage.setAlarm(wanted);
    } catch (error) {
      console.error("coor: the alarm was not set:", describe(error));
    }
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
      for (const message of this.desk.expire(now)) this.broadcast(message);
    } catch (error) {
      failed = true;
      console.error("coor: the lease expiry failed:", describe(error));
    }
    // After a failure the next try is not immediate, so a fault cannot make a busy loop.
    await this.scheduleAlarm(failed ? now + 1000 : 0, true);
  }
}
