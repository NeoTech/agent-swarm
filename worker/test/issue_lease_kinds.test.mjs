// Issue lease labels from issue #104 and docs/protocol.md; local SQLite and Miniflare only.
import { test } from "node:test";
import assert from "node:assert/strict";
import { randomUUID } from "node:crypto";
import { parseTakeBody } from "../dist/lease_rules.js";
import { LeaseTable } from "../dist/lease_table.js";
import { Metrics } from "../dist/metrics.js";
import { MessageLog } from "../dist/log.js";
import { ChannelBackup } from "../dist/backup.js";
import { storage } from "./support/sqlite.mjs";
import { auth, listLeases, replay, startBroker, take } from "./support/broker.mjs";

const T0 = Date.UTC(2026, 10, 30);
const TIMES = { ttlMs: 900_000, reviewLimitMs: 5_400_000 };
const input = (kind, key = "issue:104") => ({ key, kind, modules: ["docs"], pr: null, holder: "agent-a" });
function fixture() {
  const db = storage();
  const log = new MessageLog(db);
  return { db, leases: new LeaseTable(db, TIMES, randomUUID), backup: new ChannelBackup(db, log) };
}

test("accepted issue kinds and key restrictions", () => {
  for (const kind of ["work", "research", "review", "fixup"]) {
    const parsed = parseTakeBody(JSON.stringify({ key: "issue:104", kind, modules: ["docs"] }));
    assert.equal(parsed.ok, true, kind);
    assert.equal(parsed.value.kind, kind);
    assert.equal(parsed.value.pr, null);
    // An issue lease can name its pull request as a link (NeoTech/agent-swarm#188). It must be a pull request number.
    assert.equal(parseTakeBody(JSON.stringify({ key: "issue:104", kind, pr: 1 })).value.pr, 1);
    assert.equal(parseTakeBody(JSON.stringify({ key: "issue:104", kind, pr: 0 })).ok, false);
  }
  for (const value of [
    { key: "issue:104", kind: "file" },
    { key: "issue:104", kind: "unknown" },
    { key: "review", kind: "fixup", pr: 1 },
    { key: "file:a", kind: "fixup" },
  ])
    assert.equal(parseTakeBody(JSON.stringify(value)).ok, false);
});

test("issue labels keep normal heartbeat, exclusion, overlap, backup and hold metrics", () => {
  for (const kind of ["review", "fixup"]) {
    const f = fixture();
    const first = f.leases.take(input(kind), T0);
    assert.equal(first.status, "taken");
    assert.equal(first.lease.hard_ms, null);
    const other = f.leases.take({ ...input("work", "issue:105"), holder: "agent-b" }, T0);
    assert.deepEqual(
      other.overlap.map((l) => l.key),
      ["issue:104"],
    );
    const third = f.leases.take(input(kind, "issue:106"), T0);
    assert.deepEqual(
      third.overlap.map((l) => l.key),
      ["issue:105"],
    );
    assert.equal(f.leases.take({ ...input("work"), holder: "agent-b" }, T0).status, "held");
    for (let minute = 10; minute <= 100; minute += 10) f.leases.heartbeat("agent-a", T0 + minute * 60_000);
    const now = T0 + 100 * 60_000;
    assert.equal(f.leases.list(now).leases[0].expires_ms, now + TIMES.ttlMs);
    const target = fixture();
    target.backup.restore(f.backup.export("example/test", now), "example/test", now + 1);
    assert.deepEqual(target.leases.list(now + 1).leases, f.leases.list(now).leases);
    f.leases.release("issue:104", "agent-a", now + 500);
    f.leases.expire(now + TIMES.ttlMs);
    const histograms = new Metrics(f.db).snapshot(now + TIMES.ttlMs).histograms;
    const metric = kind === "review" ? "review_issue" : "fixup";
    assert.equal(histograms[`lease.hold_ms.${metric}`].count, 2);
    assert.equal(histograms[`lease.hold_ms.${metric}`].sum, 2 * (now - T0) + TIMES.ttlMs + 500);
    assert.equal(histograms["lease.hold_ms.review"].count, 0);
  }
});

test("issue review and fixup labels reach list and log while the review queue is full", async () => {
  const mf = await startBroker();
  const base = "http://localhost/v1/channels/example/issue-kinds";
  try {
    for (let pr = 1; pr <= 3; pr++) {
      const response = await mf.dispatchFetch(`${base}/queue`, {
        method: "POST",
        headers: { ...auth(`agent-${pr}`), "Content-Type": "application/json" },
        body: JSON.stringify({
          op: "enqueue",
          kind: "review",
          pr,
          head: "a".repeat(40),
          base: "main",
          host: `host-${pr}`,
        }),
      });
      assert.ok(response.status < 300);
    }
    for (const [kind, n] of [
      ["review", 104],
      ["fixup", 105],
    ]) {
      const answer = await take(mf, "agent-a", { key: `issue:${n}`, kind, modules: ["docs"] }, { base });
      assert.equal(answer.status, 201);
      assert.equal(answer.body.kind, kind);
      assert.equal(answer.body.hard_limit, null);
      assert.equal(answer.body.pr, undefined);
    }
    const listed = (await listLeases(mf, "agent-a", { base })).body.leases;
    assert.deepEqual(
      listed.map((l) => l.kind),
      ["review", "fixup"],
    );
    const messages = (await replay(mf, "", { base })).body.messages.filter((m) => m.kind === "lease");
    assert.deepEqual(
      messages.map((m) => m.lease.kind),
      ["review", "fixup"],
    );
    assert.match(messages[0].body, /took issue:104 \(review\)/);
    assert.match(messages[1].body, /took issue:105 \(fixup\)/);
    assert.equal((await take(mf, "agent-a", { key: "review", kind: "review", pr: 4 }, { base })).status, 409);
  } finally {
    await mf.dispose();
  }
});

test("an issue review label permits new queue reservations and activation", async () => {
  const mf = await startBroker();
  const base = "http://localhost/v1/channels/example/label-before-queue";
  try {
    assert.equal((await take(mf, "agent-a", { key: "issue:104", kind: "review" }, { base })).status, 201);
    for (const op of ["enqueue", "next"]) {
      const response = await mf.dispatchFetch(`${base}/queue`, {
        method: "POST",
        headers: { ...auth("agent-b"), "Content-Type": "application/json" },
        body: JSON.stringify({
          op,
          kind: "review",
          pr: 1,
          head: "a".repeat(40),
          base: "main",
          ...(op === "enqueue" ? { host: "host-1" } : {}),
        }),
      });
      const body = await response.json();
      assert.ok(response.status < 300, JSON.stringify(body));
      assert.equal(body.state, op === "enqueue" ? "reserved" : "active");
    }
    assert.equal((await listLeases(mf, "agent-a", { base })).body.leases[0].kind, "review");
  } finally {
    await mf.dispose();
  }
});
