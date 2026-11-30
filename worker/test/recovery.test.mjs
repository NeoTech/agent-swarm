// Outage grace and read-only GitHub reconciliation tests use local SQLite and generated lease IDs; issue #20.

import assert from "node:assert/strict";
import { randomUUID } from "node:crypto";
import { test } from "node:test";
import { GitHubMirror } from "../dist/github_mirror.js";
import { Channel } from "../dist/channel_object.js";
import { LeaseTable } from "../dist/lease_table.js";
import { MessageLog } from "../dist/log.js";
import { Operations } from "../dist/operations.js";
import { reconcileRecovery } from "../dist/reconcile.js";
import { Recovery } from "../dist/recovery.js";
import { storage } from "./support/sqlite.mjs";

const T0 = Date.parse("2026-11-01T00:00:00.000Z");
const CAP = 4 * 60 * 60_000;
function setup() {
  const db = storage();
  const log = new MessageLog(db);
  const leases = new LeaseTable(db, { ttlMs: 900_000, reviewLimitMs: 5_400_000 }, randomUUID);
  return { db, log, leases, recovery: new Recovery(db) };
}
function take(leases, key = "issue:20", kind = "work", pr = null) {
  return leases.take({ key, kind, holder: "agent", modules: [], pr }, T0).lease;
}
function expiry(db, key) {
  return db.sql.exec("SELECT expires_ms FROM leases WHERE key = ?", key).toArray()[0]?.expires_ms;
}

test("broker outage markers give measured grace once and survive a restart", () => {
  const { db, leases, recovery } = setup();
  const original = take(leases);
  recovery.begin("outage-0001", T0 + 100);
  assert.equal(recovery.active(), true);
  assert.equal(expiry(db, original.key), original.expires_ms + CAP);
  recovery.begin("outage-0001", T0 + 200);
  assert.equal(expiry(db, original.key), original.expires_ms + CAP);
  assert.throws(() => recovery.begin("outage-0002", T0 + 200), /already active/);
  const restarted = new Recovery(db);
  assert.equal(restarted.end("outage-0001", T0 + 60_100), 60_000);
  assert.equal(restarted.active(), false);
  assert.equal(expiry(db, original.key), original.expires_ms + 60_000);
  assert.equal(restarted.end("outage-0001", T0 + 100_000), 0);
  restarted.begin("outage-0001", T0 + 100_001);
  assert.equal(restarted.active(), false);
  assert.equal(expiry(db, original.key), original.expires_ms + 60_000);
  assert.throws(() => restarted.end("unknown-0001", T0 + 100_002), /unknown outage/);
});

test("grace caps at four hours and never passes the review hard limit", () => {
  const { db, leases, recovery } = setup();
  const work = take(leases);
  const review = take(leases, "review", "review", 42);
  recovery.begin("outage-0001", T0 + 10);
  assert.equal(expiry(db, "review"), review.hard_ms);
  assert.equal(recovery.end("outage-0001", T0 + CAP * 2), CAP);
  assert.equal(expiry(db, work.key), work.expires_ms + CAP);
  assert.equal(expiry(db, "review"), review.hard_ms);
});

test("outage grace excludes expired leases and does not revive a replaced lease", () => {
  const { db, leases, recovery } = setup();
  const old = take(leases);
  recovery.begin("outage-0001", old.expires_ms);
  assert.equal(expiry(db, old.key), old.expires_ms);
  assert.equal(recovery.end("outage-0001", old.expires_ms + 1000), 1000);
  assert.equal(leases.list(old.expires_ms + 1000).leases.length, 0);

  const newer = leases.take(
    { key: old.key, kind: "work", holder: "other", modules: [], pr: null },
    old.expires_ms + 2000,
  ).lease;
  recovery.begin("outage-0002", old.expires_ms + 2100);
  db.sql.exec("DELETE FROM leases WHERE key = ?", old.key);
  const replacement = leases.take(
    { key: old.key, kind: "work", holder: "third", modules: [], pr: null },
    old.expires_ms + 2200,
  ).lease;
  assert.notEqual(replacement.lease_id, newer.lease_id);
  recovery.end("outage-0002", old.expires_ms + 3100);
  assert.equal(expiry(db, old.key), replacement.expires_ms);
});

test("outage marker writes roll back as one transaction", () => {
  const { db, leases, recovery } = setup();
  const original = take(leases);
  db.failOn = "UPDATE leases SET expires_ms";
  assert.throws(() => recovery.begin("outage-0001", T0 + 100), /storage write failed/);
  assert.equal(recovery.active(), false);
  assert.equal(expiry(db, original.key), original.expires_ms);
});

test("an active outage schedules lease expiry without a repeated GitHub alarm", async () => {
  let active = true;
  const scheduled = [];
  let mirrorChecks = 0;
  const channel = Object.assign(Object.create(Channel.prototype), {
    log: { oldestTs: () => null },
    desk: { nextExpiry: () => T0 + CAP },
    workflow: { nextExpiry: () => null },
    ops: { recovery: { active: () => active } },
    mirror: {
      nextAlarm: () => {
        mirrorChecks++;
        return T0 + 1000;
      },
    },
    state: {
      storage: {
        getAlarm: async () => null,
        setAlarm: async (time) => scheduled.push(time),
      },
    },
  });
  await channel.scheduleAlarm(0, true);
  assert.deepEqual(scheduled, [T0 + CAP + 1]);
  assert.equal(mirrorChecks, 0);
  active = false;
  await channel.scheduleAlarm(0, true);
  assert.deepEqual(scheduled, [T0 + CAP + 1, T0 + 1000]);
  assert.equal(mirrorChecks, 1);
});

test("a failed manual recovery event keeps the outage marker active", async () => {
  const { db, log, leases } = setup();
  const operations = new Operations(db, log);
  const original = take(leases);
  operations.recovery.begin("outage-0001", T0 + 100);
  db.failOn = "INSERT INTO messages";
  const response = await operations.serve(
    "/recovery/end",
    { channel: "example/test", value: { id: "outage-0001" } },
    T0 + 200,
    undefined,
    () => assert.fail("a rolled back event must not be published"),
  );
  assert.equal(response.status, 409);
  assert.equal(operations.recovery.active(), true);
  assert.equal(expiry(db, original.key), original.expires_ms + CAP);
  assert.equal(log.lastSeq(), 0);
});

test("GitHub claims and review labels stay unchanged and drift is reported once", async () => {
  const { db, log, leases } = setup();
  const calls = [];
  const api = {
    async *items(path) {
      calls.push(path);
      if (path.endsWith("labels=claimed")) yield { number: 20 };
      if (path.endsWith("labels=in-review"))
        yield { number: 42, pull_request: { url: "https://api.github.com/pulls/42" } };
      if (path === "/20/comments")
        yield { id: 1, author_association: "COLLABORATOR", body: "claimed: agent · recent claim" };
    },
    async issue() {
      assert.fail("reconciliation must make no GitHub write");
    },
  };
  new GitHubMirror(db, api, "example/test");
  take(leases);
  const drift = take(leases, "issue:21");
  take(leases, "review", "review", 42);
  db.sql.exec(
    "INSERT INTO github_claims (id, seq, issue, holder, taken, active) VALUES (?, 1, 21, 'agent', ?, 1)",
    drift.lease_id,
    T0,
  );
  const messages = await reconcileRecovery(db, api, "example/test", log, T0 + 100);
  assert.deepEqual(
    messages.map(({ event }) => event),
    ["github_claim_drift"],
  );
  assert.match(messages[0].body, /issue:21/);
  assert.deepEqual(
    db.sql
      .exec("SELECT done, started, label_intent FROM github_claims")
      .toArray()
      .map((row) => ({ ...row })),
    [{ done: 1, started: 0, label_intent: 0 }],
  );
  assert.equal(leases.list(T0 + 100).leases.length, 3);
  assert.deepEqual(await reconcileRecovery(db, api, "example/test", log, T0 + 200), []);
  assert.equal(calls.length, 6);
});

test("unknown holders, changed holders and GitHub-only claims produce drift without GitHub writes", async () => {
  const { db, log, leases } = setup();
  const api = {
    appId: 81,
    async *items(path) {
      if (path.endsWith("labels=claimed")) yield* [{ number: 20 }, { number: 21 }, { number: 22 }];
      if (path.endsWith("labels=in-review")) yield { number: 42, pull_request: {} };
      if (path === "/20/comments")
        yield* [
          { id: 1, author_association: "COLLABORATOR", body: "claimed: agent · older claim" },
          { id: 2, author_association: "COLLABORATOR", body: "claimed: different · latest claim" },
        ];
      if (path === "/21/comments")
        yield { id: 3, author_association: "NONE", body: "claimed: agent · untrusted claim" };
      if (path === "/22/comments")
        yield { id: 4, performed_via_github_app: { id: 81 }, body: "claimed: app-agent · app claim" };
    },
    async issue() {
      assert.fail("reconciliation must make no GitHub write");
    },
  };
  new GitHubMirror(db, api, "example/test");
  take(leases);
  take(leases, "issue:21");
  const messages = await reconcileRecovery(db, api, "example/test", log, T0 + 100);
  assert.equal(messages.length, 4);
  const bodies = messages.map(({ body }) => body).join("\n");
  for (const text of [
    "lease issue:20",
    "lease issue:21",
    "issue:22 has no broker lease",
    "review 42 has no broker lock",
  ])
    assert.ok(bodies.includes(text), text);
  assert.equal(leases.list(T0 + 100).leases.length, 2);
  assert.deepEqual(await reconcileRecovery(db, api, "example/test", log, T0 + 200), []);
});

test("a failed GitHub read leaves reconciliation state unchanged", async () => {
  const { db, log, leases } = setup();
  const api = {
    async *items() {
      throw new Error("offline");
    },
  };
  new GitHubMirror(db, api, "example/test");
  take(leases);
  await assert.rejects(reconcileRecovery(db, api, "example/test", log, T0 + 100), /offline/);
  assert.equal(log.lastSeq(), 0);
  assert.deepEqual(db.sql.exec("SELECT * FROM github_drift").toArray(), []);
});

test("revocation or a changed marker during GitHub reads prevents reconciliation writes", async () => {
  for (const change of ["caller", "marker"]) {
    const { db, log, leases, recovery } = setup();
    let caller = true;
    const api = {
      async *items() {
        if (change === "caller") caller = false;
        else recovery.end("outage-0001", T0 + 200);
        yield { number: 99 };
      },
    };
    new GitHubMirror(db, api, "example/test");
    take(leases);
    recovery.begin("outage-0001", T0 + 100);
    await assert.rejects(
      reconcileRecovery(
        db,
        api,
        "example/test",
        log,
        T0 + 100,
        () => caller && recovery.status("outage-0001") === "active",
      ),
      /caller or marker changed/,
    );
    assert.equal(log.lastSeq(), 0);
    assert.deepEqual(db.sql.exec("SELECT * FROM github_drift").toArray(), []);
  }
});
