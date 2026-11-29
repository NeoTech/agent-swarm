// Test support: starts the built Worker in workerd through Miniflare and gives small HTTP and WebSocket helpers. No Cloudflare account is used.

import { Miniflare } from "miniflare";

export const BASE = "http://localhost/v1/channels/NeoTech/Camcraft";

/** The local test identity of worker/src/auth.ts. It is not a secret. */
export function auth(agent = "m5-worker-1") {
  return { Authorization: `Bearer dev:${agent}` };
}

export async function startBroker(options = {}) {
  const mf = new Miniflare({
    modules: true,
    modulesRules: [{ type: "ESModule", include: ["**/*.js"] }],
    scriptPath: new URL("../../dist/index.js", import.meta.url).pathname,
    compatibilityDate: "2026-07-01",
    durableObjects: { CHANNEL: { className: "Channel", useSQLite: true } },
    bindings: options.devAuth === false ? {} : { COOR_DEV_AUTH: "insecure-local" },
    ...(options.persist ? { durableObjectsPersist: options.persist } : {}),
  });
  await mf.ready;
  return mf;
}

let nonceCount = 0;
/** A new retry key for one test message. */
export function newNonce() {
  nonceCount += 1;
  return `test-nonce-${process.pid}-${nonceCount}`;
}

/**
 * Send one message. An object without `nonce` gets a new one, because the
 * protocol requires it. A string or bytes go to the broker as they are.
 */
export function send(mf, message, { agent, base = BASE } = {}) {
  const raw = typeof message === "string" || message instanceof Uint8Array;
  const object = raw || "nonce" in message ? message : { ...message, nonce: newNonce() };
  return mf.dispatchFetch(`${base}/messages`, {
    method: "POST",
    headers: { ...auth(agent), "Content-Type": "application/json" },
    body: raw ? message : JSON.stringify(object),
  });
}

export async function replay(mf, query = "", { agent, base = BASE } = {}) {
  const res = await mf.dispatchFetch(`${base}/messages${query}`, { headers: auth(agent) });
  return { status: res.status, body: await res.json() };
}

/** Open the stream. The reader keeps each frame in `frames`. */
export async function openStream(mf, { agent, base = BASE, subscribe } = {}) {
  const res = await mf.dispatchFetch(`${base}/stream`, { headers: { ...auth(agent), Upgrade: "websocket" } });
  if (res.status !== 101 || !res.webSocket) throw new Error(`stream refused: HTTP ${res.status}`);
  const ws = res.webSocket;
  const frames = [];
  const waiters = [];
  ws.addEventListener("message", (event) => {
    frames.push(JSON.parse(event.data));
    for (const waiter of [...waiters]) waiter();
  });
  ws.accept();
  const reader = {
    ws,
    frames,
    /** The message envelopes (frames without `op`). */
    messages: () => frames.filter((frame) => frame.op === undefined),
    /** Wait until `check(frames)` is true. Fails after 5 s, so a lost frame cannot hang a test. */
    until(check, what = "frames") {
      return new Promise((resolve, reject) => {
        const timer = setTimeout(() => reject(new Error(`timeout: ${what}; got ${frames.length} frames`)), 5000);
        const waiter = () => {
          if (!check(frames)) return;
          clearTimeout(timer);
          waiters.splice(waiters.indexOf(waiter), 1);
          resolve(frames);
        };
        waiters.push(waiter);
        waiter();
      });
    },
    close: () => ws.close(1000, "done"),
  };
  if (subscribe !== undefined) {
    ws.send(JSON.stringify({ op: "subscribe", after: subscribe }));
    await reader.until((all) => all.some((frame) => frame.op === "subscribed" || frame.op === "error"), "subscribed");
  }
  return reader;
}
