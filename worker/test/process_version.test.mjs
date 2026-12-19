// The process version of a channel (NeoTech/agent-swarm#517, docs/protocol.md section 32): monotonic set, one event, a recorded read, and the behind mark. Local Miniflare. No Cloudflare account.
import assert from "node:assert/strict";
import { test } from "node:test";
import { AuditLog } from "../dist/audit.js";
import { MessageLog } from "../dist/log.js";
import { MAX_MISSED_FILES, MAX_PROCESS_CHANGES, ProcessDesk } from "../dist/process_version.js";
import { BASE, auth, openStream, replay, startBroker, take } from "./support/broker.mjs";
import { storage } from "./support/sqlite.mjs";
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
  missed_files: [],
  missed_all: false,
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

test("an agent that missed more than one version gets the files of each of them", async (t) => {
  const mf = await startBroker();
  t.after(() => mf.dispose());
  const set = async (version, files) =>
    assert.equal((await call(mf, "process", "PUT", { ...VALUE, version, files }, "ops:admin")).status, 200);
  const read = async (version, who) => (await call(mf, "process/read", "POST", { version }, who)).json();
  const show = async (who) => (await call(mf, "process", "GET", undefined, who)).json();
  const missed = (view) => [view.process_behind, view.missed_files, view.missed_all];

  await set(1, ["AGENTS.md"]);
  await read(1, "late:worker");
  await set(2, ["docs/process/review.md"]);
  assert.deepEqual(missed(await show("late:worker")), [true, ["docs/process/review.md"], false]);
  await read(2, "prompt:worker");
  await set(5, ["docs/process/testing.md", "AGENTS.md"]);

  const late = await show("late:worker");
  assert.deepEqual(late.files, ["docs/process/testing.md", "AGENTS.md"], "the row is still the last change");
  assert.deepEqual(missed(late), [true, ["docs/process/testing.md", "AGENTS.md", "docs/process/review.md"], false]);
  assert.deepEqual(missed(await show("prompt:worker")), [true, ["docs/process/testing.md", "AGENTS.md"], false]);
  // An agent with no read missed documents that no change names.
  assert.equal((await show("new:worker")).missed_all, true);
  // A read of an earlier version keeps the later changes; the read of the last one clears them.
  assert.deepEqual(missed(await read(2, "late:worker")), [true, ["docs/process/testing.md", "AGENTS.md"], false]);
  assert.deepEqual(missed(await read(5, "late:worker")), [false, [], false]);
});

test("an agent reloads every document when the broker cannot name each missed file", async () => {
  const db = storage();
  const log = new MessageLog(db);
  const audit = new AuditLog(db);
  const desk = new ProcessDesk(db);
  const admin = { agent: "ops", role: "admin", actor: "ops" };
  const worker = (agent) => ({ agent, role: "worker" });
  const set = (version, files) => {
    const value = { version, commit: null, files, summary: "x" };
    assert.equal(desk.set(value, admin, 1000 + version, audit, log, "example/test").response.status, 200);
  };
  set(1, ["first.md"]);
  assert.equal(desk.read({ version: 1 }, worker("one"), 2000).status, 200);
  for (let version = 2; version <= MAX_PROCESS_CHANGES; version++) set(version, [`f${version}.md`]);
  // Version 1 is still kept: the list is complete.
  assert.equal(desk.missed("one").missed_all, false);
  assert.equal(desk.missed("one").missed_files.length, MAX_PROCESS_CHANGES - 1);
  set(MAX_PROCESS_CHANGES + 1, ["last.md"]);
  assert.equal(desk.missed("one").missed_all, true, "version 1 is dropped: the broker cannot prove a complete list");

  // More files than the answer can name.
  const base = MAX_PROCESS_CHANGES + 1;
  assert.equal(desk.read({ version: base }, worker("two"), 3000).status, 200);
  for (let i = 1; i <= 5; i++)
    set(
      base + i,
      Array.from({ length: 64 }, (_, n) => `many/${i}-${n}.md`),
    );
  const many = desk.missed("two");
  assert.deepEqual([many.missed_files.length, many.missed_all], [MAX_MISSED_FILES, true]);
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
    { ...VALUE, files: ["docs//AGENTS.md"] },
    { ...VALUE, files: ["./AGENTS.md"] },
    { ...VALUE, files: ["docs/"] },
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
