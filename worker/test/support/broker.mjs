// Test support: starts the built Worker in workerd through Miniflare and gives small HTTP and WebSocket helpers. No Cloudflare account is used.

import { readFileSync, readdirSync } from "node:fs";
import { Miniflare } from "miniflare";
import { bufferAnswers } from "./connections.mjs";

export const BASE = "http://localhost/v1/channels/NeoTech/Camcraft";

/** The local test identity of worker/src/auth.ts. It is not a secret. */
export function auth(agent = "m5-worker-1") {
  return { Authorization: `Bearer dev:${agent}` };
}

/** The header of a real token, or of the local test identity when `token` is not given. */
function bearer(agent, token) {
  return token === undefined ? auth(agent) : { Authorization: `Bearer ${token}` };
}

/**
 * The built modules with a different build version. The version of the build
 * comes from the git tags of the checkout, so a test that needs a dev or a
 * release version sets it (#652).
 */
function modulesOf(version) {
  const dist = new URL("../../dist/", import.meta.url);
  const names = readdirSync(dist).filter((name) => name.endsWith(".js") && name !== "index.js");
  const fake = `export const BUILD_VERSION = ${JSON.stringify(version)};\nexport const BUILD_COMMIT = "0000000";\n`;
  return ["index.js", ...names].map((name) => ({
    type: "ESModule",
    path: new URL(name, dist).pathname,
    contents: name === "version.js" ? fake : readFileSync(new URL(name, dist), "utf8"),
  }));
}

/** `options.version`: the build version of this broker. The default is the version of the build. */
export async function startBroker(options = {}) {
  const mf = new Miniflare({
    ...(options.version === undefined
      ? {
          modules: true,
          modulesRules: [{ type: "ESModule", include: ["**/*.js"] }],
          scriptPath: new URL("../../dist/index.js", import.meta.url).pathname,
        }
      : { modulesRoot: new URL("../../dist/", import.meta.url).pathname, modules: modulesOf(options.version) }),
    compatibilityDate: "2026-07-01",
    durableObjects: { CHANNEL: { className: "Channel", useSQLite: true } },
    bindings: {
      ...(options.devAuth === false ? {} : { COOR_DEV_AUTH: "insecure-local" }),
      ...(options.bindings ?? {}),
    },
    // No test uses the network. The release lookup of issue #159 goes to
    // `options.releases`, else it gets HTTP 503; other calls go to
    // `options.outboundService`, else they get HTTP 503 too.
    outboundService: (request) => {
      if (new URL(request.url).pathname.endsWith("/releases/latest"))
        return options.releases ? options.releases(request) : new Response(null, { status: 503 });
      return options.outboundService ? options.outboundService(request) : new Response(null, { status: 503 });
    },
    ...(options.persist ? { durableObjectsPersist: options.persist } : {}),
    // A real port on 127.0.0.1, for a client that is not in this process.
    ...(options.listen ? { host: "127.0.0.1", port: 0 } : {}),
    // A test can read what the Worker wrote to its console.
    ...(options.stdio ? { handleRuntimeStdio: options.stdio } : {}),
  });
  await mf.ready;
  bufferAnswers(mf);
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
export function send(mf, message, { agent, token, base = BASE, headers = {} } = {}) {
  const raw = typeof message === "string" || message instanceof Uint8Array;
  const object = raw || "nonce" in message ? message : { ...message, nonce: newNonce() };
  return mf.dispatchFetch(`${base}/messages`, {
    method: "POST",
    headers: { ...bearer(agent, token), "Content-Type": "application/json", ...headers },
    body: raw ? message : JSON.stringify(object),
  });
}

export async function replay(mf, query = "", { agent, token, base = BASE } = {}) {
  const res = await mf.dispatchFetch(`${base}/messages${query}`, { headers: bearer(agent, token) });
  return { status: res.status, body: await res.json() };
}

/** Open the stream. The reader keeps each frame in `frames`. */
export async function openStream(mf, { agent, token, base = BASE, subscribe } = {}) {
  const res = await mf.dispatchFetch(`${base}/stream`, { headers: { ...bearer(agent, token), Upgrade: "websocket" } });
  if (res.status !== 101 || !res.webSocket) throw new Error(`stream refused: HTTP ${res.status}`);
  const ws = res.webSocket;
  const frames = [];
  const waiters = [];
  ws.addEventListener("message", (event) => {
    frames.push(JSON.parse(event.data));
    for (const waiter of [...waiters]) waiter();
  });
  /** The close code after the broker closed the stream, else null. */
  let closed = null;
  ws.addEventListener("close", (event) => {
    closed = event.code;
    for (const waiter of [...waiters]) waiter();
  });
  ws.accept();
  const reader = {
    ws,
    frames,
    closeCode: () => closed,
    /** The message envelopes (frames without `op`). */
    messages: () => frames.filter((frame) => frame.op === undefined),
    /** Wait until `check(frames)` is true. Fails after `timeoutMs` (5 s), so a lost frame cannot hang a test. */
    until(check, what = "frames", timeoutMs = 5000) {
      return new Promise((resolve, reject) => {
        const timer = setTimeout(() => reject(new Error(`timeout: ${what}; got ${frames.length} frames`)), timeoutMs);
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

/** One lease call. `key` is for a release, with the optional `reason` and `leaseId`. Returns the status and the JSON answer. */
export async function lease(mf, method, { agent, token, base = BASE, body, key, path, reason, leaseId } = {}) {
  const words = [
    ...(reason === undefined ? [] : [`reason=${encodeURIComponent(reason)}`]),
    ...(leaseId === undefined ? [] : [`lease_id=${encodeURIComponent(leaseId)}`]),
  ];
  const query = words.length === 0 ? "" : `?${words.join("&")}`;
  const url = path ?? (key === undefined ? `${base}/leases` : `${base}/leases/${encodeURIComponent(key)}${query}`);
  const res = await mf.dispatchFetch(url, {
    method,
    headers: { ...bearer(agent, token), ...(body === undefined ? {} : { "Content-Type": "application/json" }) },
    ...(body === undefined ? {} : { body: typeof body === "string" ? body : JSON.stringify(body) }),
  });
  return { status: res.status, body: await res.json() };
}

export const take = (mf, agent, body, options = {}) => lease(mf, "POST", { agent, body, ...options });
export const release = (mf, agent, key, options = {}) => lease(mf, "DELETE", { agent, key, ...options });
export const listLeases = (mf, agent, options = {}) => lease(mf, "GET", { agent, ...options });
export const heartbeat = (mf, agent, { base = BASE, token } = {}) =>
  lease(mf, "POST", { agent, token, body: {}, path: `${base}/heartbeat` });

/** One dispatcher call (`POST .../next`). An object without `nonce` gets a new one. */
export function next(mf, agent, body, { base = BASE, token } = {}) {
  const raw = typeof body === "string";
  const object = raw || "nonce" in body ? body : { ...body, nonce: newNonce() };
  return lease(mf, "POST", { agent, token, body: object, path: `${base}/next` });
}
