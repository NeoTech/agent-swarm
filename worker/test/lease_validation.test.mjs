// Local workerd tests for the lease and heartbeat input rules in docs/protocol.md.
import { test, before, after } from "node:test";
import assert from "node:assert/strict";
import { auth, listLeases, replay, send, startBroker } from "./support/broker.mjs";

let mf;
before(async () => {
  mf = await startBroker();
});
after(async () => {
  await mf?.dispose();
});

test("bad lease input is refused at the edge and stores nothing", async () => {
  const base = "http://localhost/v1/channels/owner/lease-validation";
  const post = (body, headers = { "Content-Type": "application/json" }) =>
    mf.dispatchFetch(`${base}/leases`, { method: "POST", headers: { ...auth(), ...headers }, body });
  const cases = [
    [() => post("{"), 400, "bad_request"],
    [() => post("[]"), 400, "bad_request"],
    [() => post('{"key":"issue:7"}'), 400, "bad_request"],
    [() => post('{"key":"issue:7","kind":"work","holder":"m5-worker-9"}'), 400, "bad_request"],
    [() => post('{"key":"issue:7","kind":"work","expires_at":"2099-01-01T00:00:00.000Z"}'), 400, "bad_request"],
    [() => post('{"key":"issue:7","kind":"review"}'), 400, "bad_request"],
    [() => post('{"key":"issue:7","kind":"work"}', {}), 400, "bad_request"],
    [() => post(new Uint8Array([0x7b, 0xff, 0x7d])), 400, "bad_request"],
    [
      () =>
        post(JSON.stringify({ key: "issue:7", kind: "work", modules: Array.from({ length: 33 }, (_, i) => `m${i}`) })),
      413,
      "too_large",
    ],
    [() => post(JSON.stringify({ key: "issue:7", kind: "work", modules: ["x".repeat(17000)] })), 413, "too_large"],
    [
      () =>
        mf.dispatchFetch(`${base}/leases`, {
          method: "POST",
          headers: { "Content-Type": "application/json" },
          body: '{"key":"issue:7","kind":"work"}',
        }),
      401,
      "unauthorized",
    ],
    [() => mf.dispatchFetch(`${base}/leases`, { headers: {} }), 401, "unauthorized"],
    [
      () =>
        mf.dispatchFetch(`${base}/leases`, {
          method: "POST",
          headers: { Authorization: "Bearer dev:broker", "Content-Type": "application/json" },
          body: '{"key":"issue:7","kind":"work"}',
        }),
      401,
      "unauthorized",
    ],
    [() => mf.dispatchFetch(`${base}/leases?token=x`, { headers: auth() }), 400, "bad_request"],
    [() => mf.dispatchFetch(`${base}/leases`, { method: "PUT", headers: auth() }), 405, "method_not_allowed"],
    [
      () => mf.dispatchFetch(`${base}/leases/issue%3A7`, { method: "POST", headers: auth() }),
      405,
      "method_not_allowed",
    ],
    [() => mf.dispatchFetch(`${base}/leases/issue%3A07`, { method: "DELETE", headers: auth() }), 400, "bad_request"],
    [() => mf.dispatchFetch(`${base}/leases/%ff`, { method: "DELETE", headers: auth() }), 400, "bad_request"],
    [() => mf.dispatchFetch(`${base}/leases/`, { method: "DELETE", headers: auth() }), 400, "bad_request"],
    [() => mf.dispatchFetch(`${base}/heartbeat`, { method: "GET", headers: auth() }), 405, "method_not_allowed"],
    [
      () =>
        mf.dispatchFetch(`${base}/heartbeat`, {
          method: "POST",
          headers: { ...auth(), "Content-Type": "application/json" },
          body: '{"expires_at":"x"}',
        }),
      400,
      "bad_request",
    ],
    [() => mf.dispatchFetch(`${base}/heartbeat/x`, { method: "POST", headers: auth() }), 404, "not_found"],
  ];
  for (const [index, [request, status, code]] of cases.entries()) {
    const res = await request();
    const text = await res.text();
    assert.equal(res.status, status, `case ${index}: ${text}`);
    assert.equal(JSON.parse(text).error.code, code, `case ${index}`);
  }
  assert.equal(
    (await mf.dispatchFetch(`${base}/heartbeat`, { method: "POST", headers: auth() })).status,
    200,
    "a heartbeat with no body",
  );
  assert.deepEqual((await listLeases(mf, "m5-worker-1", { base })).body.leases, []);
  assert.equal((await replay(mf, "", { base })).body.last_seq, 0);
  // A client cannot write a lease message, and cannot send as the broker.
  assert.equal((await send(mf, { body: "x", kind: "lease" }, { base })).status, 400);
  assert.equal((await send(mf, { body: "x", lease: { op: "take" } }, { base })).status, 400);
});
