// Local tests of the lease routes in workerd through Miniflare: the race for one lease, release, the review lock, the overlap warning and the lease messages. The expiry by the alarm is in lease_expiry.test.mjs. No Cloudflare account is used.

import { test, before, after } from "node:test";
import assert from "node:assert/strict";
import { readFile } from "node:fs/promises";
import {
  heartbeat,
  lease,
  listLeases,
  openStream,
  release,
  replay,
  send,
  startBroker,
  take,
} from "./support/broker.mjs";
import { checkLease } from "./support/leases.mjs";
import { waitFor } from "./support/wait.mjs";

const schema = JSON.parse(await readFile(new URL("../../schema/message.schema.json", import.meta.url), "utf8"));

let mf;
before(async () => {
  mf = await startBroker();
});
after(async () => {
  await mf?.dispose();
});

let channels = 0;
const channel = () => `http://localhost/v1/channels/NeoTech/lease-${++channels}`;
const work = (n, modules) => ({ key: `issue:${n}`, kind: "work", ...(modules ? { modules } : {}) });
test("two agents race for one lease and exactly one wins, in each of 40 rounds", async () => {
  const base = channel();
  const agents = ["m5-worker-1", "m5-worker-2"];
  const wins = { "m5-worker-1": 0, "m5-worker-2": 0 };
  for (let round = 1; round <= 40; round++) {
    const order = round % 2 === 0 ? agents : [...agents].reverse();
    const answers = await Promise.all(order.map((agent) => take(mf, agent, work(round), { base })));
    const statuses = answers.map((answer) => answer.status).sort();
    assert.deepEqual(statuses, [201, 409], `round ${round}`);
    const won = answers.find((answer) => answer.status === 201).body;
    const lost = answers.find((answer) => answer.status === 409).body;
    assert.equal(lost.error.code, "lease_held");
    assert.equal(lost.lease.holder, won.holder, "the refusal names the holder");
    assert.equal(lost.lease.lease_id, won.lease_id);
    assert.equal(lost.lease.expires_at, won.expires_at);
    wins[won.holder]++;
  }
  const live = await listLeases(mf, "m5-worker-1", { base });
  assert.equal(live.body.leases.length, 40, "one lease for each key");
  assert.equal(new Set(live.body.leases.map((item) => item.key)).size, 40);
  assert.equal(wins["m5-worker-1"] + wins["m5-worker-2"], 40);
  // Each won take is one `lease` message. A refused take writes nothing.
  const log = await replay(mf, "?limit=500", { base });
  assert.equal(log.body.messages.length, 40);
  assert.ok(log.body.messages.every((m) => m.kind === "lease" && m.lease.op === "take" && m.from === m.lease.holder));
});

test("ten agents race for one lease: one holder, nine refusals, one message", async () => {
  const base = channel();
  const agents = Array.from({ length: 10 }, (_, i) => `racer-${i}`);
  const answers = await Promise.all(agents.map((agent) => take(mf, agent, work(7), { base })));
  assert.equal(answers.filter((answer) => answer.status === 201).length, 1);
  assert.equal(answers.filter((answer) => answer.status === 409).length, 9);
  const holder = answers.find((answer) => answer.status === 201).body.holder;
  assert.ok(answers.filter((a) => a.status === 409).every((a) => a.body.lease.holder === holder));
  assert.equal((await replay(mf, "", { base })).body.last_seq, 1);
});

test("take, renew, list and release, with one lease message for each change", async () => {
  const base = channel();
  const reader = await openStream(mf, { base, subscribe: 0, agent: "m5-coordinator" });
  const taken = await take(mf, "m5-worker-1", work(7, ["crates/post", "docs"]), { base });
  assert.equal(taken.status, 201);
  checkLease(taken.body, "take answer");
  assert.deepEqual(
    { ...taken.body, lease_id: "", expires_at: "", taken_at: "" },
    {
      op: "take",
      key: "issue:7",
      kind: "work",
      holder: "m5-worker-1",
      lease_id: "",
      modules: ["crates/post", "docs"],
      expires_at: "",
      taken_at: "",
      hard_limit: null,
      overlap: [],
    },
  );
  const left = Date.parse(taken.body.expires_at) - Date.now();
  assert.ok(
    left > 14 * 60 * 1000 && left <= 15 * 60 * 1000 + 2000,
    `the lease lives 15 minutes by the broker clock (${left} ms)`,
  );

  const again = await take(mf, "m5-worker-1", work(7), { base });
  assert.equal(again.status, 200, "the holder renews with a second take");
  assert.equal(again.body.lease_id, taken.body.lease_id);
  assert.ok(Date.parse(again.body.expires_at) >= Date.parse(taken.body.expires_at));
  const differs = await take(mf, "m5-worker-1", work(7, ["crates/sim"]), { base });
  assert.equal(differs.status, 409);
  assert.equal(differs.body.error.code, "lease_differs");

  const list = await listLeases(mf, "m5-scout-3", { base });
  assert.equal(list.status, 200);
  assert.deepEqual(
    list.body.leases.map((item) => [item.key, item.holder]),
    [["issue:7", "m5-worker-1"]],
  );
  assert.ok(!Number.isNaN(Date.parse(list.body.now)));

  const stranger = await release(mf, "m5-worker-2", "issue:7", { base });
  assert.equal(stranger.status, 403);
  assert.equal(stranger.body.error.code, "not_holder");
  assert.equal((await release(mf, "m5-worker-1", "issue:8", { base })).body.error.code, "not_found");
  const released = await release(mf, "m5-worker-1", "issue:7", { base });
  assert.equal(released.status, 200);
  assert.equal(released.body.op, "release");
  assert.equal(released.body.lease_id, taken.body.lease_id);
  assert.equal((await release(mf, "m5-worker-1", "issue:7", { base })).status, 404);
  assert.deepEqual((await listLeases(mf, "m5-worker-1", { base })).body.leases, []);
  assert.equal((await take(mf, "m5-worker-2", work(7), { base })).status, 201, "the key is free after the release");

  // The log and the stream have the same lease messages: take, release, take. A renew and a refusal write nothing.
  await reader.until(() => reader.messages().length >= 3, "three lease messages");
  const log = (await replay(mf, "", { base })).body.messages;
  assert.deepEqual(reader.messages(), log);
  assert.deepEqual(
    log.map((m) => [m.seq, m.kind, m.lease.op, m.from, m.to]),
    [
      [1, "lease", "take", "m5-worker-1", "all"],
      [2, "lease", "release", "m5-worker-1", "all"],
      [3, "lease", "take", "m5-worker-2", "all"],
    ],
  );
  for (const message of log) {
    checkLease(message.lease, `message ${message.seq}`);
    assert.deepEqual(Object.keys(message), ["v", "seq", "ts", "channel", "from", "to", "kind", "body", "kind_v", "lease"]);
    assert.equal(message.channel, base.slice(base.indexOf("NeoTech")));
  }
  assert.equal(log[0].body, "m5-worker-1 took issue:7 (work)");
  reader.close();
});

test("a heartbeat renews only the leases of its caller, and writes nothing into the log", async () => {
  const base = channel();
  const mine = await take(mf, "m5-worker-1", work(1), { base });
  const theirs = await take(mf, "m5-worker-2", work(2), { base });
  // Issue #219: wait until the broker clock is past both takes (an awaited condition, not a fixed sleep),
  // so that a renewal of either lease must move its expiry, also when the two takes have different times.
  const both = Math.max(Date.parse(mine.body.taken_at), Date.parse(theirs.body.taken_at));
  const beat = await waitFor(async () => {
    const answer = await heartbeat(mf, "m5-worker-1", { base });
    assert.equal(answer.status, 200);
    return Date.parse(answer.body.now) > both ? answer : null;
  }, "the broker clock moves past both takes");
  assert.deepEqual(
    beat.body.leases.map((item) => item.key),
    ["issue:1"],
  );
  // The renewal counts from the broker clock of the heartbeat, not from the take.
  assert.equal(Date.parse(beat.body.leases[0].expires_at), Date.parse(beat.body.now) + 15 * 60_000);
  assert.ok(Date.parse(beat.body.leases[0].expires_at) > Date.parse(mine.body.expires_at));
  const list = (await listLeases(mf, "m5-worker-1", { base })).body.leases;
  assert.equal(
    list.find((item) => item.key === "issue:2").expires_at,
    theirs.body.expires_at,
    "the other lease did not move",
  );
  assert.deepEqual((await heartbeat(mf, "m5-scout-3", { base })).body.leases, [], "an agent with no lease");
  // The same on the WebSocket.
  const reader = await openStream(mf, { base, subscribe: 2, agent: "m5-worker-2" });
  reader.ws.send(JSON.stringify({ op: "heartbeat" }));
  await reader.until((frames) => frames.some((frame) => frame.op === "heartbeat"), "the heartbeat answer");
  const frame = reader.frames.find((item) => item.op === "heartbeat");
  assert.deepEqual(
    frame.leases.map((item) => [item.key, item.holder]),
    [["issue:2", "m5-worker-2"]],
  );
  // The stream heartbeat comes after `beat`, so its broker clock is past the take of issue:2 too.
  assert.ok(Date.parse(frame.now) >= Date.parse(beat.body.now), JSON.stringify(frame));
  assert.equal(Date.parse(frame.leases[0].expires_at), Date.parse(frame.now) + 15 * 60_000);
  assert.ok(Date.parse(frame.leases[0].expires_at) > Date.parse(theirs.body.expires_at));
  assert.equal((await replay(mf, "", { base })).body.last_seq, 2, "only the two take messages");
  reader.close();
});

test("the review lock: one review at a time, with the pull request number", async () => {
  const base = channel();
  const lock = { key: "review", kind: "review", pr: 4410 };
  const first = await take(mf, "review-1", lock, { base });
  assert.equal(first.status, 201);
  assert.equal(first.body.pr, 4410);
  checkLease(first.body, "review lock");
  const second = await take(mf, "review-2", { ...lock, pr: 4411 }, { base });
  assert.equal(second.status, 409);
  assert.equal(second.body.error.code, "lease_held");
  assert.equal(second.body.lease.pr, 4410, "the refusal shows the PR under review");
  assert.equal((await take(mf, "review-1", { ...lock, pr: 4411 }, { base })).body.error.code, "lease_differs");
  assert.equal((await take(mf, "review-1", lock, { base })).status, 200);
  assert.equal(
    (await take(mf, "review-2", { key: "review", kind: "review" }, { base })).status,
    400,
    "pr is necessary",
  );
  assert.equal((await release(mf, "review-1", "review", { base })).status, 200);
  const next = await take(mf, "review-2", { ...lock, pr: 4411 }, { base });
  assert.equal(next.status, 201);
  const log = (await replay(mf, "", { base })).body.messages;
  assert.deepEqual(
    log.map((m) => [m.lease.op, m.lease.holder, m.lease.pr]),
    [
      ["take", "review-1", 4410],
      ["release", "review-1", 4410],
      ["take", "review-2", 4411],
    ],
  );
  assert.equal(log[0].body, "review-1 took review for pull request 4410");
  // A different channel has its own review lock.
  assert.equal((await take(mf, "review-1", lock, { base: channel() })).status, 201);
});

test("a file lease serialises a hot file, and the key is URL-encoded in the release path", async () => {
  const base = channel();
  const key = "file:.claude/PROCESS_VERSION";
  assert.equal((await take(mf, "m5-worker-1", { key, kind: "file" }, { base })).status, 201);
  assert.equal((await take(mf, "m5-worker-2", { key, kind: "file" }, { base })).status, 409);
  assert.equal(
    (await lease(mf, "DELETE", { agent: "m5-worker-1", path: `${base}/leases/${key}` })).status,
    400,
    "a raw / in the key",
  );
  assert.equal((await release(mf, "m5-worker-1", key, { base })).status, 200);
  assert.equal((await take(mf, "m5-worker-2", { key, kind: "file" }, { base })).status, 201);
});

test("module overlap gives a warning line to the two agents and is not a refusal", async () => {
  const base = channel();
  await take(mf, "m5-worker-1", work(1, ["crates/post"]), { base });
  await take(mf, "m5-worker-3", work(3, ["crates/sim"]), { base });
  const taken = await take(mf, "m5-worker-2", work(2, ["crates/post/src/engine.rs", "crates/simulator"]), { base });
  assert.equal(taken.status, 201, "the take succeeds");
  assert.deepEqual(taken.body.overlap, ["issue:1"]);
  const log = (await replay(mf, "?after=2", { base })).body.messages;
  assert.deepEqual(
    log.map((m) => [m.kind, m.from, m.to, m.event ?? m.lease.op]),
    [
      ["lease", "m5-worker-2", "all", "take"],
      ["event", "broker", "m5-worker-2", "lease_overlap"],
      ["event", "broker", "m5-worker-1", "lease_overlap"],
    ],
  );
  assert.deepEqual(log[0].lease.overlap, ["issue:1"]);
  assert.equal(log[1].body, "warning: the modules of your lease issue:2 overlap issue:1 (m5-worker-1)");
  assert.equal(log[2].body, "warning: m5-worker-2 took issue:2 with modules that overlap your lease issue:1");
  assert.match(log[1].event, new RegExp(schema.properties.event.pattern));
  assert.deepEqual(
    (await listLeases(mf, "m5-worker-1", { base })).body.leases.map((item) => item.key),
    ["issue:1", "issue:2", "issue:3"],
  );
});

test("the test times need the local test mode: a broker without it keeps 15 minutes", async () => {
  const closed = await startBroker({ devAuth: false, bindings: { COOR_TEST_LEASE_TTL_MS: "1" } });
  try {
    assert.equal(
      (await take(closed, "m5-worker-1", work(1))).status,
      401,
      "no token is accepted (NeoTech/agent-swarm#6)",
    );
  } finally {
    await closed.dispose();
  }
});

test("leases survive a broker restart", async () => {
  const { mkdtemp, rm } = await import("node:fs/promises");
  const { tmpdir } = await import("node:os");
  const dir = await mkdtemp(`${tmpdir()}/coor-lease-`);
  try {
    let broker = await startBroker({ persist: dir });
    const taken = await take(broker, "m5-worker-1", work(7));
    assert.equal(taken.status, 201);
    await broker.dispose();
    broker = await startBroker({ persist: dir });
    try {
      const held = await take(broker, "m5-worker-2", work(7));
      assert.equal(held.status, 409);
      assert.equal(held.body.lease.lease_id, taken.body.lease_id);
      assert.equal((await take(broker, "m5-worker-1", work(7))).status, 200);
    } finally {
      await broker.dispose();
    }
  } finally {
    await rm(dir, { recursive: true, force: true });
  }
});

test("file:pr/<N> conflicts with issue:<N> and any lease with pr <N> of another holder in both directions (#556)", async () => {
  const base = channel();
  // Direction 1: issue:<N> of another holder blocks file:pr/<N>.
  assert.equal((await take(mf, "agent-a", work(42), { base })).status, 201);
  const blockedPr = await take(mf, "agent-b", { key: "file:pr/42", kind: "file", pr: 42 }, { base });
  assert.equal(blockedPr.status, 409);
  assert.equal(blockedPr.body.error.code, "lease_held");
  assert.equal(blockedPr.body.lease.key, "issue:42");
  assert.equal(blockedPr.body.lease.holder, "agent-a");
  assert.equal((await take(mf, "agent-b", { key: "file:pr/42", kind: "file" }, { base })).status, 409);
  // Same holder can take both.
  assert.equal((await take(mf, "agent-a", { key: "file:pr/42", kind: "file", pr: 42 }, { base })).status, 201);
  assert.equal((await release(mf, "agent-a", "issue:42", { base })).status, 200);
  // Direction 2: file:pr/<N> of another holder blocks issue:<N>.
  const blockedIssue = await take(mf, "agent-b", work(42), { base });
  assert.equal(blockedIssue.status, 409);
  assert.equal(blockedIssue.body.error.code, "lease_held");
  assert.equal(blockedIssue.body.lease.key, "file:pr/42");
  assert.equal(blockedIssue.body.lease.holder, "agent-a");
  assert.equal((await release(mf, "agent-a", "file:pr/42", { base })).status, 200);
  assert.equal((await take(mf, "agent-b", work(42), { base })).status, 201);
  // Direction 1b: any lease with pr: <N> of another holder blocks file:pr/<N>, and the reverse on take and renew.
  assert.equal((await take(mf, "agent-b", { key: "issue:7", kind: "work", pr: 99 }, { base })).status, 201);
  const blockedByPrLink = await take(mf, "agent-a", { key: "file:pr/99", kind: "file" }, { base });
  assert.equal(blockedByPrLink.status, 409);
  assert.equal(blockedByPrLink.body.error.code, "lease_held");
  assert.equal(blockedByPrLink.body.lease.key, "issue:7");
  assert.equal(blockedByPrLink.body.lease.holder, "agent-b");
  assert.equal((await release(mf, "agent-b", "issue:7", { base })).status, 200);
  // Reverse: A takes file:pr/99, then B tries to take issue:7 with pr: 99, or renew issue:7 with pr: 99.
  assert.equal((await take(mf, "agent-a", { key: "file:pr/99", kind: "file", pr: 99 }, { base })).status, 201);
  const blockedReverseTake = await take(mf, "agent-b", { key: "issue:7", kind: "work", pr: 99 }, { base });
  assert.equal(blockedReverseTake.status, 409);
  assert.equal(blockedReverseTake.body.error.code, "lease_held");
  assert.equal(blockedReverseTake.body.lease.key, "file:pr/99");
  assert.equal((await take(mf, "agent-b", { key: "issue:7", kind: "work" }, { base })).status, 201);
  const blockedReverseRenew = await take(mf, "agent-b", { key: "issue:7", kind: "work", pr: 99 }, { base });
  assert.equal(blockedReverseRenew.status, 409);
  assert.equal(blockedReverseRenew.body.error.code, "lease_held");
  assert.equal(blockedReverseRenew.body.lease.key, "file:pr/99");
  const issue7 = (await listLeases(mf, "agent-b", { base })).body.leases.find((item) => item.key === "issue:7");
  assert.equal(issue7.pr, undefined);

  // Concurrent race between issue:<N> and file:pr/<N>: at most one succeeds.
  for (let round = 1; round <= 10; round++) {
    const raceBase = channel();
    const n = 500 + round;
    const answers = await Promise.all([
      take(mf, "agent-a", work(n), { base: raceBase }),
      take(mf, "agent-b", { key: "file:pr/" + n, kind: "file", pr: n }, { base: raceBase }),
    ]);
    assert.deepEqual(answers.map((a) => a.status).sort(), [201, 409], `round ${round}`);
    assert.equal(answers.find((a) => a.status === 409).body.error.code, "lease_held");
    assert.equal((await listLeases(mf, "agent-a", { base: raceBase })).body.leases.length, 1);
    assert.equal((await replay(mf, "", { base: raceBase })).body.messages.length, 1);
  }
  // Concurrent race between issue:<M> { pr: <N> } and file:pr/<N>: at most one succeeds.
  for (let round = 1; round <= 5; round++) {
    const raceBase = channel();
    const n = 600 + round;
    const answers = await Promise.all([
      take(mf, "agent-a", { key: `issue:${n + 100}`, kind: "work", pr: n }, { base: raceBase }),
      take(mf, "agent-b", { key: `file:pr/${n}`, kind: "file", pr: n }, { base: raceBase }),
    ]);
    assert.deepEqual(answers.map((a) => a.status).sort(), [201, 409], `pr-link race ${round}`);
    assert.equal(answers.find((a) => a.status === 409).body.error.code, "lease_held");
  }
});
