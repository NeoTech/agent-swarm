// Wire constants of docs/protocol.md (message envelope v1); design from NeoTech/agent-swarm#11 (Research 4/7).

export const PROTOCOL_VERSION = 1;

/** The fields of a message envelope, in the order of docs/protocol.md. */
export const ENVELOPE_FIELDS = ["v", "seq", "ts", "channel", "from", "to", "kind", "body"] as const;

export const MESSAGE_KINDS = ["msg", "lease", "event"] as const;
export type MessageKind = (typeof MESSAGE_KINDS)[number];

/** The largest message body, in bytes of UTF-8. */
export const MAX_BODY_BYTES = 8 * 1024;

export interface ErrorBody {
  error: { code: string; message: string };
}

/** A JSON error answer with the format of docs/protocol.md ("Errors"). */
export function errorResponse(status: number, code: string, message: string): Response {
  const body: ErrorBody = { error: { code, message } };
  return Response.json(body, { status });
}
