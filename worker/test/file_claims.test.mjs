// Tests of the one text form of a file key and of the build slots on the lease routes (NeoTech/agent-swarm#657; docs/protocol.md, sections 7 and 30); local SQLite with a test clock, and workerd. No Cloudflare account is used.
import assert from "node:assert/strict";
import { mkdtemp, readdir, rm } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { DatabaseSync } from "node:sqlite";
import { after, before, test } from "node:test";
import { AuditLog } from "../dist/audit.js";
import { BuildLimits } from "../dist/build_limit.js";
import { BuildQueue } from "../dist/build_queue.js";
import { buildRelease, buildTake } from "../dist/build_slots.js";
import { keyForm, newKeyProblem } from "../dist/file_key.js";
import { LeaseDesk } from "../dist/lease_desk.js";
import { overlappingModules } from "../dist/lease_rules.js";
import { LeaseTable } from "../dist/lease_table.js";
import { MessageLog } from "../dist/log.js";
import { auth, heartbeat, listLeases, release, startBroker, take } from "./support/broker.mjs";
import { storage } from "./support/sqlite.mjs";

const MIN = 60_000;
const T0 = Date.UTC(2026, 11, 25, 9, 0, 0);
const TIMES = { ttlMs: 15 * MIN, reviewLimitMs: 90 * MIN };
const CHANNEL = "example/claims";
const NFC = "file:docs/\u00e9t\u00e9.md";
const NFD = NFC.normalize("NFD");
const file = (key) => ({ key, kind: "file" });

let mf;
let count = 0;
before(async () => {
  mf = await startBroker();
});
after(() => mf.dispose());
const channel = () => `http://localhost/v1/channels/NeoTech/claims-${++count}`;

/** A desk with the rows that a broker of an older version stored: [key, holder, minute of the take]. */
function setup(rows = []) {
  const db = storage();
  const desk = new LeaseDesk(db, new MessageLog(db), TIMES, new AuditLog(db));
  rows.forEach(([key, holder, minute], n) =>
    db.sql.exec(
      "INSERT INTO leases (key, kind, holder, lease_id, modules, taken_ms, expires_ms) VALUES (?, 'file', ?, ?, '[]', ?, ?)",
      key,
      holder,
      `old-lease-id-${n}`,
      T0 + minute * MIN,
      T0 + (minute + 15) * MIN,
    ),
  );
  return { db, desk };
}

test("a new file key has one text form", async () => {
  const base = channel();
  const other = [
    NFD,
    "file:docs/a.md ",
    "file:docs /a.md",
    "file: docs/a.md",
    "file:docs/a.md\u00a0",
    "file:docs/a\u200b.md",
    "file:docs/\ufeffa.md",
    "file:docs/a\u202e.md",
    "file:pr/012",
    "file:PR/12",
    "file:pr/0",
  ];
  for (const key of other) {
    const answer = await take(mf, "agent-a", file(key), { base });
    assert.deepEqual([answer.status, answer.body.error?.code], [400, "bad_request"], JSON.stringify(key));
  }
  assert.deepEqual((await listLeases(mf, "agent-a", { base })).body.leases, []);
  const good = [
    NFC,
    "file:docs/a b.md",
    "file:pr/12",
    "file:pr/notes.md",
    "file:build/Dockerfile",
    "file:\u65e5\u672c.md",
  ];
  for (const key of good) assert.equal((await take(mf, "agent-a", file(key), { base })).status, 201, key);
  assert.ok(newKeyProblem(NFD).includes(NFC), "the refusal names the key to use");
});

test("two agents cannot hold one file with two letter cases", async () => {
  const base = channel();
  assert.equal((await take(mf, "agent-a", file("file:README.md"), { base })).status, 201);
  const second = await take(mf, "agent-b", file("file:readme.md"), { base });
  assert.deepEqual([second.status, second.body.error?.code], [409, "lease_held"]);
  assert.equal(second.body.lease.key, "file:README.md");
  assert.equal((await take(mf, "agent-a", file("file:README.md"), { base })).status, 200, "a renewal");
  assert.equal((await release(mf, "agent-a", "file:README.md", { base })).status, 200);
  assert.equal((await take(mf, "agent-b", file("file:readme.md"), { base })).status, 201);
});

test("the comparison of keys and of module paths", () => {
  assert.equal(keyForm(NFD), keyForm(NFC));
  assert.equal(keyForm("file:PR/0012"), "file:pr/12");
  assert.equal(keyForm("file:a\u00a0b\u200b/C "), "file:a b/c");
  assert.equal(keyForm("issue:7"), "issue:7");
  assert.notEqual(keyForm("file:a/b"), keyForm("file:a/bc"));
  assert.deepEqual(overlappingModules(["Crates/Post"], ["crates/post/src"]), ["Crates/Post"]);
  assert.deepEqual(overlappingModules(["crates/post"], ["crates/postfix"]), []);
});

test("the comparison uses a full case fold (#659)", () => {
  const same = [
    ["stra\u00dfe", "STRASSE", "STRA\u1e9eE"],
    ["\u03bf\u03b4\u03cc\u03c2.md", "\u039f\u0394\u038c\u03a3.md", "\u03bf\u03b4\u03cc\u03c3.md"],
    ["\u017fet", "set", "SET"],
    ["\ufb01le", "FILE"],
    ["e\u200d\u0301", "\u00c9"],
  ];
  for (const [first, ...others] of same)
    for (const other of others) assert.equal(keyForm(`file:${other}`), keyForm(`file:${first}`), other);
  assert.notEqual(keyForm("file:\u0131"), keyForm("file:i"), "the dotless i is a different letter");
  const wrong = [];
  for (let code = 0x21; code <= 0x1ffff; code += 1) {
    if ((code >= 0xd800 && code <= 0xdfff) || code === 0x131) continue;
    const c = String.fromCodePoint(code);
    const forms = [c, c.toLowerCase(), c.toUpperCase()].map((text) => keyForm(`file:x${text}x`));
    if (new Set(forms).size > 1) wrong.push(code.toString(16));
  }
  assert.deepEqual(wrong, []);
});

test("the refusal says that a file name with a joiner or a variation selector has no key (#659)", () => {
  for (const c of ["\u200d", "\ufe0f"]) assert.match(newKeyProblem(`file:docs/a${c}b.md`), /can have no key/);
});

test("a heartbeat reads the file keys one time, whatever the number of leases (#659)", () => {
  for (const count of [0, 1, 40]) {
    const rows = Array.from({ length: count }, (_, n) => [`file:own/${n}`, "agent-a", 1]);
    const { db, desk } = setup([...rows, ["file:other", "agent-b", 1], ["file:OWN/0", "agent-c", 0]]);
    const exec = db.sql.exec;
    let reads = 0;
    db.sql.exec = (query, ...bindings) => {
      if (query.includes("LIKE 'file:%'")) reads += 1;
      return exec(query, ...bindings);
    };
    desk.heartbeat(CHANNEL, "agent-a", T0 + 5 * MIN);
    assert.equal(reads, Math.min(count, 1), `${count} leases`);
    const ends = new Map(exec("SELECT key, expires_ms FROM leases").toArray().map((r) => [r.key, r.expires_ms]));
    for (const [key] of rows)
      assert.equal(ends.get(key), T0 + (key === "file:own/0" ? 16 : 20) * MIN, `${key}: only the older lease stops it`);
  }
});

test("stored leases of one file: the first one stays, the other one ends, with no step by a person", () => {
  const pairs = [
    [NFC, NFD],
    [NFD, NFC],
    ["file:README.md", "file:readme.md "],
    ["file:pr/012", "file:pr/12"],
  ];
  for (const [first, second] of pairs) {
    const rows = [
      [first, "agent-a", 0],
      [second, "agent-b", 1],
    ];
    const { db, desk } = setup(rows);
    for (const minute of [5, 10, 15]) {
      desk.heartbeat(CHANNEL, "agent-a", T0 + minute * MIN);
      desk.heartbeat(CHANNEL, "agent-b", T0 + minute * MIN);
    }
    const live = desk.list(CHANNEL, T0 + 16 * MIN).body.leases;
    assert.deepEqual(
      live.map((l) => [l.key, l.holder]),
      [[first, "agent-a"]],
      JSON.stringify(second),
    );
    assert.equal(desk.release(CHANNEL, "agent-a", first, T0 + 17 * MIN).status, 200, "the key as it is stored");
    assert.equal(db.sql.exec("SELECT * FROM leases").toArray().length, 0);
  }
});

test("a stored pull request key in a different form excludes the issue lease of a different agent", () => {
  const { db } = setup([["file:pr/012", "agent-a", 0]]);
  const table = new LeaseTable(db, TIMES, () => "new-lease-id");
  const issue = { key: "issue:12", kind: "work", modules: [], pr: null, branch: null, holder: "agent-b" };
  assert.equal(table.take(issue, T0 + MIN).status, "held");
  assert.equal(table.take({ ...issue, holder: "agent-a" }, T0 + MIN).status, "taken");
});

/** Change the stored leases of the one channel between two runs of the broker. */
async function changeLeases(dir, change) {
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

test("the routes renew and release a key of an older broker, and a different agent cannot take the file", async () => {
  const dir = await mkdtemp(join(tmpdir(), "coor-file-claims-"));
  let old = await startBroker({ persist: dir });
  try {
    assert.equal((await take(old, "agent-a", file("file:old"))).status, 201);
    await old.dispose();
    await changeLeases(dir, (db) => db.prepare("UPDATE leases SET key = ?").run(NFD));
    old = await startBroker({ persist: dir });
    assert.equal((await take(old, "agent-a", file(NFD))).status, 200);
    assert.equal((await heartbeat(old, "agent-a")).body.leases.length, 1);
    assert.equal((await take(old, "agent-b", file(NFC))).status, 409);
    assert.equal((await release(old, "agent-a", NFD)).status, 200);
    assert.equal((await take(old, "agent-b", file(NFC))).status, 201);
  } finally {
    await old.dispose();
    await rm(dir, { recursive: true, force: true });
  }
});

// ---- build slots

const host = () => ({ host: "box-1", measured_at: new Date().toISOString(), load_1m: 2, cores: 4, build_limit: 2 });
const json = (agent) => ({ ...auth(agent), "Content-Type": "application/json" });
const report = async (base) => {
  const init = { method: "POST", headers: json("host-agent"), body: JSON.stringify(host()) };
  const answer = await mf.dispatchFetch(`${base}/host`, init);
  assert.ok(answer.ok, `host report: ${answer.status}`);
};
const build = async (base, agent, method = "POST") => {
  const init = { method, headers: json(agent), ...(method === "POST" ? { body: "{}" } : {}) };
  const answer = await mf.dispatchFetch(`${base}/build`, init);
  return { status: answer.status, body: await answer.json() };
};

test("only the build route gives a build slot; a renewal and a release stay on the lease routes", async () => {
  const base = channel();
  await report(base);
  for (const key of ["file:build/box-1/1", "file:build/box-1/7", "file:Build/box-1/1", "file:build/other/1"]) {
    const answer = await take(mf, "agent-a", file(key), { base });
    assert.deepEqual([answer.status, answer.body.error?.code], [400, "bad_request"], key);
  }
  assert.equal((await build(base, "agent-a", "GET")).body.hosts[0].used, 0);
  const slot = await build(base, "agent-a");
  assert.deepEqual([slot.status, slot.body.key], [201, "file:build/box-1/1"]);
  const again = await take(mf, "agent-a", file(slot.body.key), { base });
  assert.deepEqual([again.status, again.body.lease_id], [200, slot.body.lease_id]);
  assert.equal((await take(mf, "agent-b", file(slot.body.key), { base })).status, 400);
  assert.equal((await release(mf, "agent-a", slot.body.key, { base })).status, 200);
});

const SLOTS = [2, 1, 3].map((n, minute) => [`file:build/box-1/${n}`, "agent-a", minute]);
const groups = [
  { host: "box-1", agents: [{ ...host(), agent_id: "h", at: new Date(T0).toISOString(), stale: false }] },
];
const wish = { host: null, wait: false };
const buildParts = ({ db, desk }) => [desk, new BuildLimits(db), new BuildQueue(db), groups, CHANNEL];

test("stored slots of one agent: heartbeats renew the first one, and the other slots end", () => {
  const state = setup(SLOTS);
  const parts = buildParts(state);
  for (const minute of [5, 10, 15]) state.desk.heartbeat(CHANNEL, "agent-a", T0 + minute * MIN);
  const own = buildTake(...parts, "agent-a", wish, T0 + 16 * MIN, null);
  assert.deepEqual([own.status, own.body.key], [200, "file:build/box-1/2"], "the build route renews the same slot");
  const other = buildTake(...parts, "agent-b", wish, T0 + 18 * MIN, null);
  assert.deepEqual([other.status, other.body.key], [201, "file:build/box-1/1"]);
  assert.equal(state.desk.list(CHANNEL, T0 + 18 * MIN).body.leases.length, 2);
});

test("a release on the build route ends each stored slot of the agent", () => {
  const state = setup(SLOTS);
  const answer = buildRelease(...buildParts(state), "agent-a", T0 + 3 * MIN);
  assert.deepEqual([answer.status, answer.body.released], [200, "file:build/box-1/2"]);
  assert.equal(answer.messages.length, 3, "one release message for each slot");
  assert.deepEqual(state.desk.list(CHANNEL, T0 + 3 * MIN).body.leases, []);
});

test("a stored file lease with a different spelling of a slot does not stop the build route", () => {
  const state = setup([["file:Build/box-1/1", "agent-c", 0]]);
  const slot = buildTake(...buildParts(state), "agent-a", wish, T0 + MIN, null);
  assert.deepEqual([slot.status, slot.body.key], [201, "file:build/box-1/1"]);
});
