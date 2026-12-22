// Rule, property and fuzz tests of the lease input (worker/src/lease_rules.ts): keys, kinds, modules, the overlap test; random input never throws.

import { test } from "node:test";
import assert from "node:assert/strict";
import { readFile } from "node:fs/promises";
import {
  isRepoPath,
  keyFamily,
  overlappingModules,
  parseHeartbeatBody,
  parseKeyPath,
  parseReleaseQuery,
  parseTakeBody,
  pathsOverlap,
} from "../dist/lease_rules.js";
import { prng } from "./support/sqlite.mjs";
import { fakeToken } from "./support/tokens.mjs";

const schema = JSON.parse(await readFile(new URL("../../schema/message.schema.json", import.meta.url), "utf8"));
const KEY = new RegExp(schema.$defs.lease.properties.key.pattern, "u");
const take = (object) => parseTakeBody(JSON.stringify(object));

test("each rule of the take parser, one by one", () => {
  assert.deepEqual(take({ key: "issue:1422", kind: "work", modules: ["crates/post"] }).value, {
    key: "issue:1422",
    kind: "work",
    modules: ["crates/post"],
    pr: null,
    branch: null,
  });
  assert.deepEqual(take({ key: "issue:7", kind: "research" }).value, {
    key: "issue:7",
    kind: "research",
    modules: [],
    pr: null,
    branch: null,
  });
  assert.deepEqual(take({ key: "review", kind: "review", pr: 4410 }).value, {
    key: "review",
    kind: "review",
    modules: [],
    pr: 4410,
    branch: null,
  });
  assert.deepEqual(take({ key: "file:.claude/PROCESS_VERSION", kind: "file" }).value.kind, "file");
  assert.deepEqual(
    take({ key: "issue:7", kind: "work", modules: ["b", "a", "b"] }).value.modules,
    ["a", "b"],
    "sorted, no repeat",
  );
  const bad = [
    {},
    { key: "issue:7" },
    { kind: "work" },
    { key: "issue:07", kind: "work" },
    { key: "issue:0", kind: "work" },
    { key: "issue:12345678901", kind: "work" },
    { key: "Issue:7", kind: "work" },
    { key: "pr:7", kind: "work" },
    { key: 7, kind: "work" },
    { key: "issue:7", kind: "unknown" },
    { key: "issue:7", kind: "file" },
    { key: "issue:7", kind: "lock" },
    // An issue lease can name a pull request (NeoTech/agent-swarm#188), but only a valid number.
    { key: "issue:7", kind: "work", pr: 0 },
    { key: "issue:7", kind: "work", modules: "crates" },
    { key: "issue:7", kind: "work", modules: [""] },
    { key: "issue:7", kind: "work", modules: ["/etc/passwd"] },
    { key: "issue:7", kind: "work", modules: ["crates/../.."] },
    { key: "issue:7", kind: "work", modules: ["crates//post"] },
    { key: "issue:7", kind: "work", modules: ["crates/post/"] },
    { key: "issue:7", kind: "work", modules: ["crates\\post"] },
    { key: "issue:7", kind: "work", modules: ["a\nb"] },
    { key: "issue:7", kind: "work", modules: [7] },
    { key: "issue:7", kind: "work", modules: ["x".repeat(257)] },
    { key: "issue:7", kind: "work", holder: "agent-b" },
    { key: "issue:7", kind: "work", lease_id: "abcdefgh" },
    { key: "issue:7", kind: "work", expires_at: "2099-01-01T00:00:00.000Z" },
    { key: "review", kind: "review" },
    { key: "review", kind: "review", pr: 0 },
    { key: "review", kind: "review", pr: 1.5 },
    { key: "review", kind: "review", pr: "4410" },
    { key: "review", kind: "review", pr: 1e12 },
    { key: "review", kind: "work", pr: 1 },
    { key: "review", kind: "review", pr: 1, modules: ["crates"] },
    { key: "file:", kind: "file" },
    { key: "file:./CHANGELOG.md", kind: "file" },
    { key: "file:a/../CHANGELOG.md", kind: "file" },
    { key: "file:CHANGELOG.md", kind: "work" },
    { key: "file:CHANGELOG.md", kind: "file", modules: ["docs"] },
  ];
  for (const object of bad) {
    const result = take(object);
    assert.equal(result.ok, false, JSON.stringify(object));
    assert.equal(result.refusal.status, 400, JSON.stringify(object));
  }
  assert.equal(
    take({ key: "issue:7", kind: "work", modules: Array.from({ length: 33 }, (_, i) => `m${i}`) }).refusal.status,
    413,
  );
  assert.equal(take({ key: "issue:7", kind: "work", modules: Array.from({ length: 32 }, (_, i) => `m${i}`) }).ok, true);
  for (const text of ["", "[]", "null", "7", "{", '"issue:7"']) assert.equal(parseTakeBody(text).ok, false, text);
  assert.equal(parseTakeBody('{"key":"file:\\ud800","kind":"file"}').ok, false, "a lone surrogate");
});

test("the client clock is never an input: a take or a heartbeat has no time field", () => {
  for (const field of ["expires_at", "ts", "now", "ttl", "taken_ms", "expires_ms"]) {
    assert.equal(take({ key: "issue:7", kind: "work", [field]: 1 }).ok, false, field);
    assert.equal(parseHeartbeatBody(JSON.stringify({ [field]: 1 })).ok, false, field);
  }
  assert.equal(parseHeartbeatBody("{}").ok, true);
  assert.equal(parseHeartbeatBody("").ok, true);
  assert.equal(parseHeartbeatBody("[]").ok, false);
});

test("the key in a release path is one URL-encoded part", () => {
  assert.deepEqual(parseKeyPath(["issue%3A7"]), { ok: true, value: "issue:7" });
  assert.deepEqual(parseKeyPath(["issue:7"]), { ok: true, value: "issue:7" });
  assert.deepEqual(parseKeyPath(["file%3Adocs%2Fprotocol.md"]), { ok: true, value: "file:docs/protocol.md" });
  for (const parts of [
    [],
    [""],
    ["file:docs", "protocol.md"],
    ["%"],
    ["%ff"],
    ["issue%3A07"],
    ["file%3A..%2Fx"],
    ["review", ""],
  ]) {
    assert.equal(parseKeyPath(parts).ok, false, JSON.stringify(parts));
  }
});

test("a release takes at most one reason and one lease_id", () => {
  const query = (text) => parseReleaseQuery(new URLSearchParams(text));
  const good = (text, reason, leaseId) =>
    assert.deepEqual(query(text), { ok: true, value: { reason, leaseId } }, text);
  good("", null, null);
  good("reason=the%20worker%20session%20ended", "the worker session ended", null);
  good("lease_id=q3V9x0aT2bK7mN4p", null, "q3V9x0aT2bK7mN4p");
  good("reason=hold&lease_id=_-aZ09", "hold", "_-aZ09");
  good("lease_id=_-aZ09&reason=hold", "hold", "_-aZ09");
  for (const bad of [
    "reason=",
    "reason=%20",
    "reason=a&reason=b",
    "reason=a&force=1",
    "force=1",
    "lease_id=",
    "lease_id=a&lease_id=a",
    "lease_id=a&force=1",
    "lease_id=a%20b",
    "lease_id=a.b",
    "leaseId=a",
    `lease_id=${"x".repeat(101)}`,
    `lease_id=${fakeToken()}`,
    `reason=${"x".repeat(201)}`,
    "reason=two%0Alines",
    `reason=${fakeToken()}`,
  ]) {
    const result = query(bad);
    assert.deepEqual([result.ok, result.refusal?.status], [false, 400], bad);
  }
});

test("overlap is by path parts, and it is symmetric", () => {
  assert.equal(pathsOverlap("crates/post", "crates/post"), true);
  assert.equal(pathsOverlap("crates/post", "crates/post/src/engine.rs"), true);
  assert.equal(pathsOverlap("crates", "crates/post"), true);
  assert.equal(pathsOverlap("crates/post", "crates/postfix"), false);
  assert.equal(pathsOverlap("crates/post", "crates/sim"), false);
  assert.equal(pathsOverlap("docs", "crates/docs"), false);
  assert.deepEqual(overlappingModules(["a/b", "c", "d/e"], ["a", "d/e/f"]), ["a/b", "d/e"]);
  const random = prng(11);
  const part = () => ["a", "b", "ab", "a.b", "c"][Math.floor(random() * 5)];
  const path = () => Array.from({ length: 1 + Math.floor(random() * 3) }, part).join("/");
  for (let i = 0; i < 5000; i++) {
    const [x, y] = [path(), path()];
    assert.equal(pathsOverlap(x, y), pathsOverlap(y, x), `${x} ${y}`);
    assert.equal(pathsOverlap(x, x), true);
    const [px, py] = [x.split("/"), y.split("/")];
    const prefix = px.length <= py.length ? px.every((p, k) => p === py[k]) : py.every((p, k) => p === px[k]);
    assert.equal(pathsOverlap(x, y), prefix, `${x} ${y}`);
    assert.equal(pathsOverlap(x, `${x}/${part()}`), true);
  }
});

test("fuzz: the lease parsers never throw, and each accepted value obeys the schema", () => {
  const random = prng(23);
  const pick = (list) => list[Math.floor(random() * list.length)];
  const KEYS = [
    "issue:7",
    "issue:1422",
    "review",
    "file:CHANGELOG.md",
    "file:a/b",
    "issue:",
    "issue:-1",
    "file:/x",
    "file:a/./b",
    "",
    "review ",
    "ISSUE:7",
    7,
    null,
    [],
    {},
  ];
  const KINDS = ["work", "research", "review", "fixup", "file", "msg", "", 1, null];
  const PATHS = [
    "crates/post",
    "docs",
    "a",
    "a/b/c",
    "",
    "/",
    "..",
    "a/..",
    "a//b",
    "a\u0000b",
    "a\u007fb",
    "é/ü",
    "\ud800",
    "x".repeat(256),
    "x".repeat(257),
    3,
    null,
    {},
  ];
  const PIECES = [
    '{"key":',
    '"issue:7"',
    ',"kind":"work"',
    "}",
    "[",
    "\\u0000",
    '"modules":[',
    "]",
    ",",
    '"pr":',
    "1e400",
    "\ud83d",
  ];
  let accepted = 0;
  for (let i = 0; i < 20000; i++) {
    const object = {};
    if (random() < 0.95) object.key = pick(KEYS);
    if (random() < 0.95) object.kind = pick(KINDS);
    if (random() < 0.5)
      object.modules =
        random() < 0.1 ? pick(PATHS) : Array.from({ length: Math.floor(random() * 4) }, () => pick(PATHS));
    if (random() < 0.3) object.pr = pick([1, 4410, 0, -1, 1.5, "1", null, 2 ** 53]);
    if (random() < 0.05) object[pick(["holder", "lease_id", "op", "overlap", "__proto__", "expires_at"])] = pick(KEYS);
    const text = random() < 0.15 ? Array.from({ length: 6 }, () => pick(PIECES)).join("") : JSON.stringify(object);
    const result = parseTakeBody(text);
    parseHeartbeatBody(text);
    parseKeyPath([encodeURIComponent(String(object.key))]);
    parseKeyPath([String(object.key)]);
    if (!result.ok) {
      assert.ok([400, 413].includes(result.refusal.status), text);
      assert.ok(result.refusal.message.length < 250, "a refusal does not repeat the input");
      continue;
    }
    accepted++;
    const value = result.value;
    assert.match(value.key, KEY, text);
    assert.ok(schema.$defs.lease.properties.kind.enum.includes(value.kind), text);
    assert.ok(value.modules.length <= 32 && value.modules.every((path) => isRepoPath(path)), text);
    assert.deepEqual(value.modules, [...new Set(value.modules)].sort(), text);
    const family = keyFamily(value.key);
    // The review lock needs its pull request. An issue lease (NeoTech/agent-swarm#188) and a file lease
    // (NeoTech/agent-swarm#425) can name one as a link.
    if (family === "review") assert.notEqual(value.pr, null, text);
    else if (family === "coordinator") assert.equal(value.pr, null, text);
    if (value.pr !== null) assert.ok(Number.isSafeInteger(value.pr) && value.pr >= 1, text);
    assert.equal(value.modules.length > 0 && family !== "issue", false, text);
    if (family === "review") assert.equal(value.kind, "review", text);
    assert.equal(value.kind === "file", family === "file", text);
  }
  assert.ok(accepted > 300, `the fuzz must also make good input (${accepted})`);
});

test("the coordinator key: only coordinator:main, with the kind coordinator only (NeoTech/agent-swarm#192)", () => {
  const key = "coordinator:main";
  assert.equal(keyFamily(key), "coordinator");
  assert.ok(KEY.test(key), "the schema accepts coordinator:main");
  assert.deepEqual(take({ key, kind: "coordinator" }).value, {
    key,
    kind: "coordinator",
    modules: [],
    pr: null,
    branch: null,
  });
  assert.equal(parseKeyPath([encodeURIComponent(key)]).value, key);
  // One channel-wide key: no other coordinator key exists, so no client picks a free one.
  for (const bad of [
    "coordinator:",
    "coordinator:x",
    "coordinator:release/v0.29",
    "coordinator:main ",
    "coordinator:../x",
  ]) {
    assert.equal(keyFamily(bad), null, bad);
    assert.equal(KEY.test(bad), false, `the schema refuses ${bad}`);
    assert.equal(take({ key: bad, kind: "coordinator" }).ok, false, bad);
  }
  assert.equal(take({ key, kind: "work" }).ok, false);
  assert.equal(take({ key: "issue:1", kind: "coordinator" }).ok, false);
  assert.equal(take({ key: "review", kind: "coordinator", pr: 1 }).ok, false);
  assert.equal(take({ key, kind: "coordinator", modules: ["src"] }).ok, false);
  assert.equal(take({ key, kind: "coordinator", pr: 1 }).ok, false);
});
