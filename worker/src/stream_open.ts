// Opens one WebSocket stream of the channel object (docs/protocol.md, section 10): RFC 6455, Cloudflare WebSocket Hibernation API docs. Moved out of channel_object.ts for NeoTech/agent-swarm#304 with no change.
import { type SocketState, socketState } from "./commands.js";
import type { ConsoleDesk } from "./console_desk.js";
import type { Gate } from "./gate.js";
import { errorResponse, refusalResponse } from "./protocol.js";
import type { Caller } from "./token_rules.js";

export function openStream(
  request: Request,
  caller: Caller,
  now: number,
  state: DurableObjectState,
  gate: Gate,
  desk: ConsoleDesk,
): Response {
  if (request.headers.get("Upgrade")?.toLowerCase() !== "websocket") {
    return errorResponse(426, "upgrade_required", "the stream needs a WebSocket upgrade");
  }
  const open = state
    .getWebSockets()
    .filter((ws) => caller.token !== null && socketState(ws)?.token === caller.token).length;
  const limited = gate.streamRefusal(caller, open);
  if (limited !== null) return refusalResponse(limited);
  const pair = new WebSocketPair();
  const reader: SocketState = {
    agent: caller.agent,
    subscribed: false,
    role: caller.role,
    token: caller.token,
    expires: caller.expires,
    connectedAt: now,
    lastSeen: now,
  };
  state.acceptWebSocket(pair[1]);
  pair[1].serializeAttachment(reader);
  desk.seen(caller.agent, caller.role, now, "connect");
  return new Response(null, { status: 101, webSocket: pair[0] });
}
