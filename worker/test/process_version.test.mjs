// The process version of a channel (NeoTech/agent-swarm#517, docs/protocol.md section 32): monotonic set, one event, a recorded read, and the behind mark. Local Miniflare. No Cloudflare account.
import assert from "node:assert/strict";
import { test } from "node:test";
import { BASE, auth, openStream, replay, startBroker, take } from "./support/broker.mjs";
import { fakeToken } from "./support/tokens.mjs";
import { browser } from "./helpers/web_console_browser.mjs";

const VALUE = {
  version: 1,
  commit: "abcdef1",
  files: ["AGENTS.md", "docs/process/review.md"],
  summary: "Review law: one more row.",
};

function call(mf, path, method = "GET", body, who = "alpha:admin") {
  return mf.dispatchFetch(`${BASE}/${path}`, {
    method,
    headers: { ...auth(who), ...(body === undefined ? {} : { "Content-Type": "application/json" }) },
    ...(body === undefined ? {} : { body: JSON.stringify(body) }),
  });
}

const EMPTY = {
  version: null,
  commit: null,
  files: [],
  summary: "",
  set_at: null,
  process_read: null,
  process_behind: false,
  process_version: null,
};

test("a privileged caller sets a higher version, one event, and each agent records its own read", async (t) => {
  const mf = await startBroker();
  t.after(() => mf.dispose());
  for (const role of ["reader", "worker", "coordinator", "channel-admin", "admin"]) {
    const answer = await call(mf, "process", "GET", undefined, `look:${role}`);
    assert.equal(answer.status, 200, role);
    assert.equal(answer.headers.get("Cache-Control"), "no-store");
    assert.deepEqual(await answer.json(), EMPTY);
  }
  for (const role of ["reader", "sender", "worker"])
    assert.equal((await call(mf, "process", "PUT", VALUE, `nope:${role}`)).status, 403, role);
  assert.equal((await call(mf, "process", "PUT", VALUE, "ops:channel-admin")).status, 200);
  const same = await (await call(mf, "process", "PUT", VALUE, "ops:channel-admin")).json();
  assert.equal(same.changed, false);
  assert.equal((await call(mf, "process", "PUT", { ...VALUE, summary: "other text" }, "ops:admin")).status, 409);
  const next = await call(mf, "process", "PUT", { ...VALUE, version: 2, summary: "A second row." }, "ops:admin");
  assert.equal(next.status, 200);
  assert.equal((await next.json()).changed, true);

  // A worker that holds coordinator:main can set the next version. Its token role stays worker.
  const won = await take(mf, "lead:worker", { key: "coordinator:main", kind: "coordinator", modules: [] });
  assert.equal(won.status, 201, JSON.stringify(won.body));
  assert.equal(
    (await call(mf, "process", "PUT", { ...VALUE, version: 3, summary: "The holder set it." }, "lead:worker")).status,
    200,
  );

  const reader = await (await call(mf, "process", "GET", undefined, "beta:reader")).json();
  assert.equal(reader.version, 3);
  assert.equal(reader.process_behind, true);
  assert.equal(reader.process_read, null);
  assert.equal((await call(mf, "process/read", "POST", { version: 4 }, "beta:reader")).status, 409);
  const read = await (await call(mf, "process/read", "POST", { version: 3 }, "beta:reader")).json();
  assert.equal(read.process_read, 3);
  assert.equal(read.process_behind, false);
  const other = await (await call(mf, "process", "GET", undefined, "gamma:worker")).json();
  assert.equal(other.process_behind, true);

  const log = await replay(mf, "", { agent: "beta:reader" });
  const events = log.body.messages.filter((m) => m.kind === "event" && m.event === "process_version");
  assert.deepEqual(
    events.map((m) => JSON.parse(m.body).version),
    [1, 2, 3],
  );
  assert.ok(events.every((m) => m.from === "broker" && m.to === "all"));

  const stream = await openStream(mf, { agent: "gamma:worker" });
  t.after(() => stream.close());
  const presence = await (await call(mf, "presence", "GET", undefined, "beta:reader")).json();
  const row = presence.streams.find((item) => item.agent_id === "gamma");
  assert.equal(row.process_behind, true);
  assert.equal(row.process_version, 3);
  assert.equal(row.process_read, null);

  const audit = await (await call(mf, "audit", "GET", undefined, "ops:admin")).json();
  assert.deepEqual(
    audit.entries.filter((e) => e.what === "process_set").map((e) => e.why),
    ["version 3", "version 2", "version 1"],
  );
});

test("the broker refuses a bad process body and a body that holds a token", async (t) => {
  const mf = await startBroker();
  t.after(() => mf.dispose());
  for (const body of [
    {},
    { version: 1 },
    { ...VALUE, extra: 1 },
    { ...VALUE, version: 0 },
    { ...VALUE, version: 1.5 },
    { ...VALUE, commit: "ABC" },
    { ...VALUE, files: ["../AGENTS.md"] },
    { ...VALUE, files: ["/AGENTS.md"] },
    { ...VALUE, files: ["AGENTS.md", "AGENTS.md"] },
    { ...VALUE, summary: "line\nbreak" },
    { ...VALUE, summary: `token ${fakeToken()}` },
  ])
    assert.equal((await call(mf, "process", "PUT", body)).status, 400, JSON.stringify(body).slice(0, 80));
  const bad = await mf.dispatchFetch(`${BASE}/process`, {
    method: "PUT",
    headers: { ...auth("ops:admin"), "Content-Type": "application/json" },
    body: "{not json",
  });
  assert.equal(bad.status, 400);
  assert.equal((await call(mf, "process", "POST", VALUE)).status, 405);
  assert.equal((await mf.dispatchFetch(`${BASE}/process?x=1`, { headers: auth("ops:admin") })).status, 400);
  assert.equal((await call(mf, "process/read", "POST", {})).status, 400);
  assert.equal((await call(mf, "process/read", "POST", { version: 1 })).status, 409);
});

test("the console marks an agent whose process read is behind", async () => {
  const ui = await browser({
    channels: ["example/repo"],
    snapshot: async () => ({
      ok: true,
      json: async () => ({
        agents: [
          { agent_id: "behind", role: "worker", client_version: "0.1.18", process_behind: true, process_read: 2, process_version: 3 },
          { agent_id: "current", role: "worker", client_version: "0.1.18", process_behind: false, process_read: 3, process_version: 3 },
        ],
        leases: [],
        messages: [],
        last_seq: 0,
        broker: { version: "0.1.18", latest_release: "0.1.18" },
      }),
    }),
  });
  const rows = ui.el("fleet").children;
  assert.match(rows[0].children.at(-1).textContent, /rules/);
  assert.match(rows[0].children.at(-1).children[0].title, /read 2/);
  assert.equal(rows[1].children.at(-1).textContent, "");
});
