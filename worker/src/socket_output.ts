// WebSocket output and close handling from RFC 6455 and the Cloudflare WebSocket Hibernation API.

import { CLOSE_TOKEN_ENDED } from "./gate.js";
export function describe(error: unknown): string {
  return error instanceof Error ? error.message : "unknown error";
}
export function closeSocket(ws: WebSocket, reason: string, code = CLOSE_TOKEN_ENDED): void {
  try {
    ws.close(code, reason);
  } catch {
    // The socket is already closed.
  }
}

/** Send one frame. A reader that cannot take it is closed: it replays from its cursor after the reconnect. */
export function sendFrame(ws: WebSocket, frame: string): void {
  try {
    ws.send(frame);
  } catch (error) {
    console.warn("coor: a stream reader was closed after a failed send:", describe(error));
    closeSocket(ws, "send failed", 1011);
  }
}
