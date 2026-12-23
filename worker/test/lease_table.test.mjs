// Unit and property tests of the lease table (worker/src/lease_table.ts) on node:sqlite with a test clock: one holder for each key, expiry from the broker clock, renew by the holder only, the review limit.

import { test } from "node:test";
import assert from "node:assert/strict";
import { LeaseTable } from "../dist/lease_table.js";
import { pathsOverlap } from "../dist/lease_rules.js";
import { LEASE_TTL_MS, MAX_LEASES, REVIEW_LIMIT_MS } from "../dist/protocol.js";
import { prng, storage } from "./support/sqlite.mjs";

const MIN = 60 * 1000;
const T0 = Date.UTC(2026, 10, 29, 10, 0, 0);
const TIMES = { ttlMs: LEASE_TTL_MS, reviewLimitMs: REVIEW_LIMIT_MS };

function table(store = storage()) {
  let n = 0;
  return new LeaseTable(store, TIMES, () => `lease-id-${String(++n).padStart(4, "0")}`);
}
const work = (key, holder, modules = []) => ({ key, kind: "work", holder, modules, pr: null });
const review = (holder, pr) => ({ key: "review", kind: "review", holder, modules: [], pr });
const keys = (rows) => rows.map((row) => row.key);

test("the protocol times are 15 minutes and 90 minutes", () => {
  assert.equal(LEASE_TTL_MS, 15 * MIN);
  assert.equal(REVIEW_LIMIT_MS, 90 * MIN);
});

test("take, a second take by a different agent is refused, release, then the key is free", () => {
  const leases = table();
  const first = leases.take(work("issue:7", "agent-a"), T0);
  assert.equal(first.status, "taken");
  assert.equal(first.lease.expires_ms, T0 + 15 * MIN);
  const second = leases.take(work("issue:7", "agent-b"), T0 + MIN);
  assert.equal(second.status, "held");
  assert.equal(second.lease.holder, "agent-a");
  assert.deepEqual(keys(leases.list(T0 + MIN).leases), ["issue:7"]);
  assert.equal(leases.release("issue:7", "agent-b", T0 + MIN).status, "not_holder");
  // A forced release that needs a reason and has none leaves the lease. The holder can still release its own lease.
  assert.equal(leases.release("issue:7", "agent-b", T0 + MIN, "needs_reason").status, "needs_reason");
  assert.equal(leases.list(T0 + MIN).leases.length, 1);
  assert.equal(leases.release("issue:7", "agent-a", T0 + MIN, "needs_reason").status, "released");
  assert.equal(leases.take(work("issue:7", "agent-a"), T0 + MIN).status, "taken");
  assert.equal(leases.release("issue:7", "agent-b", T0 + MIN, true).status, "released");
  assert.equal(leases.take(work("issue:7", "agent-a"), T0 + MIN).status, "taken");
  assert.equal(leases.release("issue:7", "agent-a", T0 + MIN).status, "released");
  assert.equal(leases.release("issue:7", "agent-a", T0 + MIN).status, "not_found");
  const third = leases.take(work("issue:7", "agent-b"), T0 + 2 * MIN);
  assert.equal(third.status, "taken");
  assert.notEqual(third.lease.lease_id, first.lease.lease_id);
});

test("a release with an old lease id deletes nothing, for each role and also as a repeat (#566)", () => {
  for (const force of [false, "needs_reason", true]) {
    const leases = table();
    const old = leases.take(work("issue:7", "agent-a"), T0).lease.lease_id;
    assert.equal(leases.release("issue:7", "agent-a", T0, force, old).status, "released", String(force));
    assert.equal(leases.release("issue:7", "agent-a", T0, force, old).status, "not_found", "a repeat, no new lease");
    // A different agent takes the key. The late repeat of the old release does not end its lease.
    const next = leases.take(work("issue:7", "agent-b"), T0 + MIN).lease;
    for (const caller of ["agent-a", "agent-b", "admin-1"]) {
      const late = leases.release("issue:7", caller, T0 + MIN, force, old);
      assert.deepEqual([late.status, late.lease.lease_id], ["changed", next.lease_id], `${caller} ${force}`);
    }
    assert.deepEqual(
      leases.list(T0 + MIN).leases.map((row) => [row.holder, row.lease_id]),
      [["agent-b", next.lease_id]],
    );
    // The right id does not replace the holder check.
    const stranger = leases.release("issue:7", "agent-a", T0 + MIN, force, next.lease_id).status;
    assert.equal(stranger, { false: "not_holder", needs_reason: "needs_reason", true: "released" }[String(force)]);
  }
});

test("a lease expires 15 minutes after the last heartbeat, by the broker clock", () => {
  const leases = table();
  leases.take(work("issue:7", "agent-a"), T0);
  assert.equal(leases.nextExpiry(), T0 + 15 * MIN);
  assert.deepEqual(leases.expire(T0 + 15 * MIN - 1), [], "1 ms before the limit the lease is live");
  assert.deepEqual(keys(leases.heartbeat("agent-a", T0 + 10 * MIN).leases), ["issue:7"]);
  assert.deepEqual(leases.expire(T0 + 24 * MIN), [], "the heartbeat moved the limit to minute 25");
  // The heartbeat stops. No agent does a manual step: the expiry needs only the clock.
  const expired = leases.expire(T0 + 25 * MIN);
  assert.deepEqual(keys(expired), ["issue:7"]);
  assert.equal(expired[0].holder, "agent-a");
  assert.equal(leases.nextExpiry(), null);
  assert.deepEqual(leases.expire(T0 + 26 * MIN), [], "an expiry is reported one time");
});

test("a late alarm cannot give a double lease: each call deletes the expired leases first", () => {
  const leases = table();
  const old = leases.take(work("issue:7", "agent-a"), T0);
  // No alarm ran. Agent B takes the key after the limit.
  const taken = leases.take(work("issue:7", "agent-b"), T0 + 15 * MIN);
  assert.equal(taken.status, "taken");
  assert.deepEqual(keys(taken.expired), ["issue:7"]);
  assert.equal(taken.expired[0].lease_id, old.lease.lease_id);
  // The late heartbeat of agent A does not make its lease live again.
  const late = leases.heartbeat("agent-a", T0 + 16 * MIN);
  assert.deepEqual(late.leases, []);
  assert.equal(leases.release("issue:7", "agent-a", T0 + 16 * MIN).status, "not_holder");
  const live = leases.list(T0 + 16 * MIN).leases;
  assert.deepEqual(
    live.map((row) => [row.key, row.holder]),
    [["issue:7", "agent-b"]],
  );
});

test("only the holder renews: a heartbeat or a take of a different agent does not move the expiry", () => {
  const leases = table();
  leases.take(work("issue:7", "agent-a"), T0);
  leases.take(work("issue:8", "agent-b"), T0);
  assert.deepEqual(keys(leases.heartbeat("agent-b", T0 + 10 * MIN).leases), ["issue:8"]);
  assert.equal(leases.take(work("issue:7", "agent-b"), T0 + 10 * MIN).status, "held");
  const expired = leases.expire(T0 + 15 * MIN);
  assert.deepEqual(keys(expired), ["issue:7"], "the lease of agent A got no heartbeat");
  assert.deepEqual(keys(leases.list(T0 + 15 * MIN).leases), ["issue:8"]);
});

test("a second take by the holder renews with the same lease id", () => {
  const leases = table();
  const first = leases.take(work("issue:7", "agent-a", ["crates/post"]), T0);
  const again = leases.take(work("issue:7", "agent-a"), T0 + 5 * MIN);
  assert.equal(again.status, "renewed");
  assert.equal(again.lease.lease_id, first.lease.lease_id);
  assert.equal(again.lease.expires_ms, T0 + 20 * MIN);
  assert.deepEqual(again.lease.modules, ["crates/post"], "an empty module list keeps the declaration");
  assert.equal(leases.take(work("issue:7", "agent-a", ["crates/post"]), T0 + 6 * MIN).status, "renewed");
  assert.equal(leases.take(work("issue:7", "agent-a", ["crates/sim"]), T0 + 6 * MIN).status, "differs");
  assert.equal(leases.take({ ...work("issue:7", "agent-a"), kind: "research" }, T0 + 6 * MIN).status, "differs");
});

test("the review lock: one holder, one pull request, and a hard limit of 90 minutes with heartbeats", () => {
  const leases = table();
  const lock = leases.take(review("reviewer-1", 4410), T0);
  assert.equal(lock.status, "taken");
  assert.equal(lock.lease.pr, 4410);
  assert.equal(lock.lease.hard_ms, T0 + 90 * MIN);
  assert.equal(leases.take(review("reviewer-2", 4411), T0 + MIN).status, "held", "never two reviews at one time");
  assert.equal(
    leases.take(review("reviewer-1", 4411), T0 + MIN).status,
    "differs",
    "a different PR needs a release first",
  );
  assert.equal(leases.take(review("reviewer-1", 4410), T0 + MIN).status, "renewed");
  let now = T0;
  for (let minute = 5; minute < 90; minute += 5) {
    now = T0 + minute * MIN;
    const beat = leases.heartbeat("reviewer-1", now);
    assert.deepEqual(keys(beat.leases), ["review"], `live at minute ${minute}`);
    assert.ok(beat.leases[0].expires_ms <= T0 + 90 * MIN);
  }
  assert.equal(leases.nextExpiry(), T0 + 90 * MIN);
  assert.deepEqual(keys(leases.heartbeat("reviewer-1", T0 + 90 * MIN).expired), ["review"]);
  assert.equal(leases.take(review("reviewer-2", 4411), T0 + 90 * MIN).status, "taken");
});

test("the review lock without a heartbeat expires after 15 minutes", () => {
  const leases = table();
  leases.take(review("reviewer-1", 4410), T0);
  assert.deepEqual(keys(leases.expire(T0 + 15 * MIN)), ["review"]);
});

test("module overlap is a warning between issue leases of different agents, not a refusal", () => {
  const leases = table();
  leases.take(work("issue:1", "agent-a", ["crates/post", "docs"]), T0);
  leases.take(work("issue:2", "agent-a", ["crates/sim"]), T0);
  leases.take({ key: "file:CHANGELOG.md", kind: "file", holder: "agent-c", modules: [], pr: null }, T0);
  const taken = leases.take(work("issue:3", "agent-b", ["crates/post/src/engine.rs", "crates/simulator"]), T0);
  assert.equal(taken.status, "taken");
  assert.deepEqual(keys(taken.overlap), ["issue:1"], "crates/simulator does not overlap crates/sim");
  assert.deepEqual(
    leases.take(work("issue:4", "agent-a", ["crates"]), T0).overlap.map((row) => row.key),
    ["issue:3"],
    "no warning for the caller's own leases",
  );
  assert.deepEqual(leases.take(work("issue:5", "agent-d"), T0).overlap, [], "no modules, no warning");
});

test("a broker clock that goes back never makes a lease shorter and never gives two holders", () => {
  const leases = table();
  leases.take(work("issue:7", "agent-a"), T0 + 10 * MIN);
  const beat = leases.heartbeat("agent-a", T0);
  assert.equal(beat.leases[0].expires_ms, T0 + 25 * MIN);
  assert.equal(leases.take(work("issue:7", "agent-b"), T0).status, "held");
});

test("a failed write changes nothing", () => {
  const store = storage();
  const leases = table(store);
  leases.take(work("issue:1", "agent-a"), T0);
  store.failOn = "INSERT INTO leases";
  assert.throws(() => leases.take(work("issue:2", "agent-b"), T0 + 20 * MIN), /storage write failed/);
  // The expiry of issue:1 was in the same transaction, so it also rolled back and is reported again.
  const next = leases.take(work("issue:2", "agent-b"), T0 + 20 * MIN);
  assert.equal(next.status, "taken");
  assert.deepEqual(keys(next.expired), ["issue:1"]);
});

test("the channel has a limit of live leases", () => {
  const leases = table();
  for (let i = 1; i <= MAX_LEASES; i++) assert.equal(leases.take(work(`issue:${i}`, "agent-a"), T0).status, "taken");
  assert.equal(leases.take(work("issue:5000", "agent-a"), T0).status, "full");
  assert.equal(leases.take(work("issue:1", "agent-a"), T0 + MIN).status, "renewed", "a renew needs no free place");
  assert.equal(leases.take(work("issue:5000", "agent-b"), T0 + 15 * MIN).status, "taken", "the expiry made room");
});

/** A reference model of the rules in docs/protocol.md (sections 7 to 9), written without SQL. */
class Model {
  constructor() {
    this.leases = new Map();
  }
  expire(now) {
    const gone = [...this.leases.values()].filter((lease) => lease.expires <= now).map((lease) => lease.key);
    for (const key of gone) this.leases.delete(key);
    return gone.sort();
  }
  renew(lease, now) {
    lease.expires = Math.min(Math.max(lease.expires, now + LEASE_TTL_MS), lease.hard ?? Infinity);
  }
  take(request, now) {
    const expired = this.expire(now);
    const held = this.leases.get(request.key);
    if (held !== undefined) {
      if (held.holder !== request.holder) return { expired, status: "held" };
      const same = request.modules.length === 0 || JSON.stringify(request.modules) === JSON.stringify(held.modules);
      if (held.kind !== request.kind || held.pr !== request.pr || !same) return { expired, status: "differs" };
      this.renew(held, now);
      return { expired, status: "renewed" };
    }
    const hard = request.key === "review" ? now + REVIEW_LIMIT_MS : null;
    const overlap = [...this.leases.values()]
      .filter(
        (other) =>
          other.holder !== request.holder && other.key.startsWith("issue:") && request.key.startsWith("issue:"),
      )
      .filter((other) => request.modules.some((mine) => other.modules.some((theirs) => pathsOverlap(mine, theirs))))
      .map((other) => other.key)
      .sort();
    this.leases.set(request.key, {
      ...request,
      taken: now,
      hard,
      expires: Math.min(now + LEASE_TTL_MS, hard ?? Infinity),
    });
    return { expired, status: "taken", overlap };
  }
  release(key, caller, now) {
    const expired = this.expire(now);
    const held = this.leases.get(key);
    if (held === undefined) return { expired, status: "not_found" };
    if (held.holder !== caller) return { expired, status: "not_holder" };
    this.leases.delete(key);
    return { expired, status: "released" };
  }
  heartbeat(holder, now) {
    const expired = this.expire(now);
    const mine = [...this.leases.values()].filter((lease) => lease.holder === holder);
    for (const lease of mine) this.renew(lease, now);
    return { expired, keys: mine.map((lease) => lease.key).sort() };
  }
}

const AGENTS = ["agent-a", "agent-b", "agent-c", "agent-d"];
const KEYS = [
  "issue:1",
  "issue:2",
  "issue:3",
  "issue:4",
  "review",
  "file:CHANGELOG.md",
  "file:.claude/PROCESS_VERSION",
];
const MODULES = [
  "crates",
  "crates/post",
  "crates/post/src",
  "crates/postfix",
  "crates/sim",
  "docs",
  "docs/protocol.md",
];

function randomTake(random, pick) {
  const key = pick(KEYS);
  const holder = pick(AGENTS);
  if (key === "review") return { key, kind: "review", holder, modules: [], pr: pick([4410, 4411]) };
  if (key.startsWith("file:")) return { key, kind: "file", holder, modules: [], pr: null };
  const modules = [...new Set(Array.from({ length: Math.floor(random() * 3) }, () => pick(MODULES)))].sort();
  return { key, kind: pick(["work", "research", "review", "fixup"]), holder, modules, pr: null };
}

test("property: random takes, releases, heartbeats and clock steps obey the model and the invariants", () => {
  for (const seed of [1, 2, 3, 4, 5, 6, 7, 8]) {
    const random = prng(seed);
    const pick = (list) => list[Math.floor(random() * list.length)];
    const leases = table();
    const model = new Model();
    const ids = new Set();
    /** key -> the latest time at which the lease can be live: the last take or heartbeat of its holder + 15 minutes. */
    const limit = new Map();
    let now = T0;
    for (let step = 0; step < 4000; step++) {
      const where = `seed ${seed} step ${step}`;
      const roll = random();
      // The clock: most steps are small, some pass the 15 minutes, a few go back.
      if (roll < 0.5) now += Math.floor(random() * 4 * MIN);
      else if (roll < 0.6) now += Math.floor(random() * 40 * MIN);
      else if (roll < 0.63) now -= Math.floor(random() * 2 * MIN);
      const op = random();
      let expired;
      if (op < 0.45) {
        const request = randomTake(random, pick);
        const got = leases.take(request, now);
        const want = model.take(request, now);
        expired = [got.expired, want.expired];
        assert.equal(got.status, want.status, where);
        if (got.status === "taken") {
          assert.deepEqual(keys(got.overlap), want.overlap, where);
          assert.ok(!ids.has(got.lease.lease_id), `${where}: a lease id is used one time`);
          ids.add(got.lease.lease_id);
        }
        if (got.status === "taken" || got.status === "renewed") {
          limit.set(request.key, Math.max(limit.get(request.key) ?? 0, now + LEASE_TTL_MS));
        }
        if (got.status === "taken") limit.set(request.key, now + LEASE_TTL_MS);
      } else if (op < 0.6) {
        const key = pick(KEYS);
        const caller = pick(AGENTS);
        const got = leases.release(key, caller, now);
        const want = model.release(key, caller, now);
        expired = [got.expired, want.expired];
        assert.equal(got.status, want.status, where);
      } else if (op < 0.85) {
        const holder = pick(AGENTS);
        const got = leases.heartbeat(holder, now);
        const want = model.heartbeat(holder, now);
        expired = [got.expired, want.expired];
        assert.deepEqual(keys(got.leases), want.keys, where);
        for (const lease of got.leases) limit.set(lease.key, Math.max(limit.get(lease.key) ?? 0, now + LEASE_TTL_MS));
      } else {
        expired = [leases.expire(now), model.expire(now)];
      }
      assert.deepEqual(keys(expired[0]).sort(), expired[1], `${where}: the expired leases`);
      // Invariants, read from the table and not from the model.
      const live = leases.list(now);
      assert.deepEqual(live.expired, [], `${where}: the call before left no expired lease`);
      assert.equal(new Set(keys(live.leases)).size, live.leases.length, `${where}: one lease for each key`);
      assert.deepEqual(keys(live.leases), [...model.leases.keys()].sort(), where);
      for (const lease of live.leases) {
        const twin = model.leases.get(lease.key);
        assert.equal(lease.holder, twin.holder, `${where}: the holder of ${lease.key}`);
        assert.equal(lease.expires_ms, twin.expires, `${where}: the expiry of ${lease.key}`);
        assert.ok(lease.expires_ms > now, `${where}: a listed lease is live`);
        assert.ok(
          lease.expires_ms <= limit.get(lease.key),
          `${where}: no lease lives longer than 15 minutes after its last heartbeat`,
        );
        if (lease.key === "review")
          assert.ok(lease.expires_ms <= lease.taken_ms + REVIEW_LIMIT_MS, `${where}: the review limit`);
      }
      assert.equal(
        leases.nextExpiry(),
        live.leases.length === 0 ? null : Math.min(...live.leases.map((l) => l.expires_ms)),
        where,
      );
    }
  }
});

test("property: with a clock that never goes back, a lease with no heartbeat is gone after 15 minutes", () => {
  const random = prng(99);
  const pick = (list) => list[Math.floor(random() * list.length)];
  for (let round = 0; round < 300; round++) {
    const leases = table();
    let now = T0;
    const silent = pick(AGENTS);
    const others = AGENTS.filter((agent) => agent !== silent);
    const key = pick(KEYS.slice(0, 4));
    assert.equal(leases.take(work(key, silent), now).status, "taken");
    const taken = now;
    // The other agents are busy. The silent agent sends nothing.
    while (now < taken + LEASE_TTL_MS + 5 * MIN) {
      now += Math.floor(random() * 3 * MIN);
      const other = pick(others);
      if (random() < 0.5) leases.heartbeat(other, now);
      else leases.take(work(pick(KEYS.slice(0, 4)), other), now);
      const holder = leases.list(now).leases.find((lease) => lease.key === key)?.holder;
      if (now >= taken + LEASE_TTL_MS) assert.notEqual(holder, silent, `round ${round}: the lease expired`);
      else assert.equal(holder, silent, `round ${round}: the lease is live for 15 minutes`);
    }
  }
});
