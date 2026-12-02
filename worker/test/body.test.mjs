// Unit tests of the bounded body read (worker/src/body.ts) in Node.js with the Fetch Request: the 413 answer for a body with and without Content-Length, and the 400 answer for chunks that are not bytes. No network is used.

import { test } from "node:test";
import assert from "node:assert/strict";
import { readBounded } from "../dist/body.js";
import { MAX_REQUEST_BYTES } from "../dist/protocol.js";

/** A POST request whose body is a stream of `sizes` chunks. It has no Content-Length. */
function chunked(sizes) {
  let index = 0;
  let pulled = 0;
  let cancelled = false;
  const body = new ReadableStream(
    {
      pull(controller) {
        pulled += 1;
        if (index < sizes.length) controller.enqueue(new Uint8Array(sizes[index++]).fill(0x61));
        else controller.close();
      },
      cancel() {
        cancelled = true;
      },
    },
    { highWaterMark: 0 },
  );
  const request = new Request("http://localhost/v1/channels/NeoTech/Camcraft/messages", {
    method: "POST",
    body,
    duplex: "half",
  });
  return { request, pulled: () => pulled, cancelled: () => cancelled };
}

const chunks = (total, size) => [
  ...Array(Math.floor(total / size)).fill(size),
  ...(total % size ? [total % size] : []),
];

test("a chunked body at the limit is read in full", async () => {
  for (const size of [1, 100, 4096, MAX_REQUEST_BYTES]) {
    const { request } = chunked(chunks(MAX_REQUEST_BYTES, size));
    assert.equal(request.headers.get("Content-Length"), null);
    const result = await readBounded(request, MAX_REQUEST_BYTES);
    assert.ok(result.ok, `chunks of ${size}`);
    assert.equal(result.value.length, MAX_REQUEST_BYTES);
    assert.ok(result.value.every((byte) => byte === 0x61));
  }
});

test("a chunked body one byte over the limit gets 413, in small chunks too", async () => {
  for (const size of [1, 100, 4096, MAX_REQUEST_BYTES, MAX_REQUEST_BYTES + 1]) {
    const { request } = chunked(chunks(MAX_REQUEST_BYTES + 1, size));
    const result = await readBounded(request, MAX_REQUEST_BYTES);
    assert.equal(result.ok, false, `chunks of ${size}`);
    assert.equal(result.refusal.status, 413);
    assert.equal(result.refusal.code, "too_large");
  }
});

test("the read stops at the limit and cancels the stream of a body without end", async () => {
  const source = chunked(Array(100000).fill(4096));
  const result = await readBounded(source.request, MAX_REQUEST_BYTES);
  assert.equal(result.ok, false);
  assert.equal(result.refusal.status, 413);
  assert.ok(source.cancelled(), "the stream was cancelled");
  assert.ok(source.pulled() <= 8, `the broker read ${source.pulled()} chunks, not the full body`);
});

test("a declared length over the limit is refused before the read", async () => {
  const declared = (value) => {
    const source = chunked([10]);
    // The Request constructor does not let a caller set Content-Length. Give the reader a request-like value.
    const headers = new Headers({ "Content-Length": value });
    return { like: { headers, body: source.request.body }, pulled: source.pulled };
  };
  const over = declared(String(MAX_REQUEST_BYTES + 1));
  const result = await readBounded(over.like, MAX_REQUEST_BYTES);
  assert.equal(result.refusal?.status, 413);
  assert.equal(over.pulled(), 0, "nothing was read");
  for (const bad of ["-1", "1e3", "abc", "1".repeat(16), ""]) {
    const refusal = (await readBounded(declared(bad).like, MAX_REQUEST_BYTES)).refusal;
    assert.equal(refusal?.status, 400, `Content-Length "${bad}"`);
  }
  assert.ok((await readBounded(declared(String(MAX_REQUEST_BYTES)).like, MAX_REQUEST_BYTES)).ok);
});

test("a small body under a large limit does not hold a buffer of the limit (#154)", async () => {
  const max = 8 * 1024 * 1024;
  for (const request of [
    new Request("http://localhost/x", { method: "POST", body: "small" }),
    chunked([3, 2]).request,
  ]) {
    const result = await readBounded(request, max);
    assert.ok(result.ok);
    assert.equal(result.value.length, 5);
    assert.ok(result.value.buffer.byteLength <= 16 * 1024, `buffer of ${result.value.buffer.byteLength} bytes`);
  }
  const grown = await readBounded(chunked([20_000, 20_000]).request, max);
  assert.equal(grown.value.length, 40_000);
});

test("a large declared length with a short body does not make a buffer of the declared length (#154)", async () => {
  const max = 8 * 1024 * 1024;
  for (const declared of [String(max), String(max - 1), String(64 * 1024)]) {
    // The Request constructor does not let a caller set Content-Length. Give the reader a request-like value.
    const like = { headers: new Headers({ "Content-Length": declared }), body: chunked([5]).request.body };
    const result = await readBounded(like, max);
    assert.ok(result.ok, `Content-Length ${declared}`);
    assert.equal(result.value.length, 5);
    assert.ok(result.value.buffer.byteLength <= 16 * 1024, `buffer of ${result.value.buffer.byteLength} bytes`);
  }
  // A body of the declared length still reads in full: the buffer grows with the bytes.
  const full = { headers: new Headers({ "Content-Length": "40000" }), body: chunked([20_000, 20_000]).request.body };
  assert.equal((await readBounded(full, max)).value.length, 40_000);
});

test("a request without a body gives zero bytes", async () => {
  const result = await readBounded(new Request("http://localhost/x", { method: "POST" }), MAX_REQUEST_BYTES);
  assert.ok(result.ok);
  assert.equal(result.value.length, 0);
});

test("a body stream with chunks that are not bytes gets 400 and is cancelled", async () => {
  let cancelled = false;
  const body = new ReadableStream({
    pull(controller) {
      controller.enqueue("not bytes");
    },
    cancel() {
      cancelled = true;
    },
  });
  const result = await readBounded({ headers: new Headers(), body }, MAX_REQUEST_BYTES);
  assert.equal(result.ok, false);
  assert.equal(result.refusal.status, 400);
  assert.equal(result.refusal.code, "bad_request");
  assert.ok(cancelled, "the stream was cancelled");
});
