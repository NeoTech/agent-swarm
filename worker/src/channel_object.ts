// coor channel Durable Object: one object for each channel holds the message log and the WebSocket readers (docs/protocol.md, section 5); Cloudflare Durable Objects docs (SQLite storage, WebSocket Hibernation API, alarms), RFC 6455.

import { AUTH_HEADER, CLOSE_TOKEN_ENDED, Gate, actionOf } from "./gate.js";
import { MessageLog } from "./log.js";
import {
  type Envelope,
  MAX_REPLAY_LIMIT,
  MAX_STREAM_BACKLOG,
  RETENTION_MS,
  type Refusal,
  errorResponse,
  refusalResponse,
} from "./protocol.js";
import type { Caller } from "./token_rules.js";
import { TokenTable } from "./token_table.js";
import { parseClientFrame, parseReplayQuery } from "./validate.js";

/** The state that each WebSocket keeps across hibernation. */
interface SocketState {
  agent: string;
  subscribed: boolean;
  /** The id of the token that opened the stream, or null for the local test identity. */
  token: string | null;
  /** The broker time when that token expires, or null. */
  expires: number | null;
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
  const token = record["token"];
  const expires = record["expires"];
  return { agent, subscribed, token: typeof token === "string" ? token : null, expires: typeof expires === "number" ? expires : null };
}

/** Read the send command that the Worker made after its validation. It has no sender: the caller of the token is the sender. */
function internalSend(value: unknown): { channel: string; to: string; body: string; nonce: string | null } | null {
  if (typeof value !== "object" || value === null) return null;
  const record = value as Record<string, unknown>;
  const { channel, to, body, nonce } = record;
  if (typeof channel !== "string" || typeof to !== "string" || typeof body !== "string") {
    return null;
  }
  if (nonce !== null && typeof nonce !== "string") return null;
  return { channel, to, body, nonce };
}

export class Channel implements DurableObject {
  private readonly log: MessageLog;
  private readonly gate: Gate;

  constructor(
    private readonly state: DurableObjectState,
    _env: unknown,
  ) {
    this.log = new MessageLog(state.storage);
    this.gate = new Gate(new TokenTable(state.storage));
  }

  /**
   * The Worker is the only caller. It validated the channel, the form of the
   * token and the input. The object finds the caller and checks the role.
   */
  async fetch(request: Request): Promise<Response> {
    const url = new URL(request.url);
    try {
      const action = actionOf(url.pathname);
      if (action === undefined) return errorResponse(404, "not_found", "unknown route");
      const command: unknown = request.method === "POST" ? await request.json() : null;
      // No await from here to the answer: a revocation cannot go between
      // the check of the token and the work.
      const now = Date.now();
      const admitted = this.gate.admit(request.headers.get(AUTH_HEADER), action, now);
      if (!admitted.ok) return refusalResponse(admitted.refusal);
      const caller = admitted.value;
      if (action === "admin") {
        const result = this.gate.desk(url.pathname, command, caller, now);
        if (result.closeAll || result.closeTokens.length > 0) this.closeStreams(result.closeAll ? null : new Set(result.closeTokens), "token revoked");
        return result.response;
      }
      if (url.pathname === "/send" && request.method === "POST") {
        return await this.send(command, caller, now);
      }
      if (url.pathname === "/replay" && request.method === "GET") {
        const query = parseReplayQuery(url.searchParams);
        if (!query.ok) return refusalResponse(query.refusal);
        return Response.json(this.log.replay(query.value.after, query.value.limit, Date.now()));
      }
      if (url.pathname === "/stream" && request.method === "GET") {
        return this.openStream(request, caller);
      }
    } catch (error) {
      console.error("coor: channel request failed:", describe(error));
      return errorResponse(500, "internal", "the broker could not complete the request");
    }
    return errorResponse(404, "not_found", "unknown route");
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
    await this.scheduleRetention();
    return Response.json(result.message, { status: result.created ? 201 : 200 });
  }

  private broadcast(message: Envelope, now: number): void {
    const frame = JSON.stringify(message);
    for (const ws of this.state.getWebSockets()) {
      const state = socketState(ws);
      if (state === null || !state.subscribed) continue;
      if (state.expires !== null && now >= state.expires) {
        this.closeSocket(ws, "token expired");
        continue;
      }
      this.sendFrame(ws, frame);
    }
  }

  private closeSocket(ws: WebSocket, reason: string): void {
    try {
      ws.close(CLOSE_TOKEN_ENDED, reason);
    } catch {
      // The socket is already closed.
    }
  }

  /** Close the streams of the given token ids, or each stream for null. A revoked agent gets no more messages. */
  private closeStreams(tokens: Set<string> | null, reason: string): void {
    for (const ws of this.state.getWebSockets()) {
      const token = socketState(ws)?.token ?? null;
      if (tokens === null || (token !== null && tokens.has(token))) this.closeSocket(ws, reason);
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

  private openStream(request: Request, caller: Caller): Response {
    if (request.headers.get("Upgrade")?.toLowerCase() !== "websocket") {
      return errorResponse(426, "upgrade_required", "the stream needs a WebSocket upgrade");
    }
    const open = this.state.getWebSockets().filter((ws) => caller.token !== null && socketState(ws)?.token === caller.token).length;
    const limited = this.gate.streamRefusal(caller, open);
    if (limited !== null) return refusalResponse(limited);
    const pair = new WebSocketPair();
    const state: SocketState = { agent: caller.agent, subscribed: false, token: caller.token, expires: caller.expires };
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
    ws.serializeAttachment({ ...state, subscribed: true } satisfies SocketState);
  }

  webSocketMessage(ws: WebSocket, frame: string | ArrayBuffer): void {
    try {
      const state = socketState(ws);
      if (state === null) {
        ws.close(1011, "no reader state");
        return;
      }
      if (state.expires !== null && Date.now() >= state.expires) {
        this.closeSocket(ws, "token expired");
        return;
      }
      const parsed = parseClientFrame(frame);
      if (!parsed.ok) {
        this.sendRefusal(ws, parsed.refusal);
        return;
      }
      if (parsed.value.op === "heartbeat") {
        this.sendRefusal(ws, { status: 501, code: "not_implemented", message: "the heartbeat comes with NeoTech/agent-swarm#7" });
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
   * Set the alarm that deletes old messages, if there is none. The alarm
   * handler sets `replace`: it must always set the next alarm, also if the
   * runtime still reports the alarm that runs now. A failure here does not
   * lose the stored message.
   */
  private async scheduleRetention(replace = false): Promise<void> {
    try {
      if (!replace && (await this.state.storage.getAlarm()) !== null) return;
      const oldest = this.log.oldestTs();
      if (oldest !== null) await this.state.storage.setAlarm(oldest + RETENTION_MS + 1);
    } catch (error) {
      console.error("coor: the retention alarm was not set:", describe(error));
    }
  }

  async alarm(): Promise<void> {
    try {
      const deleted = this.log.purge(Date.now());
      if (deleted > 0) console.log(`coor: retention deleted ${deleted} messages`);
    } catch (error) {
      console.error("coor: retention failed:", describe(error));
    }
    await this.scheduleRetention(true);
  }
}
