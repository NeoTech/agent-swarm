// Settings, approval, protected grant and revoke of runner hosts (NeoTech/agent-swarm#304; docs/protocol.md, section 31), through Miniflare. No GitHub call.
import assert from "node:assert/strict";
import { test } from "node:test";
import { BASE, auth, startBroker } from "./support/broker.mjs";
import { issueToken, revoke, startTokenBroker } from "./support/tokens.mjs";
import {
  ADMIN,
  CREATOR,
  HOST,
  approvedHost,
  call,
  config,
  hex,
  printOf,
  result,
  stored,
  turnOn,
} from "./support/runners.mjs";

const audit = async (mf, base = BASE) =>
  (await (await mf.dispatchFetch(`${base}/audit`, { headers: auth(ADMIN) })).json()).entries;

async function broker(t) {
  const mf = await startBroker();
  t.after(() => mf.dispose());
  return mf;
}

test("the service is off by default, and only the right role changes each setting", async (t) => {
  const mf = await broker(t);
  await approvedHost(mf, HOST, []);
  assert.deepEqual(result(await call(mf, HOST, { op: "request", labels: ["pr-test"] })), [409, "runners_off"]);
  for (const role of ["reader", "sender", "worker", "coordinator"])
    assert.deepEqual(result(await call(mf, `x:${role}`, { op: "config", set: { labels: ["a"] } })), [403, "forbidden"]);
  const own = await call(mf, "chief:channel-admin", { op: "config", set: { creator: "runner-maker", labels: ["a"] } });
  assert.equal(own.status, 200, "a channel-admin sets the normal settings of its channel");
  // D3 and D6: the protected labels and the wide permission are for an admin.
  for (const set of [{ protected_labels: ["a"] }, { wide_permission: true }]) {
    assert.deepEqual(result(await call(mf, "chief:channel-admin", { op: "config", set })), [403, "forbidden"]);
    assert.equal((await config(mf, set)).status, 200);
  }
  const bad = [
    { labels: ["Upper"] },
    { labels: ["self-hosted"] },
    { labels: ["a", "a"] },
    { labels: ["a b"] },
    { protected_labels: ["not-in-labels"] },
    { label_events: ["pull_request_target"] },
    { label_events: ["pull_request"] },
    { label_events: ["issue_comment"] },
    { label_events: ["workflow_run"] },
    { label_events: [] },
    { max_per_host: 0 },
    { max_per_channel: 65 },
    { wide_permission: "yes" },
    { creator: "all" },
    { other: 1 },
    {},
  ];
  for (const set of bad) assert.deepEqual(result(await config(mf, set)), [400, "bad_request"], JSON.stringify(set));
  const lines = (await audit(mf)).filter((entry) => entry.what === "runner_config");
  assert.equal(lines.length, 3, "a refused change has no line");
  assert.equal(lines[2].target, "runner settings: creator none -> runner-maker; labels none -> a");
  // The same values again change nothing and write no line.
  assert.equal((await config(mf, { labels: ["a"] })).status, 200);
  assert.equal((await audit(mf)).filter((entry) => entry.what === "runner_config").length, 3);
});

test("an approval needs the fingerprint of the host, and gives the approved labels only", async (t) => {
  const mf = await broker(t);
  await turnOn(mf, { labels: ["pr-test", "cut", "extra"] });
  const key = hex(32);
  for (const role of ["reader", "sender"])
    assert.deepEqual(result(await call(mf, `h:${role}`, { op: "enrol", public_key: key })), [403, "forbidden"]);
  assert.deepEqual(result(await call(mf, HOST, { op: "request", labels: ["cut"] })), [403, "host_not_approved"]);
  const enrolled = await call(mf, HOST, { op: "enrol", public_key: key });
  assert.deepEqual([enrolled.status, enrolled.body.state, enrolled.body.fingerprint], [201, "pending", printOf(key)]);
  assert.deepEqual(result(await call(mf, HOST, { op: "request", labels: ["cut"] })), [403, "host_not_approved"]);
  const approve = (extra, who = ADMIN) =>
    call(mf, who, { op: "approve", host: "host-one", fingerprint: printOf(key), labels: ["cut"], ...extra });
  assert.deepEqual(result(await approve({ fingerprint: hex(32) })), [409, "fingerprint"]);
  assert.deepEqual(result(await approve({ host: "host-two" })), [404, "not_found"]);
  assert.deepEqual(result(await approve({ labels: ["other"] })), [403, "label_not_allowed"]);
  for (const role of ["worker", "coordinator"])
    assert.deepEqual(result(await approve({}, `x:${role}`)), [403, "forbidden"], role);
  assert.equal((await approve({}, "chief:channel-admin")).status, 200);
  // An unapproved label is refused, also when the channel allows it for other hosts.
  assert.deepEqual(result(await call(mf, HOST, { op: "request", labels: ["extra"] })), [403, "label_not_granted"]);
  assert.deepEqual(result(await call(mf, HOST, { op: "request", labels: ["cut", "extra"] })), [403, "label_not_granted"]);
  assert.deepEqual(result(await call(mf, HOST, { op: "request", labels: [] })), [400, "bad_request"]);
  assert.equal((await call(mf, HOST, { op: "request", labels: ["cut"] })).status, 201);
  // A label that leaves the channel settings leaves each grant.
  await config(mf, { labels: ["pr-test"] });
  assert.deepEqual(result(await call(mf, HOST, { op: "request", labels: ["cut"] })), [403, "label_not_granted"]);
  // A new key waits for a new approval.
  const next = await call(mf, HOST, { op: "enrol", public_key: hex(32) });
  assert.deepEqual([next.status, next.body.state, next.body.labels], [201, "pending", []]);
  assert.deepEqual(result(await call(mf, HOST, { op: "request", labels: ["pr-test"] })), [403, "host_not_approved"]);
});

test("a protected label needs a second approval by an admin, and a host never mixes the two kinds (D3)", async (t) => {
  const mf = await broker(t);
  await turnOn(mf, { labels: ["pr-test", "cut"], protected_labels: ["cut"] });
  const key = await approvedHost(mf, HOST, ["pr-test"]);
  const again = { op: "approve", host: "host-one", fingerprint: printOf(key) };
  assert.deepEqual(result(await call(mf, ADMIN, { ...again, labels: ["cut"] })), [403, "label_protected"]);
  assert.deepEqual(result(await call(mf, HOST, { op: "request", labels: ["cut"] })), [403, "label_not_granted"]);
  const grant = (who) => call(mf, who, { op: "grant", host: "host-one", label: "cut" });
  assert.deepEqual(result(await grant(ADMIN)), [409, "label_mix"]);
  assert.equal((await call(mf, ADMIN, { ...again, labels: [] })).status, 200);
  assert.deepEqual(result(await grant("chief:channel-admin")), [403, "forbidden"]);
  assert.equal((await grant(ADMIN)).status, 200);
  assert.deepEqual(result(await call(mf, ADMIN, { op: "grant", host: "host-one", label: "pr-test" })), [
    403,
    "label_not_allowed",
  ]);
  const asked = await call(mf, HOST, { op: "request", labels: ["cut"] });
  assert.equal(asked.status, 201);
  // The creating agent needs the role admin for a protected label.
  const { sealed } = await import("./support/runners.mjs");
  const put = (who) => call(mf, who, { op: "put", id: asked.body.id, runner_id: 5, secret: sealed() });
  assert.deepEqual(result(await put("runner-maker:channel-admin")), [403, "label_protected"]);
  assert.equal((await put(CREATOR)).status, 201);
  // An old normal label that becomes protected is not a grant of the protected label.
  await approvedHost(mf, "host-two:worker", ["pr-test"]);
  await config(mf, { protected_labels: ["cut", "pr-test"] });
  assert.deepEqual(result(await call(mf, "host-two:worker", { op: "request", labels: ["pr-test"] })), [
    403,
    "label_not_granted",
  ]);
});

test("an approval in one channel gives no right in another, and a token of one channel opens no other", async (t) => {
  const { mf, secret } = await startTokenBroker();
  t.after(() => mf.dispose());
  const other = BASE.replace("Camcraft", "Other");
  const tokens = {};
  for (const base of [BASE, other])
    tokens[base] = {
      host: (await issueToken(mf, secret, "host-one", "worker", {}, { base })).token,
      admin: (await issueToken(mf, secret, "boss", "admin", {}, { base })).token,
    };
  const as = (base, who, op) => call(mf, null, op, { base, token: tokens[base][who] });
  const key = hex(32);
  for (const base of [BASE, other]) {
    await as(base, "admin", { op: "config", set: { creator: "runner-maker", labels: ["pr-test"] } });
    await as(base, "host", { op: "enrol", public_key: key });
  }
  const approve = { op: "approve", host: "host-one", fingerprint: printOf(key), labels: ["pr-test"] };
  assert.equal((await as(BASE, "admin", approve)).status, 200);
  assert.equal((await as(BASE, "host", { op: "request", labels: ["pr-test"] })).status, 201);
  assert.deepEqual(result(await as(other, "host", { op: "request", labels: ["pr-test"] })), [403, "host_not_approved"]);
  const crossed = await call(mf, null, { op: "list" }, { base: other, token: tokens[BASE].host });
  assert.deepEqual(result(crossed), [401, "unauthorized"]);
  const lines = await (
    await mf.dispatchFetch(`${other}/audit`, { headers: { Authorization: `Bearer ${tokens[other].admin}` } })
  ).json();
  assert.ok(!lines.entries.some((entry) => entry.what === "runner_approve"), "the audit is of one channel");
  // The admin secret sets up a channel and reads the list, but it is no host and no creating agent.
  assert.equal((await call(mf, null, { op: "list" }, { token: secret })).status, 200);
  assert.equal((await call(mf, null, { op: "config", set: { wide_permission: true } }, { token: secret, base: other })).status, 200);
  for (const op of [{ op: "work" }, { op: "request", labels: ["pr-test"] }, { op: "enrol", public_key: key }])
    assert.deepEqual(result(await call(mf, null, op, { token: secret })), [403, "forbidden"], op.op);
  // The kill switch takes each approval (section 7.6): a new token of the same agent is not enough.
  await revoke(mf, secret, { all: true, reason: "test" });
  const fresh = (await issueToken(mf, secret, "host-one", "worker")).token;
  const after = await call(mf, null, { op: "request", labels: ["pr-test"] }, { token: fresh });
  assert.deepEqual(result(after), [403, "host_not_approved"]);
  const list = (await call(mf, null, { op: "list" }, { token: secret })).body;
  assert.deepEqual([list.hosts[0].state, list.runners[0].outcome], ["revoked", "revoked"]);
});

test("revoke ends the runners of the host; a host can end its own approval; a removed approval can be asked again", async (t) => {
  const mf = await broker(t);
  await turnOn(mf);
  await approvedHost(mf);
  await call(mf, HOST, { op: "request", labels: ["pr-test"] });
  for (const who of [HOST, "x:coordinator"])
    assert.deepEqual(result(await call(mf, who, { op: "revoke", host: "host-one", reason: "x" })), [403, "forbidden"]);
  assert.equal((await call(mf, ADMIN, { op: "revoke", host: "host-one", reason: "the disk is bad" })).status, 200);
  assert.deepEqual(result(await call(mf, ADMIN, { op: "revoke", host: "host-one", reason: "again" })), [404, "not_found"]);
  assert.deepEqual(result(await call(mf, HOST, { op: "request", labels: ["pr-test"] })), [403, "host_not_approved"]);
  const { runners } = (await call(mf, ADMIN, { op: "list" })).body;
  assert.deepEqual([runners[0].state, runners[0].outcome], ["ended", "revoked"]);
  const line = (await audit(mf)).find((entry) => entry.what === "runner_revoke");
  assert.match(line.target, /^host host-one key [0-9a-f]{16}: 1 runners ended$/);
  assert.equal(line.why, "the disk is bad");
  await approvedHost(mf);
  assert.equal((await call(mf, HOST, { op: "unenrol" })).status, 200);
  assert.deepEqual(result(await call(mf, HOST, { op: "unenrol" })), [404, "not_found"]);
});

test("turned off: each runner ends, and the last creating agent can still clean up GitHub", async (t) => {
  const mf = await broker(t);
  await turnOn(mf);
  await approvedHost(mf);
  const runner = await stored(mf);
  // The creating agent finds its runners in one place only, so that place stays while there is one.
  assert.deepEqual(result(await config(mf, { runner_group_id: 9 })), [409, "runner_state"]);
  assert.equal((await config(mf, { creator: null })).status, 200);
  assert.deepEqual(result(await call(mf, HOST, { op: "pickup", id: runner.id })), [404, "not_found"]);
  assert.equal((await call(mf, HOST, { op: "status", id: runner.id })).body.state, "ended");
  const work = (await call(mf, CREATOR, { op: "work" })).body;
  assert.deepEqual([work.ended.length, work.requests, work.settings.creator], [1, [], null]);
  const settled = { op: "settle", id: runner.id, outcome: "finished", clean: true, code: "deleted" };
  for (const who of [ADMIN, "runner-maker:worker"])
    assert.deepEqual(result(await call(mf, who, settled)), [403, "forbidden"]);
  const put = { op: "put", id: runner.id, runner_id: 1, secret: runner.secret };
  assert.deepEqual(result(await call(mf, CREATOR, put)), [403, "forbidden"]);
  assert.equal((await call(mf, CREATOR, settled)).status, 200);
  assert.equal((await config(mf, { runner_group_id: 9 })).status, 200);
});

test("a request that the creating agent never saw does not hold the settings or a limit", async (t) => {
  const mf = await broker(t);
  await turnOn(mf, { max_per_host: 1 });
  await approvedHost(mf);
  const ask = () => call(mf, HOST, { op: "request", labels: ["pr-test"] });
  const remove = async (asked) => assert.equal((await call(mf, HOST, { op: "remove", name: asked.body.name })).status, 200);
  await remove(await ask());
  assert.equal((await config(mf, { runner_group_id: 9 })).status, 200, "GitHub cannot have the runner");
  const second = await ask();
  assert.equal(second.status, 201);
  // After "work" the creating agent can have made the runner.
  await call(mf, CREATOR, { op: "work" });
  await remove(second);
  assert.deepEqual(result(await config(mf, { runner_group_id: 10 })), [409, "runner_state"]);
  assert.deepEqual(result(await ask()), [429, "runner_limit"]);
});

test("each way to end a stored secret has its audit line", async (t) => {
  for (const end of [
    (mf) => config(mf, { creator: null }),
    (mf) => call(mf, ADMIN, { op: "revoke", host: "host-one", reason: "x" }),
    (mf) => call(mf, HOST, { op: "enrol", public_key: hex(32) }),
  ]) {
    const mf = await broker(t);
    await turnOn(mf);
    await approvedHost(mf);
    const runner = await stored(mf);
    assert.ok((await end(mf)).status < 300);
    const lines = (await audit(mf)).filter((entry) => entry.what === "runner_secret_cancel");
    assert.deepEqual(lines.map((line) => line.why), [runner.name]);
  }
});

test("a host publishes at most 10 new keys in one hour", async (t) => {
  const mf = await broker(t);
  const enrol = () => call(mf, HOST, { op: "enrol", public_key: hex(32) });
  for (let i = 0; i < 10; i++) assert.equal((await enrol()).status, 201);
  assert.deepEqual(result(await enrol()), [429, "runner_rate"]);
});

test("deep JSON and a list for op are refused", async (t) => {
  const mf = await broker(t);
  const deep = "[".repeat(20_000) + "]".repeat(20_000);
  for (const bad of [deep, `{"op":"list","x":${deep}}`, `{"op":${deep}}`])
    assert.equal((await call(mf, HOST, bad)).status, 400);
});

test("at most 16 hosts wait for an approval", async (t) => {
  const mf = await broker(t);
  for (let i = 0; i < 16; i++)
    assert.equal((await call(mf, `wait-${i}:worker`, { op: "enrol", public_key: hex(32) })).status, 201);
  assert.deepEqual(result(await call(mf, "wait-16:worker", { op: "enrol", public_key: hex(32) })), [409, "host_limit"]);
  assert.equal((await call(mf, "wait-3:worker", { op: "enrol", public_key: hex(32) })).status, 201, "a known host");
});
