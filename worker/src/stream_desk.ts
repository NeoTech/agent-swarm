// The open streams of a channel: delivery, and the end of a stream when its token ends (docs/protocol.md, sections 10 and 13); Cloudflare WebSocket Hibernation API docs, RFC 6455.

import { type SocketState, socketState } from "./commands.js";
import { closeSocket, sendFrame } from "./socket_output.js";
import type { TokenTable } from "./token_table.js";

export class StreamDesk {
  constructor(
    private readonly state: Pick<DurableObjectState, "getWebSockets">,
    private readonly tokens: Pick<TokenTable, "isRevoked">,
  ) {}

  /**
   * The state of a stream that is not ended, or null after its close. A
   * socket stays open until the client answers the close, so each frame in
   * and out asks here. The token table decides, not only the state of the
   * socket: a revoke by any path ends the stream.
   */
  reader(ws: WebSocket, now: number): SocketState | null {
    const state = socketState(ws);
    if (state === null) {
      // A stream with no good state (from an older broker version) must not stay open and silent: the reader connects again and replays from its cursor.
      closeSocket(ws, "no reader state", 1011);
      return null;
    }
    if (state.expires !== null && now >= state.expires) {
      closeSocket(ws, "token expired");
      return null;
    }
    if (state.token !== null && this.tokens.isRevoked(state.token)) {
      this.end(ws, state, "token revoked");
      return null;
    }
    return state;
  }

  /** Send one frame to each subscribed reader. */
  broadcast(frame: string, now: number): void {
    for (const ws of this.state.getWebSockets()) if (this.reader(ws, now)?.subscribed === true) sendFrame(ws, frame);
  }

  /** Close the streams of the given token ids, or each stream for null. A revoked agent gets no more messages. */
  close(tokens: Set<string> | null, reason: string): void {
    for (const ws of this.state.getWebSockets()) {
      const state = socketState(ws);
      const token = state?.token ?? null;
      if (tokens === null || (token !== null && tokens.has(token))) this.end(ws, state, reason);
    }
  }

  /** Mark the stream as ended, then close it. The mark also ends a stream that has no token. */
  private end(ws: WebSocket, state: SocketState | null, reason: string): void {
    if (state !== null) ws.serializeAttachment({ ...state, expires: 0 } satisfies SocketState);
    closeSocket(ws, reason);
  }
}
