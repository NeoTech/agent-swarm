// Unit and property tests of the dispatcher (worker/src/next_rules.ts and LeaseTable.next) on node:sqlite with a test clock: the pick order of the request, skip of leased issues, lane limits, the retry key. No Cloudflare account is used.

import { test } from "node:test";
import assert from "node:assert/strict";
import { LeaseTable } from "../dist/lease_table.js";
import { parseNextBody } from "../dist/next_rules.js";
import { LEASE_TTL_MS, MAX_CANDIDATES, REVIEW_LIMIT_MS } from "../dist/protocol.js";
import { prng, storage } from "./support/sqlite.mjs";

const MIN = 60 * 1000;
const T0 = Date.UTC(2026, 10, 29, 10, 0, 0);

function table() {
  let n = 0;
  return new LeaseTable(
    storage(),
    { ttlMs: LEASE_TTL_MS, reviewLimitMs: REVIEW_LIMIT_MS },
    () => `lease-id-${String(++n).padStart(4, "0")}`,
  );
}
const c = (issue, lane = "bug") => ({ issue, lane });
let nonces = 0;
const ask = (holder, candidates, extra = {}) => ({
  holder,
  candidates,
  limits: {},
  used: {},
  nonce: `nonce-${String(++nonces).padStart(6, "0")}`,
  ...extra,
});

test("the first candidate of the list is given, then the next one, in the order of the request", () => {
  const leases = table();
  const list = [c(30), c(10), c(20)];
  const order = [];
  for (const agent of ["agent-a", "agent-b", "agent-c"]) {
    const outcome = leases.next(ask(agent, list), T0);
    assert.equal(outcome.status, "taken");
    assert.equal(outcome.lease.holder, agent);
    assert.equal(outcome.lease.kind, "work");
    assert.equal(outcome.lease.expires_ms, T0 + 15 * MIN);
    order.push(outcome.lease.key);
  }
  assert.deepEqual(order, ["issue:30", "issue:10", "issue:20"]);
  const none = leases.next(ask("agent-d", list), T0);
  assert.deepEqual([none.status, none.leased, none.laneFull], ["none", [30, 10, 20], []]);
});

test("a leased issue is skipped, also a lease of the caller and a lease that `take` made", () => {
  const leases = table();
  assert.equal(
    leases.take({ key: "issue:1", kind: "work", holder: "agent-a", modules: [], pr: null }, T0).status,
    "taken",
  );
  assert.equal(
    leases.take({ key: "issue:2", kind: "research", holder: "agent-b", modules: [], pr: null }, T0).status,
    "taken",
  );
  const got = leases.next(ask("agent-b", [c(1), c(2), c(3)]), T0);
  assert.equal(got.lease.key, "issue:3");
  // After the expiry the issue is free again.
  const later = leases.next(ask("agent-c", [c(1), c(2), c(3)]), T0 + 16 * MIN);
  assert.equal(later.lease.key, "issue:1");
  assert.equal(later.expired.length, 3);
});

test("a lane limit holds: the lane leases and the `used` count fill the slots", () => {
  const leases = table();
  const list = [c(1, "bug"), c(2, "bug"), c(3, "bug"), c(4, "enhancement"), c(5, "enhancement")];
  const limits = { bug: 2, enhancement: 1 };
  const keys = [];
  for (let i = 0; i < 3; i++) keys.push(leases.next(ask(`agent-${i}`, list, { limits }), T0).lease.key);
  assert.deepEqual(keys, ["issue:1", "issue:2", "issue:4"], "the third caller gets the first lane with a free slot");
  const none = leases.next(ask("agent-9", list, { limits }), T0);
  assert.deepEqual([none.status, none.leased, none.laneFull], ["none", [1, 2, 4], [3, 5]]);
  // A slot that the caller counted on GitHub fills the lane with no lease.
  const other = table();
  const full = other.next(ask("agent-a", list, { limits, used: { bug: 2 } }), T0);
  assert.equal(full.lease.key, "issue:4");
  // A lease without a lane (a plain take) is not a lane lease: the caller counts it in `used`.
  const plain = table();
  plain.take({ key: "issue:7", kind: "work", holder: "agent-a", modules: [], pr: null }, T0);
  assert.equal(plain.next(ask("agent-b", [c(1), c(2)], { limits: { bug: 1 } }), T0).lease.key, "issue:1");
  // No limit for a lane means no limit.
  const free = table();
  for (let i = 1; i <= 4; i++)
    assert.equal(free.next(ask(`agent-${i}`, list, { limits: { enhancement: 1 } }), T0).status, "taken");
});

test("a release frees the lane slot", () => {
  const leases = table();
  const limits = { bug: 1 };
  assert.equal(leases.next(ask("agent-a", [c(1), c(2)], { limits }), T0).lease.key, "issue:1");
  assert.equal(leases.next(ask("agent-b", [c(1), c(2)], { limits }), T0).status, "none");
  assert.equal(leases.release("issue:1", "agent-a", T0).status, "released");
  assert.equal(leases.next(ask("agent-b", [c(1), c(2)], { limits }), T0).lease.key, "issue:1");
});

test("the same retry key gives the same lease and no second issue", () => {
  const leases = table();
  const request = ask("agent-a", [c(1), c(2)]);
  const first = leases.next(request, T0);
  const again = leases.next(request, T0 + MIN);
  assert.deepEqual([first.status, again.status], ["taken", "repeat"]);
  assert.equal(again.lease.lease_id, first.lease.lease_id);
  assert.equal(leases.list(T0 + MIN).leases.length, 1);
  // An empty list asks only for the lease of the retry key.
  const empty = parseNextBody(JSON.stringify({ candidates: [], nonce: request.nonce }));
  assert.ok(empty.ok);
  const found = leases.next({ ...empty.value, holder: "agent-a" }, T0 + MIN);
  assert.deepEqual([found.status, found.lease.key], ["repeat", "issue:1"]);
  assert.equal(leases.next({ ...empty.value, holder: "agent-z" }, T0 + MIN).status, "none");
  // The key of a different agent is not a repeat.
  const other = leases.next({ ...request, holder: "agent-b" }, T0 + MIN);
  assert.deepEqual([other.status, other.lease.key], ["taken", "issue:2"]);
  // After the expiry the retry key is free: the caller gets a new lease.
  const late = leases.next(request, T0 + 40 * MIN);
  assert.deepEqual([late.status, late.lease.key], ["taken", "issue:1"]);
  assert.notEqual(late.lease.lease_id, first.lease.lease_id);
});

test("property: random callers never get one issue two times and a lane never passes its limit", () => {
  for (let seed = 1; seed <= 30; seed++) {
    const random = prng(seed);
    const leases = table();
    const limits = { bug: 1 + Math.floor(random() * 3), enhancement: 1 + Math.floor(random() * 3) };
    const pool = Array.from({ length: 12 }, (_, i) => c(i + 1, random() < 0.5 ? "bug" : "enhancement"));
    let now = T0;
    for (let step = 0; step < 120; step++) {
      now += Math.floor(random() * 4 * MIN);
      const agent = `agent-${Math.floor(random() * 5)}`;
      const roll = random();
      if (roll < 0.6) {
        const shuffled = [...pool].sort(() => random() - 0.5).slice(0, 1 + Math.floor(random() * 12));
        const outcome = leases.next(ask(agent, shuffled, { limits }), now);
        if (outcome.status === "taken") {
          assert.equal(
            outcome.lease.key,
            `issue:${shuffled.find((item) => `issue:${item.issue}` === outcome.lease.key).issue}`,
          );
        }
      } else if (roll < 0.8) {
        leases.heartbeat(agent, now);
      } else {
        leases.release(`issue:${1 + Math.floor(random() * 12)}`, agent, now);
      }
      const live = leases.list(now).leases;
      assert.equal(new Set(live.map((lease) => lease.key)).size, live.length, `seed ${seed}: one lease for each key`);
      for (const lane of ["bug", "enhancement"]) {
        const count = live.filter((lease) => lease.lane === lane).length;
        assert.ok(count <= limits[lane], `seed ${seed}, step ${step}: lane ${lane} has ${count} of ${limits[lane]}`);
      }
    }
  }
});

test("the request rules: good forms", () => {
  const parsed = parseNextBody(
    JSON.stringify({
      candidates: [c(7), c(9, "enhancement")],
      limits: { bug: 2 },
      used: { bug: 0 },
      nonce: "abcdefgh",
    }),
  );
  assert.ok(parsed.ok);
  assert.deepEqual(parsed.value.candidates, [c(7), c(9, "enhancement")]);
  assert.equal(parsed.value.limits.bug, 2);
  assert.equal(parsed.value.used.bug, 0);
  const small = parseNextBody(JSON.stringify({ candidates: [c(1)], nonce: "abcdefgh" }));
  assert.ok(small.ok);
  assert.deepEqual(Object.keys(small.value.limits), []);
  // A lane with the name of an object method is only a name.
  const odd = parseNextBody(JSON.stringify({ candidates: [c(1, "constructor")], nonce: "abcdefgh" }));
  assert.ok(odd.ok);
  assert.equal(odd.value.limits["constructor"], undefined);
  assert.equal(
    table().next({ holder: "agent-a", candidates: odd.value.candidates, limits: {}, used: {}, nonce: "abcdefgh" }, T0)
      .status,
    "taken",
  );
});

test("the request rules: each bad form is a clean refusal", () => {
  const good = { candidates: [c(1)], nonce: "abcdefgh" };
  const bad = [
    "",
    "[]",
    "{",
    JSON.stringify({ ...good, nonce: undefined }),
    JSON.stringify({ ...good, nonce: "short" }),
    JSON.stringify({ ...good, nonce: "has space in it" }),
    JSON.stringify({ ...good, candidates: undefined }),
    JSON.stringify({ ...good, candidates: "1" }),
    JSON.stringify({ ...good, candidates: [1] }),
    JSON.stringify({ ...good, candidates: [{ issue: 0, lane: "bug" }] }),
    JSON.stringify({ ...good, candidates: [{ issue: 1.5, lane: "bug" }] }),
    JSON.stringify({ ...good, candidates: [{ issue: "1", lane: "bug" }] }),
    JSON.stringify({ ...good, candidates: [{ issue: 99999999999, lane: "bug" }] }),
    JSON.stringify({ ...good, candidates: [{ issue: 1, lane: "Bug" }] }),
    JSON.stringify({ ...good, candidates: [{ issue: 1 }] }),
    JSON.stringify({ ...good, candidates: [{ issue: 1, lane: "bug", title: "text of the issue" }] }),
    JSON.stringify({ ...good, candidates: [c(1), c(1, "enhancement")] }),
    JSON.stringify({ ...good, limits: { bug: 0 } }),
    JSON.stringify({ ...good, limits: { bug: 1001 } }),
    JSON.stringify({ ...good, limits: { "BAD LANE": 1 } }),
    JSON.stringify({ ...good, limits: [2] }),
    JSON.stringify({ ...good, used: { bug: -1 } }),
    JSON.stringify({ ...good, used: { bug: "1" } }),
    JSON.stringify({ ...good, holder: "agent-x" }),
    JSON.stringify({ ...good, kind: "review" }),
    JSON.stringify({ ...good, expires_at: "2099-01-01T00:00:00Z" }),
    JSON.stringify({ ...good, token: "x" }),
  ];
  for (const text of bad) {
    const parsed = parseNextBody(text);
    assert.equal(parsed.ok, false, text);
    assert.equal(parsed.refusal.status, 400, text);
    assert.equal(parsed.refusal.code, "bad_request", text);
  }
  const many = parseNextBody(
    JSON.stringify({ ...good, candidates: Array.from({ length: MAX_CANDIDATES + 1 }, (_, i) => c(i + 1)) }),
  );
  assert.deepEqual([many.ok, many.refusal.status, many.refusal.code], [false, 413, "too_large"]);
  assert.ok(
    parseNextBody(JSON.stringify({ ...good, candidates: Array.from({ length: MAX_CANDIDATES }, (_, i) => c(i + 1)) }))
      .ok,
  );
});
