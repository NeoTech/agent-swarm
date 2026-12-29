// Host snapshots of NeoTech/agent-swarm#364: fixed schema, storage, history, stale marks in presence, console and /metrics; local workerd and an in-memory SQLite database only.
import assert from "node:assert/strict";
import { createHash, randomBytes } from "node:crypto";
import { test } from "node:test";
import { BASE, auth, openStream, startBroker } from "./support/broker.mjs";
import { startTokenBroker, issueToken } from "./support/tokens.mjs";
import { storage } from "./support/sqlite.mjs";
import { HOST_HISTORY, HOST_STALE_MS, HostDesk, hostView, parseSnapshot } from "../dist/host_snapshot.js";

const snapshot = (fields = {}) => ({
  host: "h-1a2b3c4d",
  measured_at: "2026-12-06T10:00:00Z",
  load_1m: 1.5,
  cores: 8,
  memory_free_mb: 4096,
  disk_free_mb: 50_000,
  builds: 1,
  build_limit: 2,
  free_builds: null,
  runner: "idle",
  usage: { tool: "claude", percent: 42, resets_at: "2026-12-06T15:00:00Z", measured_at: "2026-12-06T09:55:00Z" },
  windows: null,
  capacity: "full",
  endpoint: null,
  reply_to: null,
  ...fields,
});
const post = (mf, agent, body, headers = auth(agent)) =>
  mf.dispatchFetch(`${BASE}/host`, {
    method: "POST",
    headers: { ...headers, "Content-Type": "application/json" },
    body: typeof body === "string" ? body : JSON.stringify(body),
  });
const read = async (mf, agent, query = "") => mf.dispatchFetch(`${BASE}/host${query}`, { headers: auth(agent) });

test("schema: an unknown field, free text and a bad value are refused", () => {
  assert.equal(parseSnapshot(snapshot()).ok, true);
  const refused = [
    snapshot({ hostname: "build-box.example.com" }),
    snapshot({ note: "free text" }),
    snapshot({ host: "build-box.example.com" }),
    snapshot({ host: "/home/someone" }),
    snapshot({ host: "" }),
    snapshot({ runner: "busy on job 7" }),
    snapshot({ capacity: "FULL please" }),
    snapshot({ endpoint: "http://10.0.0.5:8000" }),
    snapshot({ load_1m: "1.5" }),
    snapshot({ load_1m: -1 }),
    snapshot({ cores: 0 }),
    snapshot({ cores: 2.5 }),
    snapshot({ builds: -1 }),
    snapshot({ build_limit: 0 }),
    snapshot({ build_limit: "2" }),
    snapshot({ build_limit: "none" }),
    snapshot({ free_builds: -1 }),
    snapshot({ free_builds: 1.5 }),
    snapshot({ free_builds: "2" }),
    snapshot({ free_builds: 1_000_001 }),
    snapshot({ reply_to: 0 }),
    snapshot({ measured_at: "yesterday" }),
    snapshot({ usage: { tool: "claude", percent: 101, resets_at: null, measured_at: "2026-12-06T09:55:00Z" } }),
    snapshot({ usage: { tool: "gpt", percent: 10, resets_at: null, measured_at: "2026-12-06T09:55:00Z" } }),
    snapshot({
      usage: { tool: "claude", percent: 10, resets_at: null, measured_at: "2026-12-06T09:55:00Z", label: "x" },
    }),
    [],
    "text",
    null,
  ];
  for (const value of refused) assert.equal(parseSnapshot(value).ok, false, JSON.stringify(value));
  // Issue #677: the build limit is a number, `off` or `load`.
  for (const limit of [1, "off", "load", null])
    assert.equal(parseSnapshot(snapshot({ build_limit: limit })).value?.build_limit, limit);
  // Issue #679: the free builds are a whole number from 0.
  for (const free of [0, 3, null])
    assert.equal(parseSnapshot(snapshot({ free_builds: free })).value?.free_builds, free);
  // A missing optional field is null; the fixed fields stay.
  const small = parseSnapshot({ host: "h-1", measured_at: "2026-12-06T10:00:00Z", cores: 4 });
  assert.equal(small.ok, true);
  assert.equal(small.value.load_1m, null);
  assert.equal(small.value.usage, null);
  assert.deepEqual(Object.keys(small.value).sort(), Object.keys(snapshot()).sort());
});

test("stale: only the broker clock decides, and the flags use fixed words", () => {
  const T0 = Date.UTC(2026, 11, 6, 10);
  const body = JSON.stringify(snapshot({ load_1m: 20, memory_free_mb: 100, disk_free_mb: 10 }));
  const fresh = hostView("worker-one", body, T0, T0 + HOST_STALE_MS);
  assert.equal(fresh.stale, false);
  assert.deepEqual(fresh.flags, ["overloaded", "low-memory", "low-disk"]);
  const old = hostView("worker-one", body, T0, T0 + HOST_STALE_MS + 1);
  assert.equal(old.stale, true);
  assert.equal(old.flags[0], "stale");
  // A clock rollback gives an age of zero, not a negative age.
  assert.equal(hostView("worker-one", body, T0, T0 - 5000).age_ms, 0);
  const near = hostView(
    "worker-one",
    JSON.stringify(snapshot({ usage: { ...snapshot().usage, percent: 90 } })),
    T0,
    T0,
  );
  assert.deepEqual(near.flags, ["usage-near-limit"]);
});

// Review SHOULD-FIX of #369: the endpoint state uses the words of the #355 record (`up`, `down`); an address never fits.
test("endpoint: only the #355 state words up and down are taken, and the gauge is endpoint_up", () => {
  for (const state of ["up", "down", null]) assert.equal(parseSnapshot(snapshot({ endpoint: state })).ok, true, state);
  for (const bad of ["ok", "UP", "10.0.0.5:8000", "gpu-box.example.com:8000", "down: port closed", true])
    assert.equal(parseSnapshot(snapshot({ endpoint: bad })).ok, false, String(bad));
  const T0 = Date.UTC(2026, 11, 6, 10);
  const desk = new HostDesk(storage());
  desk.store("local-up", parseSnapshot(snapshot({ endpoint: "up" })).value, T0);
  desk.store("local-down", parseSnapshot(snapshot({ endpoint: "down" })).value, T0);
  desk.store("hosted", parseSnapshot(snapshot()).value, T0);
  const gauges = desk.gauges(T0);
  assert.deepEqual(
    ["local-up", "local-down", "hosted"].map((agent) => gauges[agent].endpoint_up),
    [true, false, null],
  );
  assert.equal("endpoint_ok" in gauges.hosted, false);
  assert.equal(desk.read("local-down", T0).snapshot.endpoint, "down");
});

test("free builds: a row from before the field is null, and the gauge has the number (#679)", () => {
  const T0 = Date.UTC(2026, 11, 26, 10);
  const old = snapshot();
  delete old.free_builds;
  assert.equal(hostView("worker-one", JSON.stringify(old), T0, T0).free_builds, null);
  const desk = new HostDesk(storage());
  desk.store("worker-one", parseSnapshot(snapshot({ free_builds: 3 })).value, T0);
  assert.equal(desk.gauges(T0)["worker-one"].free_builds, 3);
});

test("stale: an old snapshot is stale in the read, the groups and the gauges; history is bounded", () => {
  const T0 = Date.UTC(2026, 11, 6, 10);
  const desk = new HostDesk(storage());
  for (let i = 0; i < HOST_HISTORY + 5; i += 1)
    desk.store("worker-one", parseSnapshot(snapshot({ load_1m: i })).value, T0 + i * 1000);
  desk.store("worker-two", parseSnapshot(snapshot({ host: "h-other" })).value, T0);
  const later = T0 + HOST_STALE_MS + 60_000;
  assert.equal(desk.history("worker-one", later).length, HOST_HISTORY);
  assert.equal(desk.history("worker-one", later).at(-1).load_1m, HOST_HISTORY + 4);
  assert.equal(desk.read("worker-one", later).snapshot.stale, true);
  assert.equal(desk.read("worker-one", T0 + 30_000).snapshot.stale, false);
  const gauges = desk.gauges(later);
  assert.equal(gauges["worker-one"].stale, true);
  assert.equal(gauges["worker-one"].host, "h-1a2b3c4d");
  assert.equal(gauges["worker-one"].runner_busy, false);
  assert.equal(gauges["worker-one"].usage_percent, 42);
  assert.deepEqual(
    desk.groups(later).map((group) => [group.host, group.agents.map((a) => a.agent_id)]),
    [
      ["h-1a2b3c4d", ["worker-one"]],
      ["h-other", ["worker-two"]],
    ],
  );
  // A snapshot older than the keep time does not show, also before the clean-up (#691).
  assert.equal(desk.latest(T0 + 25 * 60 * 60 * 1000).size, 0);
  desk.purge(T0 + 25 * 60 * 60 * 1000);
  assert.equal(desk.latest(T0).size, 0);
});

test("an agent stores its own snapshot; presence, the read route and the console show it", async (t) => {
  const password = randomBytes(32).toString("hex");
  const viewer = `viewer:${createHash("sha256").update(password).digest("hex")}`;
  const mf = await startBroker({ bindings: { COOR_WEB_CONSOLE_VIEW: viewer } });
  t.after(() => mf.dispose());
  const health = await (await mf.dispatchFetch("http://localhost/health")).json();
  assert.ok(health.features.includes("host-metrics"));
  const answer = await post(mf, "worker-one", snapshot({ reply_to: 7 }));
  assert.equal(answer.status, 200);
  const stored = (await answer.json()).snapshot;
  assert.equal(stored.agent_id, "worker-one");
  assert.equal(stored.reply_to, 7);
  assert.equal(stored.stale, false);
  // The holder is the agent of the token: the body has no agent field.
  assert.equal((await post(mf, "worker-one", snapshot({ agent_id: "worker-two" }))).status, 400);
  assert.equal((await post(mf, "worker-one", "{not json")).status, 400);
  assert.equal((await post(mf, "worker-one", "x".repeat(4096))).status, 413);
  assert.equal(
    (await mf.dispatchFetch(`${BASE}/host?x=1`, { method: "POST", headers: auth("worker-one") })).status,
    400,
  );
  assert.equal((await mf.dispatchFetch(`${BASE}/host`, { method: "PUT", headers: auth("worker-one") })).status, 405);
  // A later heartbeat snapshot does not hide the poll answer: `answers` keeps it (review of #369).
  assert.equal((await post(mf, "worker-one", snapshot({ disk_free_mb: 2 ** 31 }))).status, 200);
  const one = await (await read(mf, "reader-one", "?agent=worker-one")).json();
  assert.equal(one.snapshot.reply_to, null);
  assert.equal(one.snapshot.disk_free_mb, 2 ** 31);
  assert.deepEqual(
    one.answers.map((answer) => answer.reply_to),
    [7],
  );
  assert.equal(one.history.length, 2);
  assert.equal((await (await read(mf, "reader-one", "?agent=nobody")).json()).snapshot, null);
  assert.equal((await read(mf, "reader-one", "?agent=bad%20id")).status, 400);
  assert.equal((await read(mf, "reader-one", "?other=1")).status, 400);
  const all = await (await read(mf, "reader-one")).json();
  assert.deepEqual(
    all.hosts.map((group) => group.host),
    ["h-1a2b3c4d"],
  );
  const headers = { Authorization: `Basic ${Buffer.from(`viewer:${password}`).toString("base64")}` };
  const view = await (await mf.dispatchFetch(`${BASE.replace("http:", "https:")}/console?after=0`, { headers })).json();
  assert.equal(view.agents.find((a) => a.agent_id === "worker-one").host.host, "h-1a2b3c4d");
  assert.equal(view.hosts[0].agents[0].agent_id, "worker-one");
  assert.equal(view.host_history["worker-one"].length, 2);
  const stream = await openStream(mf, { agent: "worker-one", subscribe: 0 });
  const presence = await (await mf.dispatchFetch(`${BASE}/presence`, { headers: auth("reader-one") })).json();
  stream.close();
  assert.deepEqual(Object.keys(presence.streams[0].host).sort(), ["age_ms", "host", "stale"]);
  assert.equal(presence.streams[0].host.stale, false);
  // A web console login cannot post a snapshot: it is not an agent.
  assert.equal((await post(mf, "worker-one", snapshot(), headers)).status, 403);
});

test("the /metrics gauges and presence carry the host values with the stale mark", async () => {
  const { mf, secret } = await startTokenBroker();
  try {
    const admin = (await issueToken(mf, secret, "admin-agent", "admin")).token;
    const worker = (await issueToken(mf, secret, "worker-agent", "worker")).token;
    const bearer = (token) => ({ Authorization: `Bearer ${token}` });
    assert.equal((await post(mf, "worker-agent", snapshot({ runner: "busy" }), bearer(worker))).status, 200);
    // The admin secret is not an agent: it has no host (review of #369). The edge refuses it; the object checks again.
    assert.equal((await post(mf, "worker-agent", snapshot(), bearer(secret))).status, 401);
    const metrics = await (await mf.dispatchFetch(`${BASE}/metrics`, { headers: bearer(admin) })).json();
    const gauge = metrics.gauges.hosts["worker-agent"];
    assert.equal(gauge.host, "h-1a2b3c4d");
    assert.equal(gauge.stale, false);
    assert.equal(gauge.runner_busy, true);
    assert.equal(gauge.load_1m, 1.5);
    assert.equal(gauge.usage_percent, 42);
    // A metric name never holds the host label: the label is a gauge value only.
    assert.ok(Object.keys(metrics.counters).every((name) => !name.includes("h-1a2b3c4d")));
    // The poll order `metrics` follows the order rule: an admin can send it, a worker cannot.
    const order = (token, nonce) =>
      mf.dispatchFetch(`${BASE}/messages`, {
        method: "POST",
        headers: { ...bearer(token), "Content-Type": "application/json" },
        body: JSON.stringify({
          to: "worker-agent",
          kind: "command",
          command: { cmd: "metrics", args: ["worker-agent"] },
          body: "REQ metrics worker-agent",
          nonce,
        }),
      });
    assert.equal((await order(worker, "poll-worker-0001")).status, 403);
    assert.equal((await order(admin, "poll-admin-00001")).status, 201);
  } finally {
    await mf.dispose();
  }
});

test("privacy: the stored snapshot holds only the fixed fields", async (t) => {
  const mf = await startBroker();
  t.after(() => mf.dispose());
  const token = `coor1.${"a".repeat(16)}.${"B".repeat(43)}`;
  for (const value of [`h-${token}`, "builder.example.com", "C:\\Users\\someone"])
    assert.equal((await post(mf, "worker-one", snapshot({ host: value }))).status, 400, value);
  assert.equal((await post(mf, "worker-one", snapshot())).status, 200);
  const text = JSON.stringify(await (await read(mf, "reader-one", "?agent=worker-one")).json());
  assert.ok(!text.includes("coor1."));
});
