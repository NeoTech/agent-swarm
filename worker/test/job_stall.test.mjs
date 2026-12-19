// The stalled job rule of NeoTech/agent-swarm#420: the two triggers (the log stopped growing, over time), the one notice to the owner, the console and presence views; broker clock only. Local SQLite and workerd; no Cloudflare account is used.
import assert from "node:assert/strict";
import { createHash, randomBytes } from "node:crypto";
import { test } from "node:test";
import { ConsoleDesk } from "../dist/console_desk.js";
import { jobView, noticeBody, parseJobInput } from "../dist/job_status.js";
import { MessageLog } from "../dist/log.js";
import { presence } from "../dist/presence.js";
import { BASE, auth, openStream, startBroker } from "./support/broker.mjs";
import { storage } from "./support/sqlite.mjs";
import { issueToken, startTokenBroker } from "./support/tokens.mjs";

const MIN = 60_000;
const T0 = Date.UTC(2026, 11, 17, 9, 0, 0);
const row = (extra) => ({
  owner: "worker-one",
  name: "build-1",
  started_ms: T0,
  stall_min: 20,
  limit_min: null,
  progress_ms: null,
  notified_ms: null,
  ...extra,
});
const view = (extra, minutes) => jobView(row(extra), T0 + minutes * MIN);

test("trigger 1: the log did not grow for the stall limit", () => {
  assert.equal(view({}, 5).stalled, false, "fresh");
  assert.equal(view({}, 20).stalled, false, "exactly at the limit");
  const late = view({}, 20 + 1 / 60_000);
  assert.equal(late.stalled, true, "just over the limit");
  assert.equal(late.reason, "no_growth");
  // A reported growth moves the baseline; an old report never moves it before the start.
  assert.equal(view({ progress_ms: T0 + 30 * MIN }, 45).stalled, false);
  assert.equal(view({ progress_ms: T0 + 30 * MIN }, 51).stalled, true);
  assert.equal(view({ progress_ms: T0 - 60 * MIN }, 5).stalled, false);
  assert.equal(view({ progress_ms: T0 + 30 * MIN }, 45).progress_at, new Date(T0 + 30 * MIN).toISOString());
  // A job with no log has no progress and no no_growth trigger.
  const nolog = view({ stall_min: null, limit_min: 600 }, 300);
  assert.equal(nolog.stalled, false);
  assert.equal(nolog.progress_at, null);
});

test("trigger 2: the job ran past its time limit, also while its log still grows", () => {
  assert.equal(view({ stall_min: null, limit_min: 60 }, 60).stalled, false, "exactly at the limit");
  const over = view({ limit_min: 60, progress_ms: T0 + 59 * MIN }, 61);
  assert.equal(over.stalled, true, "the log grew a minute ago but the limit is past");
  assert.equal(over.reason, "over_time");
  const only = view({ stall_min: null, limit_min: 60 }, 61);
  assert.deepEqual([only.stalled, only.reason], [true, "over_time"]);
  // When both are past, the earlier trigger is the reason.
  assert.equal(view({ stall_min: 20, limit_min: 60 }, 90).reason, "no_growth");
  assert.equal(view({ stall_min: 50, limit_min: 30, progress_ms: T0 + 10 * MIN }, 70).reason, "over_time");
});

test("the notice text names the trigger and has no path", () => {
  assert.equal(
    noticeBody(view({ limit_min: 60 }, 61)),
    "the job build-1 of worker-one is stalled: its log did not grow for 20 minutes",
  );
  assert.equal(
    noticeBody(view({ stall_min: null, limit_min: 60 }, 61)),
    "the job build-1 of worker-one is stalled: it ran past its limit of 60 minutes",
  );
});

test("the job body: start, progress, end and their refusals", () => {
  const ok = (body) => parseJobInput(body);
  assert.equal(parseJobInput({ state: "session" }), null, "a status change is not a job change");
  assert.equal(parseJobInput({ op: "progress", age_s: 1 }), null);
  assert.deepEqual(ok({ op: "job_start", name: "a.b_c-1", stall_min: 20 }).value, {
    op: "job_start",
    name: "a.b_c-1",
    stall_min: 20,
    limit_min: null,
  });
  assert.equal(ok({ op: "job_start", name: "g", limit_min: 1 }).ok, true);
  assert.equal(ok({ op: "job_progress", name: "g", age_s: 0 }).ok, true);
  assert.equal(ok({ op: "job_end", name: "g" }).ok, true);
  for (const bad of [
    { op: "job_start", name: "g" },
    { op: "job_start", name: "g", stall_min: 4 },
    { op: "job_start", name: "g", stall_min: 1441 },
    { op: "job_start", name: "g", stall_min: 5.5 },
    { op: "job_start", name: "g", limit_min: 0 },
    { op: "job_start", name: "g", limit_min: 10081 },
    { op: "job_start", name: "G", limit_min: 5 },
    { op: "job_start", name: "-g", limit_min: 5 },
    { op: "job_start", name: "g".repeat(65), limit_min: 5 },
    { op: "job_start", limit_min: 5 },
    { op: "job_start", name: "g", limit_min: 5, path: "/x" },
    { op: "job_progress", name: "g", age_s: -1 },
    { op: "job_progress", name: "g", age_s: 86401 },
    { op: "job_progress", name: "g" },
    { op: "job_end", name: "g", age_s: 1 },
  ])
    assert.equal(ok(bad).ok, false, JSON.stringify(bad));
});

const caller = { agent: "worker-one", role: "worker" };
function desk() {
  const db = storage();
  const log = new MessageLog(db);
  log.append({ channel: "example/test", from: "worker-one", to: "all", body: "hello", nonce: "n1" }, T0);
  return { db, log, desk: new ConsoleDesk(db, log) };
}
const start = (d, body, now = T0) => d.status(caller, { op: "job_start", ...body }, now);
const notices = (log) => log.replay(0, 100, T0 + 10_000 * MIN).messages.filter((m) => m.event === "job_stalled");

test("one notice to the owner when the job becomes stalled, not one for each tick", async () => {
  const { log, desk: d } = desk();
  assert.equal((await start(d, { name: "gate-1", stall_min: 20, limit_min: 600 })).status, 200);
  assert.deepEqual(d.jobNotices(T0 + 19 * MIN), [], "not stalled yet: no notice");
  const first = d.jobNotices(T0 + 21 * MIN);
  assert.equal(first.length, 1);
  assert.equal(first[0].to, "worker-one", "the notice goes to the owner only");
  assert.equal(first[0].from, "broker");
  assert.equal(first[0].kind, "event");
  assert.equal(first[0].event, "job_stalled");
  assert.match(first[0].body, /gate-1.*log did not grow for 20 minutes/);
  // Each later tick, a status request and the second trigger send nothing more.
  for (const minutes of [22, 30, 120, 601, 700]) assert.deepEqual(d.jobNotices(T0 + minutes * MIN), [], `${minutes}`);
  assert.equal(notices(log).length, 1, "one message in the log");
  // The job still shows as stalled until its owner ends it.
  assert.equal(d.jobViews(T0 + 30 * MIN)[0].stalled, true);
  // A new run of the same name starts again: its own stall gets its own notice.
  await start(d, { name: "gate-1", limit_min: 5 }, T0 + 40 * MIN);
  assert.deepEqual(d.jobNotices(T0 + 44 * MIN), []);
  assert.equal(d.jobNotices(T0 + 46 * MIN).length, 1);
  assert.equal(notices(log).length, 2);
});

test("the over-time notice, the alarm deadline, and an ended job gets none", async () => {
  const { desk: d } = desk();
  assert.equal(d.nextJobDeadline(), null, "no job, no alarm");
  await start(d, { name: "a", limit_min: 60 });
  await start(d, { name: "b", stall_min: 30 });
  assert.equal(d.nextJobDeadline(), T0 + 30 * MIN + 1, "the earliest trigger, one millisecond after it");
  // The log of b grows at 25 minutes: its trigger moves to 55 minutes.
  await d.status(caller, { op: "job_progress", name: "b", age_s: 0 }, T0 + 25 * MIN);
  assert.equal(d.nextJobDeadline(), T0 + 55 * MIN + 1);
  const ended = await (await d.status(caller, { op: "job_end", name: "b" }, T0 + 26 * MIN)).json();
  assert.equal(ended.ended, true);
  assert.equal(d.nextJobDeadline(), T0 + 60 * MIN + 1);
  const over = d.jobNotices(T0 + 61 * MIN);
  assert.equal(over.length, 1);
  assert.match(over[0].body, /job a .*ran past its limit of 60 minutes/);
  assert.equal(d.nextJobDeadline(), null, "a noticed job needs no alarm");
  assert.equal((await (await d.status(caller, { op: "job_end", name: "a" }, T0 + 62 * MIN)).json()).ended, true);
  assert.equal((await (await d.status(caller, { op: "job_end", name: "a" }, T0 + 63 * MIN)).json()).ended, false);
});

test("a progress report applies to a log job only, and an owner sees only its own jobs", async () => {
  const { desk: d } = desk();
  await start(d, { name: "limit-only", limit_min: 60 });
  await start(d, { name: "watched", stall_min: 20 });
  const report = async (name, age_s, who = caller) =>
    (await d.status(who, { op: "job_progress", name, age_s }, T0 + 10 * MIN)).json();
  assert.equal((await report("limit-only", 0)).applied, false);
  assert.equal((await report("watched", 0)).applied, true);
  assert.equal((await report("missing", 0)).applied, false);
  assert.equal((await report("watched", 0, { agent: "worker-two", role: "worker" })).applied, false);
  // An older report cannot move the progress back.
  const before = d.jobViews(T0 + 10 * MIN).find((j) => j.name === "watched").progress_at;
  await d.status(caller, { op: "job_progress", name: "watched", age_s: 300 }, T0 + 10 * MIN);
  assert.equal(d.jobViews(T0 + 10 * MIN).find((j) => j.name === "watched").progress_at, before);
  const other = await (await start(d, { name: "watched", stall_min: 5 }, T0 + 11 * MIN)).json();
  assert.equal(other.job.progress_at, new Date(T0 + 11 * MIN).toISOString(), "a new start resets the progress");
});

test("an agent has at most 32 running jobs", async () => {
  const { desk: d } = desk();
  for (let i = 0; i < 32; i++) assert.equal((await start(d, { name: `j${i}`, limit_min: 5 })).status, 200);
  assert.equal((await start(d, { name: "j32", limit_min: 5 })).status, 413);
  assert.equal((await start(d, { name: "j0", limit_min: 6 })).status, 200, "a restart is not a new job");
  assert.equal((await d.status(caller, { op: "job_start", name: "BAD" }, T0)).status, 400);
});

test("the presence route shows the stalled job with its trigger", async () => {
  const { desk: d } = desk();
  await start(d, { name: "gate-1", limit_min: 10 });
  const now = T0 + 11 * MIN;
  const body = await presence([], now, undefined, undefined, undefined, undefined, undefined, undefined, undefined, () =>
    d.jobViews(now),
  ).json();
  assert.equal(body.jobs.length, 1);
  assert.deepEqual([body.jobs[0].owner, body.jobs[0].stalled, body.jobs[0].reason], ["worker-one", true, "over_time"]);
  const none = await presence([], now).json();
  assert.deepEqual(none.jobs, [], "no job: an empty list");
});

const post = (mf, agent, body) =>
  mf.dispatchFetch(`${BASE}/status`, {
    method: "POST",
    headers: { ...auth(agent), "Content-Type": "application/json" },
    body: JSON.stringify(body),
  });

test("a job name with the admin secret is refused and reaches no log, presence answer or console line", async (t) => {
  // Hex in lower case fits the name rule, so only the secret check can refuse it.
  const secret = randomBytes(32).toString("hex");
  const broker = await startTokenBroker({ secret });
  t.after(() => broker.mf.dispose());
  const { token } = await issueToken(broker.mf, secret, "worker-one", "worker");
  const headers = { Authorization: `Bearer ${token}`, "Content-Type": "application/json" };
  const change = (body) =>
    broker.mf.dispatchFetch(`${BASE}/status`, { method: "POST", headers, body: JSON.stringify(body) });
  for (const body of [
    { op: "job_start", name: secret, limit_min: 5 },
    { op: "job_progress", name: secret, age_s: 0 },
    { op: "job_end", name: secret },
  ]) {
    const refused = await change(body);
    assert.equal(refused.status, 400, body.op);
    assert.ok(!(await refused.text()).includes(secret), "the refusal does not repeat the secret");
  }
  assert.equal((await change({ op: "job_start", name: "gate-1", limit_min: 5 })).status, 200);
  const who = await (await broker.mf.dispatchFetch(`${BASE}/presence`, { headers })).json();
  assert.deepEqual(
    who.jobs.map((job) => job.name),
    ["gate-1"],
  );
  assert.ok(!broker.console().includes(secret));
});

const password = randomBytes(32).toString("hex");
const viewer = `viewer:${createHash("sha256").update(password).digest("hex")}`;

test("the status route takes job changes; the console shows the jobs of each agent", async (t) => {
  const mf = await startBroker({ bindings: { COOR_WEB_CONSOLE_VIEW: viewer } });
  t.after(() => mf.dispose());
  await openStream(mf, { agent: "worker-one" });
  const started = await post(mf, "worker-one", { op: "job_start", name: "gate-1", stall_min: 20, limit_min: 60 });
  assert.equal(started.status, 200);
  assert.equal((await started.json()).job.stalled, false);
  assert.equal((await post(mf, "worker-one", { op: "job_start", name: "gate-1" })).status, 400, "a job needs a trigger");
  assert.equal((await post(mf, "worker-one", { op: "job_progress", name: "gate-1", age_s: 0 })).status, 200);
  const headers = { Authorization: `Basic ${Buffer.from(`viewer:${password}`).toString("base64")}` };
  const snapshot = await (await mf.dispatchFetch(`${BASE.replace("http:", "https:")}/console?after=0`, { headers })).json();
  const agent = snapshot.agents.find((a) => a.agent_id === "worker-one");
  assert.deepEqual(agent.jobs.map((j) => [j.name, j.stalled]), [["gate-1", false]]);
  const who = await (await mf.dispatchFetch(`${BASE}/presence`, { headers: auth("worker-one") })).json();
  assert.equal(who.jobs.length, 1);
  assert.equal((await (await post(mf, "worker-one", { op: "job_end", name: "gate-1" })).json()).ended, true);
  const after = await (await mf.dispatchFetch(`${BASE}/presence`, { headers: auth("worker-one") })).json();
  assert.deepEqual(after.jobs, []);
});
