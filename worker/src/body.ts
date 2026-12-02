// Bounded read of a request body for the size limits of docs/protocol.md (section 10); Fetch and Streams standards (Request.body, ReadableStreamDefaultReader), HTTP Content-Length per RFC 9110.

import { type Result, refuse } from "./protocol.js";

/** The largest first buffer of a read. A longer body grows it in steps as its bytes arrive. */
const FIRST_BUFFER_BYTES = 16 * 1024;

/**
 * Read a request body, but never more than `max` bytes. A declared
 * Content-Length over the limit is refused before the read. A body without
 * a declared length (chunked) is refused when its bytes pass the limit.
 */
export async function readBounded(request: Request | Response, max: number): Promise<Result<Uint8Array>> {
  const tooLarge = refuse(413, "too_large", `the request body is longer than ${max} bytes`);
  const declared = request.headers.get("Content-Length");
  if (declared !== null) {
    if (!/^[0-9]{1,15}$/.test(declared)) return refuse(400, "bad_request", "bad Content-Length");
    if (Number(declared) > max) return tooLarge;
  }
  if (request.body === null) return { ok: true, value: new Uint8Array(0) };
  const reader = request.body.getReader();
  // The buffer grows with the bytes that arrive, never with the declared length: a client
  // that declares a large body and sends a small one does not make the broker hold `max` bytes (#154).
  let bytes = new Uint8Array(
    Math.min(max, FIRST_BUFFER_BYTES, declared === null ? FIRST_BUFFER_BYTES : Number(declared)),
  );
  let length = 0;
  for (;;) {
    const chunk = await reader.read();
    if (chunk.done) break;
    // The Workers types give the chunk as `any`. Check its type at the edge.
    const value: unknown = chunk.value;
    if (!(value instanceof Uint8Array)) {
      await reader.cancel();
      return refuse(400, "bad_request", "the request body is not a byte stream");
    }
    if (length + value.length > max) {
      await reader.cancel();
      return tooLarge;
    }
    if (length + value.length > bytes.length) {
      const grown = new Uint8Array(Math.min(max, Math.max(bytes.length * 2, length + value.length)));
      grown.set(bytes.subarray(0, length));
      bytes = grown;
    }
    bytes.set(value, length);
    length += value.length;
  }
  return { ok: true, value: bytes.subarray(0, length) };
}

/**
 * Read the JSON text of a request: the content type, the size limit and
 * strict UTF-8. With `bodyOptional`, a request with no Content-Type is
 * permitted (a heartbeat with no body).
 */
export async function readJsonText(request: Request, max: number, bodyOptional = false): Promise<Result<string>> {
  const type = request.headers.get("Content-Type");
  if (!(bodyOptional && type === null) && !/^application\/json\s*(;|$)/i.test(type ?? "")) {
    return refuse(400, "bad_request", "Content-Type must be application/json");
  }
  const bytes = await readBounded(request, max);
  if (!bytes.ok) return bytes;
  try {
    return { ok: true, value: new TextDecoder("utf-8", { fatal: true, ignoreBOM: true }).decode(bytes.value) };
  } catch {
    return refuse(400, "bad_request", "the request body is not valid UTF-8");
  }
}
