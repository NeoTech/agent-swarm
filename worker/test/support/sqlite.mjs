// Test support: a LogStorage on an in-memory node:sqlite database, and a seeded random generator. No Cloudflare account is used.

import { DatabaseSync } from "node:sqlite";

/** A LogStorage as worker/src/log.ts wants it. `failOn` makes the next statement with that start fail, to test a rollback. */
export function storage() {
  const db = new DatabaseSync(":memory:");
  const self = {
    failOn: null,
    sql: {
      exec(query, ...bindings) {
        if (self.failOn !== null && query.startsWith(self.failOn)) {
          self.failOn = null;
          throw new Error("test: storage write failed");
        }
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
  return self;
}

/** A small seeded generator (mulberry32), so that a failure can be repeated. */
export function prng(seed) {
  let a = seed >>> 0;
  return () => {
    a = (a + 0x6d2b79f5) >>> 0;
    let t = a;
    t = Math.imul(t ^ (t >>> 15), t | 1);
    t ^= t + Math.imul(t ^ (t >>> 7), t | 61);
    return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
  };
}
