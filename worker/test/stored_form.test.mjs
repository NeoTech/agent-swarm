// Tests of the stored form of a name (issue #639): a lease key and a job name are checked in the message that the broker makes from them, and a record with a message that the log does not store ends as each other record. Local SQLite and workerd; no Cloudflare account is used.
import assert from "node:assert/strict";
import { mkdtemp, readdir, rm } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { DatabaseSync } from "node:sqlite";
import { test } from "node:test";
import { AuditLog } from "../dist/audit.js";
import { ChannelBackup } from "../dist/backup.js";
import { ConsoleDesk } from "../dist/console_desk.js";
import { LeaseDesk } from "../dist/lease_desk.js";
import { MessageLog } from "../dist/log.js";
import { UnstorableText } from "../dist/stored_text.js";
import { isLoginAlias, parseIssueBody } from "../dist/token_rules.js";
import { WorkflowDesk } from "../dist/workflow_desk.js";
import { BASE, auth, heartbeat, listLeases, next, release, replay, send, startBroker, take } from "./support/broker.mjs";
import { checkLease } from "./support/leases.mjs";
import { storage } from "./support/sqlite.mjs";

const MIN = 60_000;
const T0 = Date.UTC(2026, 11, 24, 9, 0, 0);
const TTL = 15 * MIN;
const CHANNEL = "example/test";
const b64 = (text) => Buffer.from(text).toString("base64").replaceAll("=", "");
/** Fixed test texts, not secrets: the log does not take `KEY` in a sentence, or the parts in two fields of one record. */
const PARTS = [b64('".credentials"  '), b64('".runner"')];
const KEY = `file:${PARTS.join(".")}`;
/** A name that the log does not take. It is a fixed test text, not a token. */
const JOB = `ghp_${"a".repeat(24)}`;

function setup() {
  const db = storage();
  const log = new MessageLog(db);
  const desk = new LeaseDesk(db, log, { ttlMs: TTL, reviewLimitMs: 90 * MIN }, new AuditLog(db));
  return { db, log, desk };
}
const file = (key) => ({ key, kind: "file", modules: [], pr: null, branch: null });
const messages = (log, now = T0 + 60 * MIN) => log.replay(0, 100, now).messages;
/** The state of an older broker: it stored the key without this check. */
const older = (db, from, to) => db.sql.exec("UPDATE leases SET key = ? WHERE key = ?", to, from);

test("a lease key is checked in the form in which the end of the lease stores it", () => {
  const { log, desk } = setup();
  assert.throws(() => desk.take(CHANNEL, "agent-a", file(KEY), T0), UnstorableText);
  assert.deepEqual(desk.list(CHANNEL, T0).body.leases, [], "nothing is stored");
  assert.deepEqual(messages(log), []);
  assert.equal(desk.take(CHANNEL, "agent-a", file("file:docs/a.md"), T0).status, 201);
});

test("a stored key that the log does not take in a sentence expires with each other lease", () => {
  const { db, log, desk } = setup();
  desk.take(CHANNEL, "agent-a", file("file:old"), T0);
  desk.take(CHANNEL, "agent-b", file("file:docs/b.md"), T0);
  older(db, "file:old", KEY);
  const sent = desk.expire(T0 + TTL);
  assert.deepEqual(sent.map((m) => [m.lease.op, m.lease.key]).sort(), [["expire", "file:docs/b.md"], ["expire", KEY]].sort());
  const own = sent.find((m) => m.lease.key === KEY);
  assert.equal(own.body, "a lease of agent-a ended (expire)");
  checkLease(own.lease, "expire message");
  assert.equal(sent.find((m) => m.lease.key !== KEY).body, "the lease file:docs/b.md of agent-b expired");
  assert.equal(desk.nextExpiry(), null, "no lease is left, so no alarm repeats");
  assert.deepEqual(messages(log).slice(-2), sent);
});

test("the holder and an admin can release a stored key, and the optional fields never stop the end of a lease", () => {
  const force = { actor: "admin", reason: "the agent stopped", needsReason: false };
  for (const [caller, how] of [["agent-a", null], ["agent-c", force]]) {
    const { db, desk } = setup();
    desk.take(CHANNEL, "agent-a", file("file:old"), T0);
    older(db, "file:old", KEY);
    const answer = desk.release(CHANNEL, caller, KEY, T0 + 1, how);
    assert.equal(answer.status, 200);
    assert.deepEqual([answer.messages.length, answer.messages[0].lease.op], [1, "release"]);
    assert.deepEqual(desk.list(CHANNEL, T0 + 2).body.leases, []);
  }
  // The two parts in two fields of the lease object: the message has the key and the id, without these fields.
  const { db, desk } = setup();
  const issue = { key: "issue:7", kind: "work", modules: [], pr: null, branch: null };
  desk.take(CHANNEL, "agent-a", issue, T0);
  db.sql.exec("UPDATE leases SET modules = ?, branch = ?", JSON.stringify([PARTS[0]]), `x${"/a".repeat(4)}/${b64('  ".runner"  ')}`);
  const [message] = desk.expire(T0 + TTL);
  assert.deepEqual([message.lease.key, message.lease.modules, message.lease.branch], ["issue:7", [], undefined]);
  checkLease(message.lease, "expire message");
});

test("a key with a refused form of its own ends with no message, and the next lease has its message", () => {
  const { db, desk } = setup();
  desk.take(CHANNEL, "agent-a", file("file:old"), T0);
  desk.take(CHANNEL, "agent-b", file("file:docs/b.md"), T0);
  older(db, "file:old", `file:${JOB}`);
  assert.deepEqual(desk.expire(T0 + TTL).map((m) => m.lease.key), ["file:docs/b.md"]);
  assert.equal(desk.nextExpiry(), null);
});

test("a different storage error still keeps the lease", () => {
  const { db, desk } = setup();
  desk.take(CHANNEL, "agent-a", file("file:docs/a.md"), T0);
  db.failOn = "INSERT INTO messages";
  assert.throws(() => desk.expire(T0 + TTL), /storage write failed/);
  assert.equal(desk.nextExpiry(), T0 + TTL);
});

test("a restored backup with a stored key gives a channel that works", () => {
  const source = setup();
  source.desk.take(CHANNEL, "agent-a", file("file:old"), T0);
  // The log of an older broker has the take message with the same key.
  source.db.sql.exec("UPDATE messages SET body = 'took a file', extra = replace(extra, 'file:old', ?)", KEY);
  older(source.db, "file:old", KEY);
  new WorkflowDesk(source.db, source.log);
  const snapshot = new ChannelBackup(source.db, source.log).export(CHANNEL, T0 + 1);
  const target = setup();
  new WorkflowDesk(target.db, target.log);
  new ChannelBackup(target.db, target.log).restore(snapshot, CHANNEL, T0 + 2);
  assert.equal(target.desk.list(CHANNEL, T0 + 3).body.leases[0].key, KEY);
  assert.deepEqual(target.desk.list(CHANNEL, T0 + TTL).body.leases, []);
  assert.equal(target.desk.take(CHANNEL, "agent-b", file("file:docs/b.md"), T0 + TTL).status, 201);
});

const owner = { agent: "worker-one", role: "reader" };
function jobs() {
  const { db, log } = setup();
  log.append({ channel: CHANNEL, from: "worker-one", to: "all", body: "hello", nonce: "n1" }, T0);
  return { db, log, desk: new ConsoleDesk(db, log) };
}

test("a job name is checked in the form of its notice at the start only", async () => {
  const { db, desk } = jobs();
  const change = (body) => desk.status(owner, body, T0);
  assert.throws(() => change({ op: "job_start", name: JOB, limit_min: 5 }), UnstorableText);
  assert.deepEqual(desk.jobViews(T0), []);
  // A job that an older broker stored still takes its progress and its end.
  assert.equal(change({ op: "job_start", name: "old", stall_min: 5 }).status, 200);
  db.sql.exec("UPDATE jobs SET name = ?", JOB);
  assert.equal((await change({ op: "job_progress", name: JOB, age_s: 0 }).json()).applied, true);
  assert.equal((await change({ op: "job_end", name: JOB }).json()).ended, true);
});

test("each stalled job gets its notice, also next to a stored name that the log does not take", () => {
  const { db, desk } = jobs();
  for (const name of ["old", "gate-1"]) desk.status(owner, { op: "job_start", name, limit_min: 5 }, T0);
  db.sql.exec("UPDATE jobs SET name = ? WHERE name = 'old'", JOB);
  const sent = desk.jobNotices(T0 + 6 * MIN);
  assert.deepEqual(sent.map((m) => [m.to, m.event, m.body]).sort(), [
    ["worker-one", "job_stalled", "a job of worker-one is stalled: it ran past its limit of 5 minutes"],
    ["worker-one", "job_stalled", "the job gate-1 of worker-one is stalled: it ran past its limit of 5 minutes"],
  ]);
  assert.equal(desk.nextJobDeadline(), null, "each notice is sent one time");
  assert.deepEqual(desk.jobNotices(T0 + 7 * MIN), []);
});

test("a queue entry with fields that the log does not take together leaves the queue as each other entry", () => {
  const { db, log } = setup();
  const queue = new WorkflowDesk(db, log);
  const caller = { agent: "agent-a", role: "worker", token: null, expires: null, limits: null, actor: "agent-a" };
  const run = (input, now) => queue.run(CHANNEL, { kind: "merge", ...input }, caller, now);
  const head = "a".repeat(40);
  const enqueue = (pr, extra = {}) => ({ op: "enqueue", pr, head, base: "main", ...extra });
  const parts = { base: PARTS[0], branch: b64('  ".runner"  ') };
  assert.throws(() => run(enqueue(1, parts), T0), UnstorableText, "a request is refused and stores nothing");
  assert.deepEqual(run({ op: "list" }, T0).body.entries, []);
  // The entries of a restored backup: one is taken and its time is over, one waits.
  run(enqueue(1), T0);
  run({ op: "next" }, T0);
  run(enqueue(2, { base: "dev" }), T0);
  run(enqueue(3), T0);
  const state = JSON.parse(db.sql.exec("SELECT body FROM workflow_state").toArray()[0].body);
  for (const e of state.entries) if (e.pr !== 2) Object.assign(e, parts, { key: `merge:${parts.base}` });
  db.sql.exec("UPDATE workflow_state SET body = ?", JSON.stringify(state));
  const answer = run({ op: "list" }, T0 + 24 * 60 * MIN);
  assert.deepEqual(answer.body.entries.map((e) => e.pr), [2, 3]);
  const [expired] = answer.messages;
  assert.equal(expired.event, "queue_expired");
  const body = JSON.parse(expired.body);
  assert.deepEqual([body.pr, body.head, body.base, body.branch], [1, head, undefined, undefined]);
  const later = T0 + 24 * 60 * MIN;
  const taken = run({ op: "next", base: parts.base }, later).body;
  assert.equal(taken.pr, 3, "the next entry of the base is served");
  const done = { op: "release", pr: 3, head, base: parts.base, lease_id: taken.lease_id };
  assert.equal(run(done, later).status, 200);
});

test("an agent name that no message can have is refused", () => {
  assert.equal(isLoginAlias(JOB), false);
  assert.equal(isLoginAlias("m5-worker-1"), true);
  assert.equal(parseIssueBody(JSON.stringify({ agent: JOB })).ok, false);
  assert.equal(parseIssueBody(JSON.stringify({ agent: "m5-worker-1" })).ok, true);
});

const status = (mf, body, agent = "m5-worker-1") =>
  mf.dispatchFetch(`${BASE}/status`, {
    method: "POST",
    headers: { ...auth(agent), "Content-Type": "application/json" },
    body: JSON.stringify(body),
  });

test("the routes answer 400 for such a key and such a job name, and the channel works on", async (t) => {
  const mf = await startBroker();
  t.after(() => mf.dispose());
  const refused = await take(mf, "m5-worker-1", { key: KEY, kind: "file" });
  assert.deepEqual([refused.status, refused.body.error.code], [400, "bad_request"]);
  assert.ok(!JSON.stringify(refused.body).includes(PARTS[0]), "the answer does not repeat the text");
  const job = await status(mf, { op: "job_start", name: JOB, limit_min: 5 });
  assert.equal(job.status, 400);
  assert.ok(!(await job.text()).includes(JOB));
  assert.deepEqual((await listLeases(mf, "m5-worker-1")).body.leases, []);
  assert.equal((await take(mf, "m5-worker-1", { key: "issue:1", kind: "work" })).status, 201);
});

/** Change the stored rows of the one channel between two runs of the broker. */
async function changeRows(dir, change) {
  let changed = 0;
  for (const entry of await readdir(dir, { recursive: true })) {
    if (!entry.endsWith(".sqlite")) continue;
    const db = new DatabaseSync(join(dir, entry));
    try {
      const tables = db.prepare("SELECT name FROM sqlite_master WHERE name = 'leases'").all();
      if (tables.length > 0 && db.prepare("SELECT key FROM leases").all().length > 0) {
        change(db);
        changed += 1;
      }
    } finally {
      db.close();
    }
  }
  assert.equal(changed, 1, "one channel has leases");
}

test("a channel with the rows of an older broker works again after the update with no step by a person", async () => {
  const dir = await mkdtemp(join(tmpdir(), "coor-stored-form-"));
  const options = { persist: dir, bindings: { COOR_TEST_LEASE_TTL_MS: "1500" } };
  let mf = await startBroker(options);
  try {
    assert.equal((await take(mf, "m5-worker-1", { key: "file:old", kind: "file" })).status, 201);
    assert.equal((await status(mf, { op: "job_start", name: "old", limit_min: 5 })).status, 200);
    assert.equal((await status(mf, { op: "job_start", name: "gate-1", limit_min: 5 }, "m5-worker-2")).status, 200);
    await mf.dispose();
    await changeRows(dir, (db) => {
      db.prepare("UPDATE leases SET key = ?, expires_ms = ?").run(KEY, Date.now() - 1);
      db.prepare("UPDATE jobs SET started_ms = started_ms - ?").run(6 * MIN);
      db.prepare("UPDATE jobs SET name = ? WHERE name = 'old'").run(JOB);
    });
    mf = await startBroker(options);
    const listed = await listLeases(mf, "m5-worker-3");
    assert.deepEqual([listed.status, listed.body.leases], [200, []]);
    assert.equal((await take(mf, "m5-worker-3", { key: "issue:1", kind: "work" })).status, 201);
    assert.equal((await heartbeat(mf, "m5-worker-3")).status, 200);
    const picked = await next(mf, "m5-worker-3", { candidates: [{ issue: 2, lane: "low" }] });
    assert.equal(picked.status, 201);
    assert.equal((await release(mf, "m5-worker-3", "issue:1")).status, 200);
    assert.equal((await send(mf, { body: "hello" })).status, 201);
    // A status request also sends the notices that are due.
    assert.equal((await status(mf, { state: "session" })).status, 200);
    const log = (await replay(mf)).body.messages;
    assert.equal(log.filter((m) => m.lease?.op === "expire" && m.lease.key === KEY).length, 1);
    const notices = log.filter((m) => m.event === "job_stalled").map((m) => m.to);
    assert.deepEqual(notices.sort(), ["m5-worker-1", "m5-worker-2"]);
  } finally {
    await mf.dispose();
    await rm(dir, { recursive: true, force: true });
  }
});
