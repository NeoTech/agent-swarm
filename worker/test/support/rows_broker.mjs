// Test support of NeoTech/agent-swarm#691: a local broker that counts the SQLite rows of each request, with `rowsRead` and `rowsWritten` of the cursors (Cloudflare Durable Objects SQLite storage API docs). No Cloudflare account is used.

import { createHash } from "node:crypto";
import { readFileSync, readdirSync } from "node:fs";
import { Miniflare } from "miniflare";

const DIST = new URL("../../dist/", import.meta.url);
const OBJECT = "http://object";

/**
 * The channel class with a counter in its storage. `/test/sql` runs statements
 * that are not counted, `/test/rows` gives the counts since the last call, and
 * `/test/alarm` runs the alarm.
 */
const ENTRY = `
import broker, { Channel as Real } from "./index.js";
export default broker;
const counters = new WeakMap();
function counted(state) {
  const cursors = [];
  const bind = (target, name) => {
    const value = target[name];
    return typeof value === "function" ? value.bind(target) : value;
  };
  const sql = new Proxy(state.storage.sql, {
    get: (target, name) => name !== "exec" ? bind(target, name) : (query, ...values) => {
      const cursor = target.exec(query, ...values);
      cursors.push([query, cursor]);
      return cursor;
    },
  });
  const storage = new Proxy(state.storage, { get: (target, name) => (name === "sql" ? sql : bind(target, name)) });
  const proxy = new Proxy(state, { get: (target, name) => (name === "storage" ? storage : bind(target, name)) });
  counters.set(proxy, { cursors, sql: state.storage.sql });
  return proxy;
}
export class Channel extends Real {
  #counter;
  constructor(state, env) {
    const proxy = counted(state);
    super(proxy, env);
    this.#counter = counters.get(proxy);
  }
  async fetch(request) {
    const path = new URL(request.url).pathname;
    if (path === "/test/sql") {
      const answers = [];
      for (const [query, ...values] of await request.json()) answers.push(this.#counter.sql.exec(query, ...values).toArray());
      return Response.json(answers);
    }
    if (path === "/test/rows") {
      const statements = {};
      for (const [query, cursor] of this.#counter.cursors.splice(0)) {
        const entry = (statements[query] ??= { calls: 0, read: 0, written: 0 });
        entry.calls += 1;
        entry.read += cursor.rowsRead;
        entry.written += cursor.rowsWritten;
      }
      return Response.json(statements);
    }
    if (path === "/test/alarm") {
      await this.alarm();
      return new Response(null, { status: 204 });
    }
    return super.fetch(request);
  }
}
`;

const PASSWORDS = { operator: "rows-test-write", observer: "rows-test-view" };
const secret = (user) => `${user}:${createHash("sha256").update(PASSWORDS[user]).digest("hex")}`;
/** The header of a web console login: `operator` can write, `observer` can only look. */
export const web = (user) => ({
  Authorization: `Basic ${Buffer.from(`${user}:${PASSWORDS[user]}`).toString("base64")}`,
});

/** Start the broker of `dist` with the counter. */
export async function startCounted(dist = DIST, persist) {
  const names = readdirSync(dist).filter((name) => name.endsWith(".js"));
  const mf = new Miniflare({
    modulesRoot: dist.pathname,
    modules: [
      { type: "ESModule", path: new URL("rows_entry.mjs", dist).pathname, contents: ENTRY },
      ...names.map((name) => ({
        type: "ESModule",
        path: new URL(name, dist).pathname,
        contents: readFileSync(new URL(name, dist), "utf8"),
      })),
    ],
    compatibilityDate: "2026-07-01",
    durableObjects: { CHANNEL: { className: "Channel", useSQLite: true } },
    bindings: {
      COOR_DEV_AUTH: "insecure-local",
      COOR_WEB_CONSOLE_AUTH: secret("operator"),
      COOR_WEB_CONSOLE_VIEW: secret("observer"),
    },
    outboundService: () => new Response(null, { status: 503 }),
    ...(persist === undefined ? {} : { durableObjectsPersist: persist }),
  });
  await mf.ready;
  const space = await mf.getDurableObjectNamespace("CHANNEL");
  const object = space.get(space.idFromName("neotech/camcraft"));
  const statements = async () => (await object.fetch(`${OBJECT}/test/rows`)).json();
  return {
    mf,
    sql: async (...list) =>
      (await object.fetch(`${OBJECT}/test/sql`, { method: "POST", body: JSON.stringify(list) })).json(),
    alarm: () => object.fetch(`${OBJECT}/test/alarm`),
    statements,
    /** Run `work` and give its result with the rows that the channel read and wrote for it. */
    async measure(work) {
      await statements();
      const result = await work();
      const list = Object.entries(await statements());
      const sum = (key) => list.reduce((total, [, entry]) => total + entry[key], 0);
      return { result, read: sum("read"), written: sum("written"), statements: list };
    },
  };
}
