// Tests on node:sqlite with a test clock of two cases of the `file:pr/<N>` exclusion (NeoTech/agent-swarm#556): the GitHub bridge keeps its issue lease when only the pull request link conflicts (docs/protocol.md section 24), and a heartbeat ends a conflict that a broker of an older version stored (section 8).

import { test } from "node:test";
import assert from "node:assert/strict";
import { bridgeLease } from "../dist/bridge_desk.js";
import { LeaseDesk } from "../dist/lease_desk.js";
import { LeaseTable } from "../dist/lease_table.js";
import { MessageLog } from "../dist/log.js";
import { storage } from "./support/sqlite.mjs";

const MIN = 60_000;
const T0 = Date.UTC(2026, 11, 22, 10, 0, 0);
const TIMES = { ttlMs: 15 * MIN, reviewLimitMs: 90 * MIN };
const CHANNEL = "example/conflict";

function desk() {
  const db = storage();
  return new LeaseDesk(db, new MessageLog(db), TIMES);
}
const file = (n) => ({ key: `file:pr/${n}`, kind: "file", modules: [], pr: n, branch: null });
const work = (key, pr = null) => ({ key, kind: "work", modules: [], pr, branch: null });
const bridge = (leases, minute, input) =>
  bridgeLease(
    leases,
    { channel: CHANNEL, input: { op: "take", holder: "github:bob", ...input } },
    { agent: "bridge-1", role: "bridge", limits: null },
    T0 + minute * MIN,
  );

test("a bridge pass renews its issue lease without a pull request link that a different agent drives", () => {
  const leases = desk();
  assert.equal(bridge(leases, 0, { key: "issue:7" }).status, 201);
  assert.equal(leases.take(CHANNEL, "agent-b", file(99), T0 + MIN).status, 201);
  for (const minute of [5, 10, 15]) {
    const pass = bridge(leases, minute, { key: "issue:7", pr: 99, branch: "fix/bob" });
    assert.equal(pass.status, 200, JSON.stringify(pass.body));
    assert.deepEqual([pass.body.pr, pass.body.branch], [undefined, "fix/bob"], "the lease has no conflicting link");
    assert.equal(pass.body.expires_at, new Date(T0 + (minute + 15) * MIN).toISOString());
    leases.heartbeat(CHANNEL, "agent-b", T0 + minute * MIN);
  }
  const other = leases.take(CHANNEL, "agent-c", work("issue:7"), T0 + 16 * MIN);
  assert.deepEqual([other.status, other.body.lease.holder], [409, "github:bob"]);
  // The driver releases: the next pass sets the link.
  assert.equal(leases.release(CHANNEL, "agent-b", "file:pr/99", T0 + 17 * MIN).status, 200);
  assert.equal(bridge(leases, 18, { key: "issue:7", pr: 99 }).body.pr, 99);
});

test("a first bridge take leaves out the conflicting link, and the key itself stays exclusive", () => {
  const leases = desk();
  assert.equal(leases.take(CHANNEL, "agent-b", file(99), T0).status, 201);
  const first = bridge(leases, 1, { key: "issue:7", pr: 99 });
  assert.deepEqual([first.status, first.body.pr], [201, undefined]);
  // The key issue:99 is the conflict, not the link: refused with and without a link.
  for (const pr of [99, null]) {
    const same = bridge(leases, 2, { key: "issue:99", pr });
    assert.deepEqual([same.status, same.body.lease.key], [409, "file:pr/99"]);
  }
  // A client take keeps the refusal: only the bridge drops a link.
  assert.equal(leases.take(CHANNEL, "agent-c", work("issue:8", 99), T0 + 2 * MIN).status, 409);
});

/** A table with a lease pair that a broker of an older version accepted. */
function upgraded(rows) {
  const db = storage();
  const table = new LeaseTable(db, TIMES, () => "unused-lease-id");
  rows.forEach(([key, kind, holder, pr, minute], n) =>
    db.sql.exec(
      "INSERT INTO leases (key, kind, holder, lease_id, modules, pr, taken_ms, expires_ms) VALUES (?, ?, ?, ?, '[]', ?, ?, ?)",
      key,
      kind,
      holder,
      `old-lease-id-${n}`,
      pr,
      T0 + minute * MIN,
      T0 + (minute + 15) * MIN,
    ),
  );
  return table;
}

test("after an upgrade, heartbeats renew only the older lease of a stored conflict", () => {
  const issue = (minute) => ["issue:42", "work", "agent-a", null, minute];
  const linked = (minute) => ["issue:7", "work", "agent-a", 42, minute];
  const review = (minute) => ["review", "review", "agent-a", 42, minute];
  const driver = (minute) => ["file:pr/42", "file", "agent-b", 42, minute];
  for (const other of [issue, linked, review]) {
    for (const [rows, winner, loser] of [
      [[other(0), driver(1)], "agent-a", "agent-b"],
      [[driver(0), other(1)], "agent-b", "agent-a"],
    ]) {
      const table = upgraded(rows);
      for (const minute of [5, 10, 15]) {
        assert.equal(table.heartbeat(winner, T0 + minute * MIN).leases[0].expires_ms, T0 + (minute + 15) * MIN);
        const late = table.heartbeat(loser, T0 + minute * MIN).leases[0];
        assert.equal(late.expires_ms, T0 + 16 * MIN, `${rows[1][0]}: the later lease keeps its expiry`);
      }
      const live = table.list(T0 + 16 * MIN).leases.map((lease) => lease.holder);
      assert.deepEqual(live, [winner], "one holder after the expiry");
    }
  }
});

test("a take by the holder follows the same rule, and two leases of one time have one winner", () => {
  const table = upgraded([
    ["issue:42", "work", "agent-a", null, 0],
    ["file:pr/42", "file", "agent-b", 42, 0],
  ]);
  // The same take time: the first key wins.
  assert.equal(table.take({ ...file(42), holder: "agent-b" }, T0 + MIN).status, "renewed");
  const lost = table.take({ ...work("issue:42"), holder: "agent-a" }, T0 + MIN);
  assert.deepEqual([lost.status, lost.lease.key], ["held", "file:pr/42"]);
  assert.equal(table.heartbeat("agent-b", T0 + 2 * MIN).leases[0].expires_ms, T0 + 17 * MIN);
  assert.equal(table.heartbeat("agent-a", T0 + 2 * MIN).leases[0].expires_ms, T0 + 15 * MIN);
});

test("a link change on the older lease of a stored conflict follows the same rule (NeoTech/agent-swarm#577)", () => {
  // The bridge clears the link with an exact take: the older issue lease stays the winner.
  const cleared = upgraded([
    ["issue:42", "work", "agent-a", 70, 0],
    ["file:pr/42", "file", "agent-b", 42, 1],
  ]);
  for (const minute of [5, 10]) {
    const pass = cleared.take({ ...work("issue:42"), holder: "agent-a", exactLink: true }, T0 + minute * MIN);
    assert.deepEqual([pass.status, pass.lease.pr], [minute === 5 ? "linked" : "renewed", null]);
    cleared.heartbeat("agent-b", T0 + minute * MIN);
  }
  const live = cleared.list(T0 + 16 * MIN).leases.map((lease) => lease.key);
  assert.deepEqual(live, ["issue:42"], "the older lease wins");
  // A client adds a link to the older issue lease: the stored conflict does not refuse it.
  const added = upgraded([
    ["issue:42", "work", "agent-a", null, 0],
    ["file:pr/42", "file", "agent-b", 42, 1],
    ["file:pr/71", "file", "agent-c", 71, 2],
  ]);
  const linked = added.take({ ...work("issue:42", 70), holder: "agent-a" }, T0 + 5 * MIN);
  assert.deepEqual([linked.status, linked.lease.pr], ["linked", 70]);
  // A new link to a pull request that a different agent drives is refused, also when that lease is newer.
  const refused = added.take({ ...work("issue:42", 71), holder: "agent-a" }, T0 + 6 * MIN);
  assert.deepEqual([refused.status, refused.lease.key], ["held", "file:pr/71"]);
});
