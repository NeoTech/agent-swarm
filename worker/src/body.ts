// Bounded read of a request body for the size limits of docs/protocol.md (section 10); Fetch and Streams standards (Request.body, ReadableStreamDefaultReader), HTTP Content-Length per RFC 9110.

import { type Result, refuse } from "./protocol.js";

/**
 * Read a request body, but never more than `max` bytes. A declared
 * Content-Length over the limit is refused before the read. A body without
 * a declared length (chunked) is refused when its bytes pass the limit.
 */
export async function readBounded(request: Request, max: number): Promise<Result<Uint8Array>> {
  const tooLarge = refuse(413, "too_large", `the request body is longer than ${max} bytes`);
  const declared = request.headers.get("Content-Length");
  if (declared !== null) {
    if (!/^[0-9]{1,15}$/.test(declared)) return refuse(400, "bad_request", "bad Content-Length");
    if (Number(declared) > max) return tooLarge;
  }
  if (request.body === null) return { ok: true, value: new Uint8Array(0) };
  const reader = request.body.getReader();
  const bytes = new Uint8Array(max);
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
    bytes.set(value, length);
    length += value.length;
  }
  return { ok: true, value: bytes.subarray(0, length) };
}
