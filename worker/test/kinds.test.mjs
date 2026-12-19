// Tests of the kind registry (NeoTech/agent-swarm#516): schema/kinds.json, worker/src/kinds.ts, the event names in the worker source, and the `kind_v` field of each stored message.

import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync, readdirSync } from "node:fs";
import { DatabaseSync } from "node:sqlite";
import { EVENT_VERSIONS, KIND_VERSIONS, kindVersion } from "../dist/kinds.js";
import { MessageLog } from "../dist/log.js";
import { MESSAGE_KINDS, PROTOCOL_VERSION } from "../dist/protocol.js";

const registry = JSON.parse(readFileSync(new URL("../../schema/kinds.json", import.meta.url), "utf8"));
const changelog = readFileSync(new URL("../../CHANGELOG.md", import.meta.url), "utf8");
const srcDir = new URL("../src/", import.meta.url);

const table = (entries) => Object.fromEntries(entries.map((e) => [e.name, e.version]));

test("the registry has the protocol version and the envelope kinds of the worker", () => {
  assert.equal(registry.protocol, PROTOCOL_VERSION);
  assert.deepEqual(
    registry.kinds.map((k) => k.name).sort(),
    [...MESSAGE_KINDS].sort(),
  );
  assert.deepEqual(table(registry.kinds), { ...KIND_VERSIONS });
});

test("the event table of the worker is the event table of the registry", () => {
  assert.deepEqual(table(registry.events), { ...EVENT_VERSIONS });
});

test("each entry has a whole version from 1, a unique name and a summary", () => {
  for (const group of ["kinds", "events", "verbs"]) {
    const names = new Set();
    for (const entry of registry[group]) {
      assert.ok(Number.isInteger(entry.version) && entry.version >= 1, `${group} ${entry.name}`);
      assert.ok(!names.has(entry.name), `${group} ${entry.name} is twice in the registry`);
      names.add(entry.name);
      assert.equal(typeof entry.summary, "string");
    }
  }
  for (const entry of [...registry.kinds, ...registry.events]) {
    assert.ok(["text", "json", "event"].includes(entry.body), `${entry.name} body ${entry.body}`);
  }
});

test("a changed kind has a changelog line that names its version", () => {
  for (const entry of [...registry.kinds, ...registry.events, ...registry.verbs]) {
    if (entry.version > 1) {
      assert.ok(
        changelog.includes(`\`${entry.name}\` version ${entry.version}`),
        `CHANGELOG.md has no line for \`${entry.name}\` version ${entry.version}`,
      );
    }
  }
});

test("each event name in the worker source is in the registry, and each registry event is in the source", () => {
  const found = new Set();
  const patterns = [/\bevent\(\s*"([a-z][a-z0-9_]*)"/g, /_EVENT = "([a-z][a-z0-9_]*)"/g, /\bevent: "([a-z][a-z0-9_]*)"/g];
  for (const name of readdirSync(srcDir)) {
    if (!name.endsWith(".ts")) continue;
    const text = readFileSync(new URL(name, srcDir), "utf8");
    for (const pattern of patterns) for (const match of text.matchAll(pattern)) found.add(match[1]);
  }
  const known = new Set(registry.events.map((e) => e.name));
  for (const name of found) assert.ok(known.has(name), `the event "${name}" is not in schema/kinds.json`);
  for (const name of known) assert.ok(found.has(name), `the registry event "${name}" is not in the worker source`);
});

test("kindVersion gives the event version for an event and the kind version else", () => {
  assert.equal(kindVersion("msg"), KIND_VERSIONS.msg);
  assert.equal(kindVersion("event", "queue_taken"), EVENT_VERSIONS.queue_taken);
  assert.equal(kindVersion("event", "not_an_event"), 1);
  assert.equal(kindVersion("event", "constructor"), 1);
});

function storage() {
  const db = new DatabaseSync(":memory:");
  return {
    sql: {
      exec(query, ...bindings) {
        const rows = db.prepare(query).all(...bindings);
        return { toArray: () => rows };
      },
    },
    transactionSync(closure) {
      db.exec("SAVEPOINT t");
      try {
        const result = closure();
        db.exec("RELEASE t");
        return result;
      } catch (error) {
        db.exec("ROLLBACK TO t");
        db.exec("RELEASE t");
        throw error;
      }
    },
  };
}

test("each stored message has kind_v, in the append answer and in the replay", () => {
  const log = new MessageLog(storage());
  const now = Date.UTC(2026, 11, 18);
  const base = { channel: "NeoTech/agent-swarm", to: "all", nonce: null };
  const msg = log.append({ ...base, from: "agent-a", body: "STATUS: idle" }, now).message;
  const event = log.append({ ...base, from: "broker", kind: "event", event: "queue_taken", body: "{}" }, now + 1).message;
  assert.equal(msg.kind_v, KIND_VERSIONS.msg);
  assert.equal(event.kind_v, EVENT_VERSIONS.queue_taken);
  const replayed = log.replay(0, 10, now + 2).messages;
  assert.deepEqual(
    replayed.map((m) => [m.kind, m.kind_v]),
    [
      ["msg", KIND_VERSIONS.msg],
      ["event", EVENT_VERSIONS.queue_taken],
    ],
  );
});
