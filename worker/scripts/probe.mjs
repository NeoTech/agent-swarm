// Broker outage probe for NeoTech/agent-swarm#20. Uses Node.js fetch and execFile, and the coor CLI protocol.

import { execFile } from "node:child_process";
import { randomUUID } from "node:crypto";
import { resolve } from "node:path";
import { setTimeout as delay } from "node:timers/promises";
import { pathToFileURL } from "node:url";
import { promisify } from "node:util";

const runFile = promisify(execFile);
const INTERVAL_MS = 60_000;
const ROUND_TRIP_MS = 15 * INTERVAL_MS;

export async function checkHealth(url) {
  const response = await fetch(url, {
    redirect: "error",
    cache: "no-store",
    signal: AbortSignal.timeout(10_000),
  });
  if (response.status !== 200) return false;
  const data = await response.json();
  return (
    data?.ok === true &&
    data.service === "coor" &&
    Number.isSafeInteger(data.last_seq) &&
    data.last_seq >= 0 &&
    typeof data.broker_time === "string" &&
    Number.isFinite(Date.parse(data.broker_time))
  );
}

export async function checkRoundTrip(bin, home, workerUrl, channel, nonce) {
  const settings = ["--home", home, "--worker-url", workerUrl, "--channel", channel];
  const options = { timeout: 20_000, killSignal: "SIGKILL", maxBuffer: 32_768, windowsHide: true };
  const body = "coor probe";
  const send = await runFile(bin, ["send", ...settings, "--nonce", nonce, body], options);
  const stored = JSON.parse(send.stdout);
  if (!Number.isSafeInteger(stored.seq) || stored.seq < 1 || stored.nonce !== nonce || stored.body !== body)
    return false;
  const replay = await runFile(
    bin,
    ["monitor", ...settings, "--once", "--all", "--from", String(stored.seq - 1)],
    options,
  );
  const read = JSON.parse(replay.stdout);
  return read.seq === stored.seq && read.nonce === nonce && read.body === body;
}

/** One serial polling loop calls this function each minute. */
export function makeProbe({ health, roundTrip, emit, now = () => performance.now() }) {
  let failures = 0;
  let alerted = false;
  let nextRoundTrip = 0;
  let nonce;

  return async function poll() {
    const startedAt = now();
    let good = false;
    try {
      good = await health();
      if (good && (nonce !== undefined || startedAt >= nextRoundTrip)) {
        nonce ??= randomUUID();
        good = await roundTrip(nonce);
        if (good) {
          nonce = undefined;
          nextRoundTrip = startedAt + ROUND_TRIP_MS;
        }
      }
    } catch {
      // A subprocess failure can contain request data. Report the state only.
      good = false;
    }
    if (good) {
      failures = 0;
      if (alerted) {
        alerted = false;
        emit("recovered");
      }
    } else if (!alerted && ++failures === 3) {
      alerted = true;
      emit("outage");
    }
  };
}

async function run(args) {
  const [base, home, channel, bin = "coor"] = args;
  if (args.length < 3 || args.length > 4 || !/^[A-Za-z0-9][A-Za-z0-9-]{0,38}\/_probe$/i.test(channel)) {
    throw new Error("usage");
  }
  const url = new URL(base);
  if (
    url.username ||
    url.password ||
    url.search ||
    url.hash ||
    url.pathname !== "/" ||
    (url.protocol !== "https:" && !(url.protocol === "http:" && url.hostname === "127.0.0.1"))
  ) {
    throw new Error("usage");
  }
  const poll = makeProbe({
    health: () => checkHealth(new URL("/health", url)),
    roundTrip: (nonce) => checkRoundTrip(bin, resolve(home), url.origin, channel, nonce),
    emit: (event) => process.stdout.write(JSON.stringify({ event, time: new Date().toISOString() }) + "\n"),
  });
  for (;;) {
    const start = performance.now();
    await poll();
    await delay(Math.max(0, INTERVAL_MS - (performance.now() - start)));
  }
}

if (process.argv[1] && pathToFileURL(resolve(process.argv[1])).href === import.meta.url) {
  run(process.argv.slice(2)).catch(() => {
    console.error("usage: node worker/scripts/probe.mjs <broker-url> <probe-home> <owner>/_probe [coor-bin]");
    process.exitCode = 2;
  });
}
