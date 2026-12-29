// Test support of NeoTech/agent-swarm#691: the routes that the agents and the web console call often, each with one call on the store of rows_store.mjs. Local Miniflare only.

import assert from "node:assert/strict";
import { heartbeat, newNonce, openStream, release, send, take } from "./broker.mjs";
import { startCounted, web } from "./rows_broker.mjs";
import { LIVE, MESSAGES, agentName, hostBody, storeStatements } from "./rows_store.mjs";

// The web console login needs https.
export const HTTPS = "https://localhost/v1/channels/NeoTech/Camcraft";

/** One request of a local test agent, or of a web console login. */
export async function call(mf, path, { agent, user = "operator", body } = {}) {
  const headers = agent === undefined ? web(user) : { Authorization: `Bearer dev:${agent}` };
  const answer = await mf.dispatchFetch(`${HTTPS}/${path}`, {
    method: body === undefined ? "GET" : "POST",
    headers: { ...headers, ...(body === undefined ? {} : { "Content-Type": "application/json" }) },
    ...(body === undefined ? {} : { body: JSON.stringify(body) }),
  });
  const text = await answer.text();
  assert.ok(answer.ok, `${path}: HTTP ${answer.status} ${text}`);
  return JSON.parse(text);
}

/** The snapshot of an open page: it has all messages, so it asks for the new ones only. */
export const snapshot = (mf, user = "operator", after = MESSAGES) => call(mf, `console?after=${after}`, { user });

/** A counted broker with the store, and one live stream for each live agent. */
export async function startStore(t, dist) {
  const broker = await startCounted(dist);
  const streams = [];
  t.after(async () => {
    for (const stream of streams) stream.close();
    await broker.mf.dispose();
  });
  // The first call makes the tables. It reads none of the values that the channel keeps in memory.
  await call(broker.mf, "identity", { agent: agentName(1) });
  await broker.sql(...storeStatements(Date.now()));
  for (let n = 1; n <= LIVE; n++) streams.push(await openStream(broker.mf, { agent: agentName(n) }));
  return { ...broker, streams };
}

/** The routes of the table in docs/performance.md. The order is fixed: a later one uses the state of an earlier one. */
export function routes({ mf, streams }) {
  const agent = agentName(5);
  return [
    ["console, first snapshot", () => snapshot(mf)],
    ["console, nothing new", () => snapshot(mf)],
    ["message to one agent", () => send(mf, { to: agentName(7), body: "one", nonce: newNonce() }, { agent })],
    ["console, after a message to one agent", () => snapshot(mf)],
    ["message to all", () => send(mf, { to: "all", body: "all", nonce: newNonce() }, { agent })],
    ["console, after a message to all", () => snapshot(mf)],
    ["presence", () => call(mf, "presence", { agent })],
    ["host post", () => call(mf, "host", { agent, body: hostBody(5, Date.now()) })],
    ["host read", () => call(mf, "host", { agent })],
    ["lease renew", () => take(mf, agent, { key: "issue:5", kind: "work" })],
    ["lease take", () => take(mf, agent, { key: "issue:9001", kind: "work" })],
    ["lease release", () => release(mf, agent, "issue:9001")],
    ["lease heartbeat", () => heartbeat(mf, agent)],
    [
      "stream heartbeat",
      async () => {
        const { ws, frames, until } = streams[4];
        const old = frames.length;
        ws.send(JSON.stringify({ op: "heartbeat" }));
        await until((all) => all.slice(old).some((frame) => frame.op === "heartbeat"), "heartbeat");
      },
    ],
    ["inbox read", () => call(mf, "inbox", { agent })],
    ["build slot list", () => call(mf, "build", { agent })],
  ];
}
