// WebSocket backlog delivery from docs/protocol.md and RFC 6455; Cloudflare WebSocket Hibernation API.
import type { Aliases } from "./aliases.js";
import type { SocketState } from "./commands.js";
import type { MessageLog } from "./log.js";
import { MAX_STREAM_BACKLOG, MAX_REPLAY_LIMIT, PROTOCOL_VERSION, type Refusal } from "./protocol.js";
import { BUILD_VERSION } from "./version.js";

export function subscribe(
  log: MessageLog,
  ws: WebSocket,
  state: SocketState,
  after: number,
  sendFrame: (ws: WebSocket, frame: string) => void,
  sendRefusal: (ws: WebSocket, refusal: Refusal) => void,
  aliases?: Aliases,
): void {
  // A second backlog on a live socket would repeat frames for this reader.
  if (state.subscribed) {
    sendRefusal(ws, {
      status: 400,
      code: "bad_request",
      message: "this stream is already subscribed: open a new stream for a different cursor",
    });
    return;
  }
  const now = Date.now();
  const head = log.replay(after, 1, now);
  if (after > head.last_seq) {
    sendRefusal(ws, {
      status: 400,
      code: "bad_request",
      message: `"after" is ${after} but the newest seq of the channel is ${head.last_seq}`,
    });
    return;
  }
  if (log.countAfter(after) > MAX_STREAM_BACKLOG) {
    sendRefusal(ws, {
      status: 413,
      code: "too_large",
      message: `more than ${MAX_STREAM_BACKLOG} messages are after ${after}: replay with GET .../messages first`,
    });
    return;
  }
  const subscribed: Record<string, unknown> = {
    op: "subscribed",
    protocol: PROTOCOL_VERSION,
    version: BUILD_VERSION,
    after,
    first_seq: head.first_seq,
    last_seq: head.last_seq,
  };
  if (head.gap !== undefined) subscribed["gap"] = head.gap;
  sendFrame(ws, JSON.stringify(subscribed));
  // No await from here to the end: a new message cannot go between the
  // backlog and the live stream.
  let cursor = after;
  for (;;) {
    const page = log.replay(cursor, MAX_REPLAY_LIMIT, now).messages;
    for (const message of page) {
      sendFrame(ws, JSON.stringify(aliases?.message(message) ?? message));
      cursor = message.seq;
    }
    if (page.length < MAX_REPLAY_LIMIT) break;
  }
  ws.serializeAttachment({ ...state, subscribed: true } satisfies SocketState);
}
