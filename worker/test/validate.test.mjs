// Property and fuzz tests of the message parser (worker/src/validate.ts): random input never throws, and each accepted value obeys schema/message.schema.json.

import { test } from "node:test";
import assert from "node:assert/strict";
import { readFile } from "node:fs/promises";
import { decodeUtf8, parseClientFrame, parseReplayQuery, parseSendBody } from "../dist/validate.js";

/** A small seeded generator (mulberry32), so that a failure can be repeated. */
function prng(seed) {
  let a = seed >>> 0;
  return () => {
    a = (a + 0x6d2b79f5) >>> 0;
    let t = a;
    t = Math.imul(t ^ (t >>> 15), t | 1);
    t ^= t + Math.imul(t ^ (t >>> 7), t | 61);
    return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
  };
}

const schema = JSON.parse(await readFile(new URL("../../schema/message.schema.json", import.meta.url), "utf8"));
const TO = new RegExp(schema.properties.to.pattern);
const NONCE = new RegExp(schema.properties.nonce.pattern);
const utf8Length = (text) => new TextEncoder().encode(text).length;

function checkAccepted(value, source) {
  assert.match(value.to, TO, source);
  assert.equal(typeof value.body, "string");
  assert.ok(utf8Length(value.body) <= schema.properties.body.maxLength, source);
  assert.ok(!value.body.includes("\u0000"), source);
  assert.equal(value.body, new TextDecoder().decode(new TextEncoder().encode(value.body)), "the body has a UTF-8 form");
  assert.match(value.nonce, NONCE, source);
}

const PIECES = [
  '"',
  "{",
  "}",
  "[",
  "]",
  ":",
  ",",
  "\\",
  "\\u0000",
  "\\ud800",
  "\\udc00",
  "null",
  "true",
  "1e999",
  "-0",
  "body",
  "to",
  "kind",
  "nonce",
  "seq",
  "from",
  "all",
  "group:",
  "msg",
  "lease",
  "__proto__",
  "constructor",
  " ",
  "\n",
  "é",
  "😀",
  "\u0000",
  "a".repeat(9000),
];
const VALUES = [
  undefined,
  null,
  0,
  -1,
  1.5,
  true,
  "",
  "all",
  "group:worker",
  "m5-worker-2",
  "Group:X",
  "msg",
  "lease",
  "event",
  "abcdefgh",
  "abc",
  "a".repeat(65),
  "x".repeat(8192),
  "x".repeat(8193),
  "é".repeat(4097),
  "\ud800",
  "a\u0000b",
  [],
  {},
  ["all"],
  { body: "x" },
];
const KEYS = [
  "to",
  "kind",
  "body",
  "nonce",
  "v",
  "seq",
  "ts",
  "channel",
  "from",
  "lease",
  "event",
  "extra",
  "__proto__",
  "op",
  "after",
];

test("fuzz: the send parser never throws and accepts only what the schema permits", () => {
  const random = prng(20261129);
  const pick = (list) => list[Math.floor(random() * list.length)];
  let accepted = 0;
  for (let i = 0; i < 20000; i++) {
    let text;
    if (random() < 0.5) {
      text = Array.from({ length: Math.floor(random() * 12) }, () => pick(PIECES)).join("");
    } else {
      const object = {};
      const count = Math.floor(random() * 5);
      if (random() < 0.8) object.body = random() < 0.7 ? "text" : pick(VALUES);
      if (random() < 0.7) object.nonce = random() < 0.8 ? "abcdefgh" : pick(VALUES);
      for (let k = 0; k < count; k++)
        Object.defineProperty(object, pick(KEYS), {
          value: pick(VALUES),
          enumerable: true,
          configurable: true,
          writable: true,
        });
      text = JSON.stringify(object);
    }
    const result = parseSendBody(text);
    if (result.ok) {
      accepted++;
      checkAccepted(result.value, text.slice(0, 200));
    } else {
      assert.ok([400, 413].includes(result.refusal.status), text.slice(0, 200));
      assert.ok(["bad_request", "too_large"].includes(result.refusal.code));
      assert.ok(result.refusal.message.length < 200, "a refusal does not repeat the input");
    }
  }
  assert.ok(accepted > 500, `the fuzz must also make good input (${accepted})`);
});

test("fuzz: the frame and query parsers never throw", () => {
  const random = prng(7);
  const pick = (list) => list[Math.floor(random() * list.length)];
  for (let i = 0; i < 10000; i++) {
    const object = {};
    if (random() < 0.8) object.op = pick(["subscribe", "heartbeat", "send", 1, null]);
    if (random() < 0.6) object.after = pick([0, 1, 42, -1, 1.5, "1", null, 2 ** 53, 1e308]);
    if (random() < 0.1) object[pick(KEYS)] = pick(VALUES) ?? null;
    const frame = random() < 0.2 ? Array.from({ length: 6 }, () => pick(PIECES)).join("") : JSON.stringify(object);
    const result = parseClientFrame(random() < 0.02 ? new ArrayBuffer(4) : frame);
    if (result.ok && result.value.op === "subscribe") {
      assert.ok(Number.isSafeInteger(result.value.after) && result.value.after >= 0, frame);
    }
    const params = new URLSearchParams();
    for (let k = 0; k < Math.floor(random() * 3); k++)
      params.append(
        pick(["after", "limit", "token"]),
        String(pick([0, 1, 500, 501, -1, "x", "", "1e3", " 1", "007", 2 ** 60])),
      );
    const query = parseReplayQuery(params);
    if (query.ok) {
      assert.ok(Number.isSafeInteger(query.value.after) && query.value.after >= 0, params.toString());
      assert.ok(query.value.limit >= 1 && query.value.limit <= 500, params.toString());
    }
  }
});

test("each rule of the send parser, one by one", () => {
  assert.deepEqual(parseSendBody('{"body":"hi","nonce":"abcdefgh"}'), {
    ok: true,
    value: { to: "all", body: "hi", nonce: "abcdefgh" },
  });
  for (const text of [
    '{"body":"hi"}',
    '{"body":"hi","nonce":null}',
    '{"body":"hi","nonce":1}',
    '{"body":"hi","nonce":"abc"}',
  ]) {
    const refusal = parseSendBody(text).refusal;
    assert.equal(refusal?.status, 400, text);
    assert.match(refusal.message, /"nonce" is required/, text);
  }
  assert.deepEqual(parseSendBody('{"body":"","to":"m5-worker-2","kind":"msg","nonce":"abcdefgh"}').value, {
    to: "m5-worker-2",
    body: "",
    nonce: "abcdefgh",
  });
  assert.equal(
    parseSendBody('{"body":"x","from":"m5-coordinator"}').refusal.message,
    'the field "from" is set by the broker only',
  );
  assert.equal(parseSendBody('{"body":"x","__proto__":{"to":"all"}}').ok, false);
  assert.equal(parseSendBody(`{"body":"${"é".repeat(4096)}","nonce":"abcdefgh"}`).ok, true);
  assert.equal(parseSendBody(`{"body":"${"é".repeat(4097)}","nonce":"abcdefgh"}`).refusal.status, 413);
  // The frame limit counts bytes of UTF-8, not UTF-16 units.
  const frame = (pad) => JSON.stringify({ op: "subscribe", after: 0, pad });
  assert.equal(
    parseClientFrame(frame("é".repeat(8000))).refusal.status,
    400,
    "16 kB of bytes in 8 k characters: under the limit, unknown field",
  );
  assert.equal(
    parseClientFrame(frame("é".repeat(8192))).refusal.status,
    413,
    "over 16384 bytes in under 16384 characters",
  );
  assert.equal(parseClientFrame(frame("a".repeat(17000))).refusal.status, 413);
  assert.equal(decodeUtf8(new Uint8Array([0xc3, 0x28])), null);
  assert.equal(decodeUtf8(new Uint8Array([0xc3, 0xa9])), "é");
});
