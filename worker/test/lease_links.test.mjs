// Tests of the link chain of NeoTech/agent-swarm#188 on node:sqlite: the branch and pull request fields of a lease, their validation, storage, migration, backup and the join with the queue.

import { test } from "node:test";
import assert from "node:assert/strict";
import { ChannelBackup } from "../dist/backup.js";
import { LeaseTable } from "../dist/lease_table.js";
import { withLinks } from "../dist/lease_links.js";
import { parseTakeBody } from "../dist/lease_rules.js";
import { MessageLog } from "../dist/log.js";
import { parseWorkflow } from "../dist/workflow_rules.js";
import { storage } from "./support/sqlite.mjs";

const T0 = Date.UTC(2026, 11, 1, 10, 0, 0);
const TIMES = { ttlMs: 900_000, reviewLimitMs: 5_400_000 };
const take = (object) => parseTakeBody(JSON.stringify(object));
const table = (db = storage()) => {
  let n = 0;
  return new LeaseTable(db, TIMES, () => `lease-id-${String(++n).padStart(4, "0")}`);
};
const work = (extra = {}) => ({ key: "issue:188", kind: "work", holder: "agent-a", modules: [], pr: null, ...extra });

test("the take parser accepts a branch on an issue lease only, and a pull request also on a file lease", () => {
  assert.deepEqual(take({ key: "issue:188", kind: "work", branch: "issue/188-link-records", pr: 202 }).value, {
    key: "issue:188",
    kind: "work",
    modules: [],
    pr: 202,
    branch: "issue/188-link-records",
  });
  // An old client sends neither field: no link.
  const old = take({ key: "issue:188", kind: "work" }).value;
  assert.equal(old.pr, null);
  assert.equal(old.branch, null);
  // NeoTech/agent-swarm#425: the agent that drives a pull request holds file:pr/<N> with its link.
  assert.deepEqual(take({ key: "file:pr/123", kind: "file", pr: 123 }).value, {
    key: "file:pr/123",
    kind: "file",
    modules: [],
    pr: 123,
    branch: null,
  });
  assert.equal(take({ key: "file:CHANGELOG.md", kind: "file" }).value.pr, null);
  for (const bad of [
    { key: "issue:188", kind: "work", branch: "" },
    { key: "issue:188", kind: "work", branch: "-x" },
    { key: "issue:188", kind: "work", branch: "a..b" },
    { key: "issue:188", kind: "work", branch: "a//b" },
    { key: "issue:188", kind: "work", branch: "a b" },
    { key: "issue:188", kind: "work", branch: "x".repeat(201) },
    { key: "issue:188", kind: "work", branch: 7 },
    { key: "issue:188", kind: "work", branch: null },
    { key: "issue:188", kind: "work", pr: 0 },
    { key: "issue:188", kind: "work", pr: -3 },
    { key: "issue:188", kind: "work", pr: 1.5 },
    { key: "issue:188", kind: "work", pr: "202" },
    { key: "issue:188", kind: "work", pr: 10_000_000_000 },
    { key: "review", kind: "review", pr: 1, branch: "main" },
    { key: "file:a", kind: "file", branch: "main" },
    { key: "file:a", kind: "file", pr: 0 },
    { key: "file:a", kind: "file", pr: "1" },
    { key: "file:a", kind: "file", pr: null },
    { key: "file:a", kind: "file", pr: 1, branch: "main" },
    { key: "coordinator:main", kind: "coordinator", branch: "main" },
    { key: "coordinator:main", kind: "coordinator", pr: 1 },
  ]) {
    const result = take(bad);
    assert.equal(result.ok, false, JSON.stringify(bad));
    assert.equal(result.refusal.status, 400);
  }
});

test("a queue enqueue accepts an optional branch with the branch name rule", () => {
  const base = { op: "enqueue", kind: "review", pr: 7, head: "a".repeat(40), base: "main", host: "h" };
  assert.equal(parseWorkflow(JSON.stringify(base)).ok, true, "an old client sends no branch");
  assert.equal(parseWorkflow(JSON.stringify({ ...base, branch: "issue/188-x" })).value.branch, "issue/188-x");
  for (const branch of ["", "a..b", "a b", 7, null]) {
    assert.equal(parseWorkflow(JSON.stringify({ ...base, branch })).ok, false, String(branch));
  }
  // The branch is a field of enqueue only.
  const next = { op: "next", kind: "review", branch: "issue/188-x" };
  assert.equal(parseWorkflow(JSON.stringify(next)).ok, false);
});

test("the table stores the link, keeps it on a renew, and changes it on a linked take", () => {
  const leases = table();
  const first = leases.take(work({ branch: "issue/188-a" }), T0);
  assert.equal(first.status, "taken");
  assert.equal(first.lease.branch, "issue/188-a");
  assert.equal(first.lease.pr, null);
  // A take with no link (an old client, or `coor lease take` again) renews and keeps the link.
  const renewed = leases.take(work(), T0 + 60_000);
  assert.equal(renewed.status, "renewed");
  assert.equal(renewed.lease.branch, "issue/188-a");
  // A take with a new link changes it. The lease id and the take time stay.
  const linked = leases.take(work({ pr: 202 }), T0 + 120_000);
  assert.equal(linked.status, "linked");
  assert.deepEqual([linked.lease.branch, linked.lease.pr], ["issue/188-a", 202]);
  assert.equal(linked.lease.lease_id, first.lease.lease_id);
  assert.equal(linked.lease.taken_ms, T0);
  assert.equal(linked.lease.expires_ms, T0 + 120_000 + TIMES.ttlMs);
  assert.equal(leases.take(work({ pr: 202, branch: "issue/188-a" }), T0 + 130_000).status, "renewed");
  const listed = leases.list(T0 + 140_000).leases[0];
  assert.deepEqual([listed.branch, listed.pr], ["issue/188-a", 202]);
  // A different agent cannot change the link.
  assert.equal(leases.take(work({ holder: "agent-b", pr: 9 }), T0 + 150_000).status, "held");
  assert.equal(leases.list(T0 + 150_000).leases[0].pr, 202);
  // The heartbeat keeps the link.
  assert.equal(leases.heartbeat("agent-a", T0 + 160_000).leases[0].branch, "issue/188-a");
});

test("a file lease keeps, changes and backs up its pull request link (issue #425)", () => {
  const db = storage();
  const log = new MessageLog(db);
  const leases = table(db);
  const file = { key: "file:pr/123", kind: "file", holder: "agent-a", modules: [], pr: null };
  const first = leases.take(file, T0);
  assert.deepEqual([first.status, first.lease.pr], ["taken", null]);
  const linked = leases.take({ ...file, pr: 123 }, T0 + 1);
  assert.deepEqual([linked.status, linked.lease.pr, linked.lease.lease_id], ["linked", 123, first.lease.lease_id]);
  const renewed = leases.take(file, T0 + 2);
  assert.deepEqual([renewed.status, renewed.lease.pr], ["renewed", 123], "a take with no pr keeps the link");
  assert.equal(leases.take({ ...file, holder: "agent-b", pr: 123 }, T0 + 3).status, "held", "one driver for one PR");
  const snapshot = new ChannelBackup(db, log).export("example/links", T0 + 4);
  const target = storage();
  const restored = table(target);
  new ChannelBackup(target, new MessageLog(target)).restore(snapshot, "example/links", T0 + 5);
  assert.deepEqual(
    restored.list(T0 + 5).leases.map((l) => [l.key, l.pr]),
    [["file:pr/123", 123]],
  );
});

test("the pull request of the review lock stays its identity", () => {
  const leases = table();
  const review = { key: "review", kind: "review", holder: "agent-a", modules: [], pr: 4410 };
  assert.equal(leases.take(review, T0).status, "taken");
  assert.equal(leases.take({ ...review, pr: 4411 }, T0 + 1).status, "differs");
  assert.equal(leases.take(review, T0 + 2).status, "renewed");
});

test("an older lease table gets the branch column, and its rows stay valid", () => {
  const db = storage();
  db.sql.exec(
    "CREATE TABLE leases (key TEXT PRIMARY KEY, kind TEXT NOT NULL, holder TEXT NOT NULL, lease_id TEXT NOT NULL, modules TEXT NOT NULL, pr INTEGER, taken_ms INTEGER NOT NULL, expires_ms INTEGER NOT NULL, hard_ms INTEGER, lane TEXT, pick TEXT)",
  );
  db.sql.exec(
    "INSERT INTO leases VALUES ('issue:7', 'work', 'agent-a', 'old-lease-id-01', '[]', NULL, ?, ?, NULL, NULL, NULL)",
    T0,
    T0 + TIMES.ttlMs,
  );
  const leases = table(db);
  // A second construction finds the column and adds nothing.
  table(db);
  const old = leases.list(T0 + 1).leases[0];
  assert.equal(old.branch, null);
  assert.equal(old.lease_id, "old-lease-id-01");
  assert.equal(leases.take(work({ key: "issue:7", branch: "issue/7-x" }), T0 + 2).status, "linked");
  assert.equal(leases.list(T0 + 3).leases[0].branch, "issue/7-x");
});

test("a backup keeps the link, and a snapshot of an older broker restores", () => {
  const db = storage();
  const log = new MessageLog(db);
  const leases = table(db);
  leases.take(work({ branch: "issue/188-a", pr: 202 }), T0);
  leases.take(work({ key: "issue:189" }), T0);
  const snapshot = new ChannelBackup(db, log).export("example/links", T0 + 1);
  assert.equal(snapshot.leases[0].branch, "issue/188-a");
  assert.equal(Object.hasOwn(snapshot.leases[1], "branch"), false, "a lease with no link has no branch field");
  const target = storage();
  const targetLeases = table(target);
  new ChannelBackup(target, new MessageLog(target)).restore(snapshot, "example/links", T0 + 2);
  const restored = targetLeases.list(T0 + 2).leases;
  assert.deepEqual(
    restored.map((l) => [l.key, l.branch, l.pr]),
    [
      ["issue:188", "issue/188-a", 202],
      ["issue:189", null, null],
    ],
  );
  // A bad branch in a snapshot is refused.
  const bad = structuredClone(snapshot);
  bad.leases[0].branch = "a..b";
  const empty = storage();
  table(empty);
  assert.throws(() => new ChannelBackup(empty, new MessageLog(empty)).restore(bad, "example/links", T0 + 2));
});

test("the chain joins a linked lease to its review slot and merge entry", () => {
  const head = "a".repeat(40);
  const queue = {
    entries: [
      { kind: "review", key: "review:202", state: "active", agent: "rev", pr: 202, head, base: "main", host: "h" },
      { kind: "merge", key: "merge:main", state: "waiting", agent: "m", pr: 202, head, base: "main", branch: "b/1" },
      { kind: "merge", key: "merge:main", state: "waiting", agent: "m", pr: 300, head, base: "main", branch: "b/3" },
      { kind: "merge", key: "bad" },
    ],
  };
  const [byPr, byBranch, none, plain, driver] = withLinks(
    [
      { key: "issue:1", pr: 202, branch: "b/1" },
      { key: "issue:3", branch: "b/3" },
      { key: "issue:4", pr: 999 },
      { key: "issue:5" },
      { key: "file:pr/202", pr: 202 },
    ],
    queue,
  );
  assert.deepEqual(byPr.review_slot, { key: "review:202", state: "active", agent: "rev", pr: 202, head, base: "main" });
  assert.equal(byPr.merge_entry.pr, 202);
  assert.equal(byPr.merge_entry.branch, "b/1");
  assert.equal(byBranch.review_slot, null);
  assert.equal(byBranch.merge_entry.pr, 300);
  assert.deepEqual([none.review_slot, none.merge_entry], [null, null]);
  assert.deepEqual(plain, { key: "issue:5" }, "a lease with no link gets no new field");
  assert.deepEqual([driver.review_slot.key, driver.merge_entry.pr], ["review:202", 202], "a file lease (#425)");
  // A bad queue snapshot gives no chain and no error.
  assert.deepEqual(withLinks([{ key: "issue:1", pr: 1 }], null), [
    { key: "issue:1", pr: 1, review_slot: null, merge_entry: null },
  ]);
  assert.equal(withLinks(undefined, queue), undefined);
});

test("file:pr/<N> conflicts with issue:<N> and pr <N> of another holder, and expires cleanly (#556)", () => {
  const leases = table();
  // issue:<N> blocks file:pr/<N> of another holder, but not issue:<N>0 or file:pr/<N>0.
  assert.equal(leases.take(work({ key: "issue:12", holder: "agent-a" }), T0).status, "taken");
  const heldIssue = leases.take({ key: "file:pr/12", kind: "file", holder: "agent-b", modules: [], pr: 12 }, T0 + 1);
  assert.deepEqual([heldIssue.status, heldIssue.lease.key], ["held", "issue:12"]);
  assert.equal(leases.take({ key: "file:pr/120", kind: "file", holder: "agent-b", modules: [], pr: 120 }, T0 + 1).status, "taken");
  // Once expired, agent-b can take file:pr/12.
  const afterExpiry = leases.take(
    { key: "file:pr/12", kind: "file", holder: "agent-b", modules: [], pr: null },
    T0 + TIMES.ttlMs + 1,
  );
  assert.equal(afterExpiry.status, "taken");
  assert.equal(afterExpiry.expired.length, 2);
  // file:pr/12 of agent-b blocks issue:12 and skips it in next() for agent-a.
  const heldFile = leases.take(work({ key: "issue:12", holder: "agent-a" }), T0 + TIMES.ttlMs + 2);
  assert.deepEqual([heldFile.status, heldFile.lease.key], ["held", "file:pr/12"]);
  const nextOutcome = leases.next(
    { holder: "agent-a", candidates: [{ issue: 12, lane: "bug" }, { issue: 13, lane: "bug" }], limits: {}, used: {}, nonce: "n1" },
    T0 + TIMES.ttlMs + 3,
  );
  assert.equal(nextOutcome.status, "taken");
  assert.equal(nextOutcome.lease.key, "issue:13");
  // A review lock or file lease with pr: 55 blocks file:pr/55 of another holder.
  assert.equal(leases.take({ key: "review", kind: "review", holder: "agent-a", modules: [], pr: 55 }, T0 + TIMES.ttlMs + 4).status, "taken");
  const heldReview = leases.take({ key: "file:pr/55", kind: "file", holder: "agent-b", modules: [], pr: 55 }, T0 + TIMES.ttlMs + 5);
  assert.deepEqual([heldReview.status, heldReview.lease.key], ["held", "review"]);
  assert.equal(leases.release("review", "agent-a", T0 + TIMES.ttlMs + 5).status, "released");
  // Reverse direction: file:pr/99 of agent-a blocks any take or renewal with pr: 99 by agent-b.
  assert.equal(leases.take({ key: "file:pr/99", kind: "file", holder: "agent-a", modules: [], pr: 99 }, T0 + TIMES.ttlMs + 6).status, "taken");
  const heldTakeIssuePr = leases.take(work({ key: "issue:7", holder: "agent-b", pr: 99 }), T0 + TIMES.ttlMs + 7);
  assert.deepEqual([heldTakeIssuePr.status, heldTakeIssuePr.lease.key], ["held", "file:pr/99"]);
  const heldTakeFilePr = leases.take({ key: "file:other", kind: "file", holder: "agent-b", modules: [], pr: 99 }, T0 + TIMES.ttlMs + 7);
  assert.deepEqual([heldTakeFilePr.status, heldTakeFilePr.lease.key], ["held", "file:pr/99"]);
  const heldTakeReviewPr = leases.take({ key: "review", kind: "review", holder: "agent-b", modules: [], pr: 99 }, T0 + TIMES.ttlMs + 7);
  assert.deepEqual([heldTakeReviewPr.status, heldTakeReviewPr.lease.key], ["held", "file:pr/99"]);
  // agent-b takes issue:7 without pr, then tries to renew/link it to pr: 99 -> refused, lease unchanged.
  assert.equal(leases.take(work({ key: "issue:7", holder: "agent-b" }), T0 + TIMES.ttlMs + 8).status, "taken");
  const heldRenewIssuePr = leases.take(work({ key: "issue:7", holder: "agent-b", pr: 99 }), T0 + TIMES.ttlMs + 9);
  assert.deepEqual([heldRenewIssuePr.status, heldRenewIssuePr.lease.key], ["held", "file:pr/99"]);
  const issue7 = leases.list(T0 + TIMES.ttlMs + 10).leases.find((l) => l.key === "issue:7");
  assert.equal(issue7.pr, null);
  assert.equal(issue7.expires_ms, T0 + TIMES.ttlMs + 8 + TIMES.ttlMs);
  // Same holder (agent-a) can take and renew issue:8 with pr: 99 while holding file:pr/99.
  assert.equal(leases.take(work({ key: "issue:8", holder: "agent-a", pr: 99 }), T0 + TIMES.ttlMs + 11).status, "taken");
});
