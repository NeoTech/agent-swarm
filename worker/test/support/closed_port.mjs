// Test support of NeoTech/agent-swarm#662: a port of 127.0.0.1 that is closed and stays closed while other test files run. From the public port ranges of the systems: Linux gives 32768-60999 for "any free port" (ip_local_port_range), macOS and Windows give 49152-65535 (RFC 6335).

import { createServer } from "node:net";

/** The ports to pick from: below the range of each system, so that `listen(0)` in a parallel test never gets one of them. */
export const FIRST = 20000;
export const LAST = 29999;
const TRIES = 50;

/** One random port of the range: two test runs on one computer then rarely pick the same one. */
function randomPort() {
  return FIRST + Math.floor(Math.random() * (LAST - FIRST + 1));
}

/** Opens and closes `port`. Rejects when a server has it, or when the system does not permit it. */
function openAndClose(port) {
  return new Promise((resolve, reject) => {
    const server = createServer();
    server.once("error", reject);
    server.listen(port, "127.0.0.1", () => server.close(() => resolve()));
  });
}

/** A port with nothing on it. A test can start its own server on it later. */
export async function closedPort(pick = randomPort) {
  let last;
  for (let attempt = 0; attempt < TRIES; attempt += 1) {
    const port = pick();
    try {
      await openAndClose(port);
      return port;
    } catch (error) {
      last = error;
    }
  }
  throw new Error(`no closed port in ${TRIES} attempts`, { cause: last });
}
