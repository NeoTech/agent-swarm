// Local tests of the coor broker edge in workerd through Miniflare: routes, identity and refusal of bad or huge input. No Cloudflare account is used.

import { test, before, after } from "node:test";
import assert from "node:assert/strict";
import { readFile } from "node:fs/promises";
import { ENVELOPE_FIELDS, MESSAGE_KINDS, MAX_BODY_BYTES } from "../dist/protocol.js";
import { parseChannelName } from "../dist/channel.js";
import { BASE, auth, openStream, replay, send, startBroker } from "./support/broker.mjs";

const schemaUrl = new URL("../../schema/message.schema.json", import.meta.url);
const vectorsUrl = new URL("../../schema/channel-names.txt", import.meta.url);

/** Read schema/channel-names.txt: "ok <name> <key>" or "bad <name>" lines. */
async function channelVectors() {
  const text = await readFile(vectorsUrl, "utf8");
  const vectors = [];
  for (const line of text.split("\n")) {
    if (line === "" || line.startsWith("#")) continue;
    const [verdict, name, key] = line.split(" ");
    assert.ok(verdict === "ok" || verdict === "bad", line);
    vectors.push({ ok: verdict === "ok", name, key });
  }
  return vectors;
}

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

/**
 * For a request far over the limit: the broker answers 413, or it closes the
 * connection before the client wrote all the bytes. The close can also come
 * while the client reads the answer. The exact 413 is pinned in
 * test/body.test.mjs.
 */
async function refusedOrCut(resPromise, what) {
  try {
    await refused(resPromise, 413, "too_large", what);
  } catch (error) {
    if (error instanceof assert.AssertionError) throw error;
    assert.match(
      String(error.cause?.code ?? error.cause?.message ?? error.message),
      /EPIPE|ECONNRESET|terminated|other side closed/,
      what,
    );
  }
}

test("health answers with the protocol version", async () => {
  const res = await mf.dispatchFetch("http://localhost/health");
  assert.equal(res.status, 200);
  const body = await res.json();
  // The version fields are pinned in test/version.test.mjs.
  assert.deepEqual(
    { ok: body.ok, service: body.service, protocol: body.protocol },
    { ok: true, service: "coor", protocol: 1 },
  );
});

test("a bad channel name is refused at the edge", async () => {
  // The URL parser removes ".." before the Worker reads the path, so
  // "/owner/../messages" has the owner "messages" and no repository. The
  // shared vectors below pin the rule for "..".
  for (const path of [
    "/-x/repo/messages",
    "/o_x/repo/messages",
    "/owner/../messages",
    "/owner",
    "/own%65r/repo/messages",
  ]) {
    await refused(
      mf.dispatchFetch(`http://localhost/v1/channels${path}`, { headers: auth() }),
      400,
      "bad_channel",
      path,
    );
  }
});

test("a request without a good token is refused and stores nothing", async () => {
  const base = "http://localhost/v1/channels/NeoTech/auth-test";
  const post = (headers) =>
    mf.dispatchFetch(`${base}/messages`, {
      method: "POST",
      headers: { "Content-Type": "application/json", ...headers },
      body: '{"body":"x"}',
    });
  await refused(post({}), 401, "unauthorized", "no token");
  await refused(post({ Authorization: "Basic abc" }), 401, "unauthorized", "not Bearer");
  await refused(post({ Authorization: "Bearer other" }), 401, "unauthorized", "bad token");
  await refused(post({ Authorization: "Bearer dev:Bad Agent" }), 401, "unauthorized", "bad agent id");
  await refused(send(mf, { body: "x" }, { agent: "all", base }), 401, "unauthorized", "reserved sender");
  await refused(mf.dispatchFetch(`${base}/messages`), 401, "unauthorized", "replay");
  await refused(
    mf.dispatchFetch(`${base}/stream`, { headers: { Upgrade: "websocket" } }),
    401,
    "unauthorized",
    "stream",
  );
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

test("the local test mode has no effect on a host that is not loopback", async () => {
  // A deployed broker with COOR_DEV_AUTH set by error: the request URL has
  // the public host, so the test identity is refused and nothing is stored.
  for (const host of [
    "broker.example",
    "coor.example.workers.dev",
    "localhost.example",
    "127.0.0.1.example",
    "10.0.0.1",
  ]) {
    const base = `http://${host}/v1/channels/NeoTech/dev-host`;
    await refused(send(mf, { body: "x" }, { base }), 401, "unauthorized", `send to ${host}`);
    await refused(mf.dispatchFetch(`${base}/messages`, { headers: auth() }), 401, "unauthorized", `replay on ${host}`);
    await refused(
      mf.dispatchFetch(`${base}/stream`, { headers: { ...auth(), Upgrade: "websocket" } }),
      401,
      "unauthorized",
      `stream on ${host}`,
    );
  }
  for (const host of ["localhost", "127.0.0.1", "[::1]"]) {
    const base = `http://${host}/v1/channels/NeoTech/dev-host`;
    assert.equal((await send(mf, { body: "x" }, { base })).status, 201, host);
  }
  assert.equal((await replay(mf, "", { base: "http://localhost/v1/channels/NeoTech/dev-host" })).body.last_seq, 3);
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
    "no body field": '{"nonce":"nonce-0001"}',
    "body is a number": '{"body":1,"nonce":"nonce-0001"}',
    "unknown field": '{"body":"x","nonce":"nonce-0001","extra":1}',
    "kind lease": '{"body":"x","nonce":"nonce-0001","kind":"lease"}',
    "bad to": '{"body":"x","nonce":"nonce-0001","to":"Group:X"}',
    "to is an object": '{"body":"x","nonce":"nonce-0001","to":{}}',
    "no nonce": '{"body":"x"}',
    "nonce is null": '{"body":"x","nonce":null}',
    "short nonce": '{"body":"x","nonce":"abc"}',
    "nonce with a space": '{"body":"x","nonce":"abcd efgh"}',
    "NUL in body": '{"body":"a\\u0000b","nonce":"nonce-0001"}',
    "lone surrogate": '{"body":"\\ud800","nonce":"nonce-0001"}',
    "bad UTF-8 bytes": new Uint8Array([0x7b, 0x22, 0x62, 0x6f, 0x64, 0x79, 0x22, 0x3a, 0x22, 0xff, 0xfe, 0x22, 0x7d]),
    "deep nesting": "[".repeat(8000),
  };
  for (const [what, body] of Object.entries(cases)) {
    await refused(send(mf, body, { base }), 400, "bad_request", what);
  }
  const noType = mf.dispatchFetch(`${base}/messages`, {
    method: "POST",
    headers: { ...auth(), "Content-Type": "text/plain" },
    body: '{"body":"x","nonce":"nonce-0001"}',
  });
  await refused(noType, 400, "bad_request", "Content-Type");
  for (const query of [
    "?after=-1",
    "?after=x",
    "?after=1.5",
    "?limit=0",
    "?limit=501",
    "?after=1&after=2",
    "?token=abc",
    "?after=99999999999999999999",
  ]) {
    await refused(mf.dispatchFetch(`${base}/messages${query}`, { headers: auth() }), 400, "bad_request", query);
  }
  await refused(
    mf.dispatchFetch(`${base}/stream`, { headers: auth() }),
    426,
    "upgrade_required",
    "stream without upgrade",
  );
  await refused(
    mf.dispatchFetch(`${base}/messages`, { method: "DELETE", headers: auth() }),
    405,
    "method_not_allowed",
    "DELETE",
  );
  await refused(mf.dispatchFetch(`${base}/nothing`, { headers: auth() }), 404, "not_found", "unknown resource");
  await refused(mf.dispatchFetch(`${base}/messages/1`, { headers: auth() }), 404, "not_found", "extra segment");
  // The lease and heartbeat routes have their tests in leases.test.mjs.
  await refused(
    mf.dispatchFetch(`${base}/leases/a/b`, { method: "DELETE", headers: auth() }),
    400,
    "bad_request",
    "lease key with a raw /",
  );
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
  // The exact 413 of a body without Content-Length is pinned in test/body.test.mjs.
  assert.equal((await replay(mf, "", { base })).body.last_seq, 2);
});

test("bad stream frames get an error frame and the socket stays usable", async () => {
  const base = "http://localhost/v1/channels/NeoTech/frames";
  await send(mf, { body: "one" }, { base });
  const reader = await openStream(mf, { base });
  const bad = [
    "{",
    "[]",
    '{"op":"send","body":"x"}',
    '{"op":"subscribe","after":-1}',
    '{"op":"subscribe","after":"1"}',
    '{"op":"subscribe","token":"x"}',
    '{"op":"subscribe","after":7}',
  ];
  for (const frame of bad) reader.ws.send(frame);
  reader.ws.send(new Uint8Array([1, 2, 3]));
  reader.ws.send(JSON.stringify({ op: "subscribe", after: 0, pad: "a".repeat(20000) }));
  // The frame limit is in bytes: 9000 characters of 2 bytes each are over it.
  reader.ws.send(JSON.stringify({ op: "subscribe", after: 0, pad: "é".repeat(9000) }));
  reader.ws.send('{"op":"heartbeat"}');
  await reader.until((frames) => frames.length === bad.length + 4, "error frames");
  const codes = reader.frames.map((frame) => frame.error?.code);
  assert.deepEqual(codes, [...bad.map(() => "bad_request"), "bad_request", "too_large", "too_large", undefined]);
  assert.deepEqual(
    { ...reader.frames.at(-1), now: "" },
    { op: "heartbeat", leases: [], now: "" },
    "a heartbeat needs no subscribe",
  );
  assert.equal(reader.messages().length, 0, "a reader that did not subscribe gets no message");
  reader.ws.send('{"op":"subscribe","after":0}');
  await reader.until(() => reader.messages().length === 1, "the message after a good subscribe");
  assert.equal(reader.messages()[0].body, "one");
  // A second subscribe on the live socket is refused and sends no backlog again.
  const before = reader.frames.length;
  reader.ws.send('{"op":"subscribe","after":0}');
  await reader.until((frames) => frames.length === before + 1, "the answer to a second subscribe");
  assert.equal(reader.frames[before].error?.code, "bad_request");
  assert.match(reader.frames[before].error.message, /already subscribed/);
  // The socket is still live: a new message comes one time.
  assert.equal((await send(mf, { body: "two" }, { base })).status, 201);
  await reader.until(() => reader.messages().length === 2, "the live message after a refused subscribe");
  assert.deepEqual(
    reader.messages().map((m) => m.body),
    ["one", "two"],
  );
  reader.close();
});

test("the JSON Schema and the Worker agree on the envelope", async () => {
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

test("the JSON Schema keeps the rules of docs/protocol.md", async () => {
  const schema = JSON.parse(await readFile(schemaUrl, "utf8"));
  // A reader ignores an unknown field, so no object of the schema is closed.
  assert.notEqual(schema.additionalProperties, false);
  assert.notEqual(schema.$defs.lease.additionalProperties, false);
  // The body limit is in bytes. maxLength counts characters: it is the same
  // number, as an upper bound, and the schema says so.
  assert.equal(schema.properties.body.maxLength, MAX_BODY_BYTES);
  assert.match(schema.properties.body.description, /bytes of UTF-8/);
  // Each kind requires its own field: nonce for msg, lease and event.
  const required = Object.fromEntries(schema.allOf.map((rule) => [rule.if.properties.kind.const, rule.then.required]));
  assert.deepEqual(required, {
    msg: ["nonce"],
    lease: ["lease"],
    event: ["event"],
    command: ["nonce", "command"],
    ack: ["reply_to", "nonce"],
  });
  assert.ok(!schema.required.includes("nonce"), "a broker message has no nonce");
});

test("the Worker and the JSON Schema agree with the shared channel-name vectors", async () => {
  const schema = JSON.parse(await readFile(schemaUrl, "utf8"));
  const pattern = new RegExp(schema.properties.channel.pattern, "u");
  const vectors = await channelVectors();
  assert.ok(vectors.length >= 20, "the vector file is not empty");
  for (const v of vectors) {
    const result = parseChannelName(v.name);
    assert.equal(result.ok, v.ok, `Worker: ${v.name}`);
    assert.equal(pattern.test(v.name), v.ok, `schema: ${v.name}`);
    if (result.ok) {
      assert.equal(result.display, v.name);
      assert.equal(result.key, v.key, `key: ${v.name}`);
    }
  }
});

test("names that differ only in case have one Durable Object key", () => {
  const upper = parseChannelName("NeoTech/Camcraft");
  const lower = parseChannelName("neotech/camcraft");
  assert.ok(upper.ok && lower.ok);
  assert.equal(upper.key, lower.key);
});
