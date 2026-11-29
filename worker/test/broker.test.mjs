// Local tests of the coor broker edge in workerd through Miniflare: routes, identity and refusal of bad or huge input. No Cloudflare account is used.

import { test, before, after } from "node:test";
import assert from "node:assert/strict";
import { readFile } from "node:fs/promises";
import { ENVELOPE_FIELDS, MESSAGE_KINDS } from "../dist/protocol.js";
import { BASE, auth, openStream, replay, send, startBroker } from "./support/broker.mjs";

let mf;
before(async () => {
  mf = await startBroker();
});
after(async () => {
  await mf?.dispose();
});

async function refused(resPromise, status, code, what) {
  const res = await resPromise;
  const text = await res.text();
  assert.equal(res.status, status, `${what}: ${text}`);
  assert.equal(JSON.parse(text).error.code, code, what);
}

/** For a request far over the limit: the broker answers 413, or it closes the connection before the client wrote all the bytes. */
async function refusedOrCut(resPromise, what) {
  let res;
  try {
    res = await resPromise;
  } catch (error) {
    assert.match(String(error.cause?.code ?? error.cause?.message ?? error.message), /EPIPE|ECONNRESET|terminated|other side closed/, what);
    return;
  }
  await refused(res, 413, "too_large", what);
}

test("health answers with the protocol version", async () => {
  const res = await mf.dispatchFetch("http://localhost/health");
  assert.equal(res.status, 200);
  assert.deepEqual(await res.json(), { ok: true, service: "coor", protocol: 1 });
});

test("a bad channel name is refused at the edge", async () => {
  for (const path of ["/-x/repo/messages", "/owner/../messages", "/owner", "/own%65r/repo/messages"]) {
    await refused(mf.dispatchFetch(`http://localhost/v1/channels${path}`, { headers: auth() }), 400, "bad_channel", path);
  }
});

test("a request without a good token is refused and stores nothing", async () => {
  const base = "http://localhost/v1/channels/NeoTech/auth-test";
  const post = (headers) =>
    mf.dispatchFetch(`${base}/messages`, { method: "POST", headers: { "Content-Type": "application/json", ...headers }, body: '{"body":"x"}' });
  await refused(post({}), 401, "unauthorized", "no token");
  await refused(post({ Authorization: "Basic abc" }), 401, "unauthorized", "not Bearer");
  await refused(post({ Authorization: "Bearer other" }), 401, "unauthorized", "bad token");
  await refused(post({ Authorization: "Bearer dev:Bad Agent" }), 401, "unauthorized", "bad agent id");
  await refused(mf.dispatchFetch(`${base}/messages`), 401, "unauthorized", "replay");
  await refused(mf.dispatchFetch(`${base}/stream`, { headers: { Upgrade: "websocket" } }), 401, "unauthorized", "stream");
  const log = await replay(mf, "", { base });
  assert.deepEqual(log.body, { messages: [], first_seq: 1, last_seq: 0 });
});

test("without the local test mode the broker refuses each token", async () => {
  const closed = await startBroker({ devAuth: false });
  try {
    await refused(send(closed, { body: "x" }), 401, "unauthorized", "send");
    await refused(closed.dispatchFetch(`${BASE}/messages`, { headers: auth() }), 401, "unauthorized", "replay");
  } finally {
    await closed.dispose();
  }
});

test("the broker sets from, and a client cannot set a broker field", async () => {
  const base = "http://localhost/v1/channels/NeoTech/from-test";
  const res = await send(mf, { body: "hello", to: "group:worker" }, { agent: "m5-scout-3", base });
  assert.equal(res.status, 201);
  const stored = await res.json();
  assert.equal(stored.from, "m5-scout-3");
  assert.equal(stored.to, "group:worker");
  assert.equal(stored.channel, "NeoTech/from-test");
  for (const field of ["from", "seq", "ts", "v", "channel", "lease", "event"]) {
    await refused(send(mf, { body: "x", [field]: "m5-coordinator" }, { base }), 400, "bad_request", field);
  }
  assert.equal((await replay(mf, "", { base })).body.last_seq, 1);
});

test("bad input is refused cleanly and stores nothing", async () => {
  const base = "http://localhost/v1/channels/NeoTech/bad-input";
  const cases = {
    "not JSON": "{body:",
    "empty body": "",
    "an array": "[1]",
    "a string": '"x"',
    "no body field": "{}",
    "body is a number": '{"body":1}',
    "unknown field": '{"body":"x","extra":1}',
    "kind lease": '{"body":"x","kind":"lease"}',
    "bad to": '{"body":"x","to":"Group:X"}',
    "to is an object": '{"body":"x","to":{}}',
    "short nonce": '{"body":"x","nonce":"abc"}',
    "nonce with a space": '{"body":"x","nonce":"abcd efgh"}',
    "NUL in body": '{"body":"a\\u0000b"}',
    "lone surrogate": '{"body":"\\ud800"}',
    "bad UTF-8 bytes": new Uint8Array([0x7b, 0x22, 0x62, 0x6f, 0x64, 0x79, 0x22, 0x3a, 0x22, 0xff, 0xfe, 0x22, 0x7d]),
    "deep nesting": "[".repeat(8000),
  };
  for (const [what, body] of Object.entries(cases)) {
    await refused(send(mf, body, { base }), 400, "bad_request", what);
  }
  const noType = mf.dispatchFetch(`${base}/messages`, { method: "POST", headers: { ...auth(), "Content-Type": "text/plain" }, body: '{"body":"x"}' });
  await refused(noType, 400, "bad_request", "Content-Type");
  for (const query of ["?after=-1", "?after=x", "?after=1.5", "?limit=0", "?limit=501", "?after=1&after=2", "?token=abc", "?after=99999999999999999999"]) {
    await refused(mf.dispatchFetch(`${base}/messages${query}`, { headers: auth() }), 400, "bad_request", query);
  }
  await refused(mf.dispatchFetch(`${base}/stream`, { headers: auth() }), 426, "upgrade_required", "stream without upgrade");
  await refused(mf.dispatchFetch(`${base}/messages`, { method: "DELETE", headers: auth() }), 405, "method_not_allowed", "DELETE");
  await refused(mf.dispatchFetch(`${base}/nothing`, { headers: auth() }), 404, "not_found", "unknown resource");
  await refused(mf.dispatchFetch(`${base}/messages/1`, { headers: auth() }), 404, "not_found", "extra segment");
  // The lease and heartbeat routes have their tests in leases.test.mjs.
  await refused(mf.dispatchFetch(`${base}/leases/a/b`, { method: "DELETE", headers: auth() }), 400, "bad_request", "lease key with a raw /");
  assert.deepEqual((await replay(mf, "", { base })).body, { messages: [], first_seq: 1, last_seq: 0 });
  // The broker still works after all the refusals.
  assert.equal((await send(mf, { body: "ok" }, { base })).status, 201);
});

test("a huge message is refused and the limit is exact", async () => {
  const base = "http://localhost/v1/channels/NeoTech/huge";
  const ok = await send(mf, { body: "a".repeat(8192) }, { base });
  assert.equal(ok.status, 201);
  assert.equal((await ok.json()).body.length, 8192);
  assert.equal((await send(mf, { body: "é".repeat(4096) }, { base })).status, 201);
  await refused(send(mf, { body: "a".repeat(8193) }, { base }), 413, "too_large", "8193 bytes");
  await refused(send(mf, { body: "é".repeat(4097) }, { base }), 413, "too_large", "8194 bytes in 4097 characters");
  await refused(send(mf, { body: "a".repeat(17000) }, { base }), 413, "too_large", "request over 16384 bytes");
  await refusedOrCut(send(mf, { body: "a".repeat(4 * 1024 * 1024) }, { base }), "4 MiB request");
  // A body without Content-Length is also cut off at the limit.
  const chunk = new TextEncoder().encode("a".repeat(4096));
  let sent = 0;
  const stream = new ReadableStream({
    pull(controller) {
      if (sent++ < 5) controller.enqueue(chunk);
      else controller.close();
    },
  });
  const streamed = mf.dispatchFetch(`${base}/messages`, {
    method: "POST",
    headers: { ...auth(), "Content-Type": "application/json" },
    body: stream,
    duplex: "half",
  });
  await refusedOrCut(streamed, "chunked request");
  assert.equal((await replay(mf, "", { base })).body.last_seq, 2);
});

test("bad stream frames get an error frame and the socket stays usable", async () => {
  const base = "http://localhost/v1/channels/NeoTech/frames";
  await send(mf, { body: "one" }, { base });
  const reader = await openStream(mf, { base });
  const bad = ["{", "[]", '{"op":"send","body":"x"}', '{"op":"subscribe","after":-1}', '{"op":"subscribe","after":"1"}', '{"op":"subscribe","token":"x"}', '{"op":"subscribe","after":7}'];
  for (const frame of bad) reader.ws.send(frame);
  reader.ws.send(new Uint8Array([1, 2, 3]));
  reader.ws.send(JSON.stringify({ op: "subscribe", after: 0, pad: "a".repeat(20000) }));
  reader.ws.send('{"op":"heartbeat"}');
  await reader.until((frames) => frames.length === bad.length + 3, "error frames");
  const codes = reader.frames.map((frame) => frame.error?.code);
  assert.deepEqual(codes, [...bad.map(() => "bad_request"), "bad_request", "too_large", undefined]);
  assert.deepEqual({ ...reader.frames.at(-1), now: "" }, { op: "heartbeat", leases: [], now: "" }, "a heartbeat needs no subscribe");
  assert.equal(reader.messages().length, 0, "a reader that did not subscribe gets no message");
  reader.ws.send('{"op":"subscribe","after":0}');
  await reader.until(() => reader.messages().length === 1, "the message after a good subscribe");
  assert.equal(reader.messages()[0].body, "one");
  reader.close();
});

test("the JSON Schema and the Worker agree on the envelope", async () => {
  const schemaUrl = new URL("../../schema/message.schema.json", import.meta.url);
  const schema = JSON.parse(await readFile(schemaUrl, "utf8"));
  assert.deepEqual(schema.required, [...ENVELOPE_FIELDS]);
  assert.deepEqual(schema.properties.kind.enum, [...MESSAGE_KINDS]);
  assert.equal(schema.properties.v.const, 1);
  const base = "http://localhost/v1/channels/NeoTech/schema";
  const stored = await (await send(mf, { body: "check", nonce: "nonce-0001" }, { base })).json();
  for (const key of schema.required) assert.ok(key in stored, key);
  for (const [key, value] of Object.entries(stored)) {
    const rule = schema.properties[key];
    assert.ok(rule, `the field ${key} is in the schema`);
    if (rule.pattern) assert.match(value, new RegExp(rule.pattern), key);
  }
  assert.match(stored.ts, /^\d{4}-\d\d-\d\dT\d\d:\d\d:\d\d\.\d{3}Z$/);
});
