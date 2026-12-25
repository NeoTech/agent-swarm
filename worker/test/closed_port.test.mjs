// Tests of the closed port of the end-to-end tests (NeoTech/agent-swarm#662): node servers on 127.0.0.1 only.

import { test } from "node:test";
import assert from "node:assert/strict";
import { existsSync, readFileSync } from "node:fs";
import { connect, createServer } from "node:net";
import { closedPort, FIRST, LAST } from "./support/closed_port.mjs";

const LINUX_RANGE = "/proc/sys/net/ipv4/ip_local_port_range";

function listen(port) {
  return new Promise((resolve, reject) => {
    const server = createServer((socket) => socket.end());
    server.once("error", reject);
    server.listen(port, "127.0.0.1", () => resolve(server));
  });
}

/** The error code of a connection to `port`, or "open". */
function connection(port) {
  return new Promise((resolve) => {
    const socket = connect(port, "127.0.0.1");
    socket.once("connect", () => {
      socket.destroy();
      resolve("open");
    });
    socket.once("error", (error) => resolve(error.code));
  });
}

test("the system does not give the closed port to a different test", async () => {
  const port = await closedPort();
  assert.ok(port >= FIRST && port <= LAST, `port ${port}`);
  // The lowest port that the system gives for listen(0): from the system on Linux, else the lowest usual one.
  const lowest = existsSync(LINUX_RANGE) ? Number(readFileSync(LINUX_RANGE, "utf8").trim().split(/\s+/)[0]) : 32768;
  assert.ok(LAST < lowest, `port ${port} can be given away: the system gives ports from ${lowest}`);
});

test("the closed port refuses a connection, and a server can start on it", async () => {
  const port = await closedPort();
  assert.equal(await connection(port), "ECONNREFUSED");
  const server = await listen(port);
  assert.equal(await connection(port), "open");
  await new Promise((resolve) => server.close(resolve));
});

test("a port that a server has is not picked", async () => {
  const server = await listen(0);
  const taken = server.address().port;
  const free = await closedPort();
  try {
    const picks = [taken, free];
    assert.equal(await closedPort(() => picks.shift()), free);
    await assert.rejects(
      closedPort(() => taken),
      (error) => error.message === "no closed port in 50 attempts" && error.cause.code === "EADDRINUSE",
    );
  } finally {
    await new Promise((resolve) => server.close(resolve));
  }
});
