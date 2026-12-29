// The values that the channel keeps in memory against the old statements, the clean-up times and the change of an older store (NeoTech/agent-swarm#691); node:sqlite with a test clock.

import assert from "node:assert/strict";
import { test } from "node:test";
import { ConsoleDesk, TIDY_MS } from "../dist/console_desk.js";
import { HOST_KEEP_MS } from "../dist/host_snapshot.js";
import { LeaseCycles } from "../dist/lease_churn.js";
import { LeaseTable } from "../dist/lease_table.js";
import { MessageLog } from "../dist/log.js";
import { RETENTION_MS } from "../dist/protocol.js";
import { TokenTable } from "../dist/token_table.js";
import { WorkflowDesk } from "../dist/workflow_desk.js";
import { oldActivity, oldEvents, oldHistory, oldHosts, oldTimes, oldUnread } from "./support/old_reads.mjs";
import { hostBody } from "./support/rows_store.mjs";
import { prng, storage } from "./support/sqlite.mjs";

const NOW = Date.UTC(2026, 11, 29);
const HOUR = 3_600_000;

function fixture(store = storage()) {
  const log = new MessageLog(store);
  new TokenTable(store);
  new LeaseTable(store, { ttlMs: 1, reviewLimitMs: 1 }, () => "id");
  new WorkflowDesk(store, log);
  return { store, log, desk: new ConsoleDesk(store, log) };
}
const plain = (rows) => rows.map((row) => ({ ...row }));

test("random messages, receipts, groups, host posts and clean-ups give the counts of the old statements", async () => {
  const random = prng(691);
  const pick = (list) => list[Math.floor(random() * list.length)];
  const agents = ["agent-a", "agent-b", "agent-c", "agent-d"];
  const { store, log, desk } = fixture();
  const run = (query, ...values) => plain(store.sql.exec(query, ...values).toArray());
  let now = NOW,
    more = 0,
    deleted = 0;
  for (const agent of agents) desk.seen(agent, "worker", now, "connect");
  for (let step = 0; step < 250; step++) {
    // The retention passes several times in the run.
    now += Math.floor(random() * (random() < 0.4 ? 8 * HOUR : TIDY_MS / 2));
    // Now and then more new messages than the desk reads one by one, and one sender for most of them.
    const burst = step % 97 === 96 ? 1100 : Math.floor(random() * 12);
    const loud = pick(agents);
    for (let i = 0; i < burst; i++)
      log.append(
        {
          channel: "example/repo",
          from: random() < 0.7 ? loud : pick(agents),
          to: pick(["all", "all", ...agents, "group:one", "group:two"]),
          body: "text",
          nonce: null,
          kind: random() < 0.3 ? "event" : "msg",
          event: "test",
        },
        now,
      );
    const agent = pick(agents);
    desk.seen(agent, "worker", now, pick([undefined, "message", "disconnect"]));
    if (random() < 0.5) desk.hosts.store(agent, hostBody(1, now), now);
    if (random() < 0.3) {
      const caller = { agent, role: "worker", token: null, expires: null, limits: null, actor: agent };
      const query = new URLSearchParams(random() < 0.5 ? [["group", pick(["one", "two"])]] : []);
      const { through } = await desk.inbox(caller, query, null, now).json();
      if (random() < 0.5) assert.equal(desk.inbox(caller, query, { through }, now).status, 200);
    }
    const answer = desk.snapshot(0, [], now);
    // The old broker ran the clean-up here. The answer must not show that it did not run.
    deleted += run("SELECT COUNT(*) AS n FROM host_snapshots WHERE at < ?", now - HOST_KEEP_MS)[0].n;
    store.sql.exec("DELETE FROM host_snapshots WHERE at < ?", now - HOST_KEEP_MS);
    store.sql.exec("DELETE FROM console_activity WHERE ts < ?", now - RETENTION_MS);
    for (const row of answer.agents) {
      const { unread, unread_more } = row;
      if (unread_more) more += 1;
      assert.deepEqual({ unread, unread_more }, await oldUnread(run, row.agent_id), `step ${step}: ${row.agent_id}`);
      assert.deepEqual(row.events, oldEvents(run, row.agent_id), `step ${step}`);
    }
    assert.deepEqual(answer.activity, oldActivity(run), `step ${step}`);
    assert.deepEqual(
      [...desk.activity.times(now)]
        .map(([name, ts]) => ({ agent: name, ts }))
        .sort((a, b) => (a.agent < b.agent ? -1 : 1)),
      oldTimes(run),
      `step ${step}`,
    );
    const hosts = oldHosts(run);
    assert.deepEqual(
      Object.keys(answer.host_history),
      hosts.map((row) => row.agent),
      `step ${step}`,
    );
    for (const { agent: name } of hosts)
      assert.deepEqual(answer.host_history[name], await oldHistory(run, name), `step ${step}: ${name}`);
  }
  assert.ok(more > 0 && deleted > 0 && log.purgedThrough() > 0, "the run did not reach each case");
});

test("a read runs the clean-up at most once in five minutes, and an old row does not show before it", () => {
  const { store, desk } = fixture();
  const kept = () => store.sql.exec("SELECT COUNT(*) AS n FROM host_snapshots").toArray()[0].n;
  desk.seen("agent-a", "worker", NOW, "connect");
  desk.hosts.store("agent-a", hostBody(1, NOW), NOW);
  desk.statuses.serve("agent-a", { state: "session" }, NOW);
  const end = NOW + HOST_KEEP_MS;
  assert.equal(desk.snapshot(0, [], end).hosts.length, 1);
  const late = desk.snapshot(0, [], end + 1);
  assert.equal(kept(), 1, "the clean-up ran again");
  assert.deepEqual([late.hosts, late.host_history, late.agents[0].host], [[], {}, null]);
  assert.deepEqual(desk.hosts.read("agent-a", end + 1), { snapshot: null, history: [], answers: [] });
  desk.snapshot(0, [], end + TIDY_MS);
  assert.equal(kept(), 0, "the clean-up did not run");
  // A broker clock that went back runs the clean-up, so a time in the future cannot stop it.
  desk.hosts.store("agent-a", hostBody(1, NOW), NOW - 2 * HOST_KEEP_MS);
  desk.tidy(NOW);
  assert.equal(kept(), 0);
});

test("an agent and an event at the retention time go at once, and the alarm time follows the oldest row", () => {
  const { desk } = fixture();
  assert.equal(desk.nextExpiry(), null);
  desk.seen("agent-old", "worker", NOW, "connect");
  assert.equal(desk.nextExpiry(), NOW + RETENTION_MS + 1);
  desk.seen("agent-new", "worker", NOW + HOUR, "connect");
  assert.equal(desk.nextExpiry(), NOW + RETENTION_MS + 1);
  const names = (now) => desk.snapshot(0, [], now).agents.map((row) => row.agent_id);
  assert.deepEqual(names(NOW + RETENTION_MS), ["agent-new", "agent-old"]);
  assert.deepEqual(names(NOW + RETENTION_MS + 1), ["agent-new"]);
  assert.equal(desk.nextExpiry(), NOW + HOUR + RETENTION_MS + 1);
});

test("the retention takes an unread message out of the count in memory", () => {
  const { log, desk } = fixture();
  const day = (n) => NOW + n * 24 * HOUR;
  const message = { channel: "example/repo", from: "agent-b", to: "agent-a", body: "text", nonce: null };
  const unread = (now) => desk.snapshot(0, [], now).agents[0].unread;
  for (const n of [0, 0, 10]) log.append(message, day(n));
  desk.seen("agent-a", "worker", day(10));
  assert.equal(unread(day(10)), 3);
  assert.equal(unread(day(15)), 1);
});

test("an old status, job and preflight result do not show before the clean-up", () => {
  const { store, desk } = fixture();
  const caller = { agent: "agent-a", role: "worker", token: null, expires: null, limits: null, actor: "agent-a" };
  desk.statuses.serve("agent-a", { state: "session" }, NOW);
  desk.jobs.serve("agent-a", { op: "job_start", name: "build-1", stall_min: 20, limit_min: null }, NOW);
  desk.preflight.serve("POST", { result: "ready", level: "full" }, caller, NOW, undefined, null);
  // The agent itself is newer, so its own time does not start the clean-up.
  desk.seen("agent-a", "worker", NOW + HOUR);
  const shown = (now) => {
    const { status, jobs, preflight } = desk.snapshot(0, [], now).agents[0];
    return { status: status !== null, job: jobs.length === 1, preflight: preflight !== null };
  };
  assert.deepEqual(shown(NOW + RETENTION_MS), { status: true, job: true, preflight: true });
  assert.deepEqual(shown(NOW + RETENTION_MS + 1), { status: false, job: false, preflight: false });
  for (const name of ["agent_status", "jobs", "preflight_status"])
    assert.equal(store.sql.exec(`SELECT * FROM ${name}`).toArray().length, 1, `${name}: the clean-up ran`);
});

test("an event that is not stored is not in memory", () => {
  const { store, desk } = fixture();
  desk.seen("agent-a", "worker", NOW, "connect");
  assert.equal(desk.activity.newest(100, NOW).length, 1);
  store.failOn = "DELETE FROM console_activity WHERE seq";
  assert.throws(() => desk.seen("agent-a", "worker", NOW + 1, "message"));
  assert.deepEqual(desk.activity.newest(100, NOW + 1), [{ seq: 1, agent: "agent-a", event: "connect", ts: NOW }]);
  for (let i = 0; i < 1005; i++) desk.seen("agent-a", "worker", NOW + 2, "message");
  const seqs = desk.activity.newest(5000, NOW + 2).map((event) => event.seq);
  assert.deepEqual([seqs.length, seqs[0], seqs.at(-1)], [1000, 1006, 7]);
});

test("the store of an older broker keeps each row and gets the new indexes", () => {
  const store = storage();
  const log = new MessageLog(store);
  // The two indexes and the tables that the older broker had.
  store.sql.exec("CREATE INDEX messages_recipient ON messages (recipient, seq)");
  store.sql.exec(
    "CREATE TABLE lease_cycles (key TEXT NOT NULL, holder TEXT NOT NULL, taken_ms INTEGER NOT NULL, released_ms INTEGER NOT NULL, reason TEXT)",
  );
  store.sql.exec("INSERT INTO lease_cycles VALUES ('issue:1', 'agent-a', 1, 2, NULL)");
  const message = { channel: "example/repo", from: "agent-b", body: "text", nonce: null };
  for (const to of ["agent-a", "all", "agent-a"]) log.append({ ...message, to }, NOW);
  log.append({ ...message, to: "all", kind: "event", event: "test" }, NOW);
  const all = () =>
    ["messages", "meta", "lease_cycles"].map((name) => plain(store.sql.exec(`SELECT * FROM ${name}`).toArray()));
  const before = all();
  const { desk } = fixture(store);
  new LeaseCycles(store);
  assert.deepEqual(all(), before);
  const indexes = () =>
    store.sql
      .exec("SELECT name FROM sqlite_master WHERE type = 'index' AND name LIKE '%\\_%' ESCAPE '\\'")
      .toArray()
      .map((row) => row.name);
  assert.ok(indexes().includes("messages_unread") && indexes().includes("lease_cycles_released"));
  assert.ok(!indexes().includes("messages_recipient"));
  desk.seen("agent-a", "worker", NOW);
  assert.equal(desk.snapshot(0, [], NOW).agents[0].unread, 3);
  // A rollback: the older broker makes its index again and writes. The newer one then counts right.
  store.sql.exec("CREATE INDEX IF NOT EXISTS messages_recipient ON messages (recipient, seq)");
  log.append({ ...message, to: "agent-a" }, NOW);
  assert.equal(fixture(store).desk.snapshot(0, [], NOW).agents[0].unread, 4);
  assert.ok(!indexes().includes("messages_recipient"));
});
