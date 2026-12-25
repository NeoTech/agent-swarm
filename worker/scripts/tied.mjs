// Starts a program that ends when this Node.js process ends, also after a SIGKILL (NeoTech/agent-swarm#664): the parent-death signal of prctl(2), set by setpriv(1) of util-linux.

import { spawn } from "node:child_process";
import { existsSync } from "node:fs";

const SETPRIV = "/usr/bin/setpriv";
/** True where the system can end the program: Linux with setpriv. On each other system the start is a plain spawn. */
export const tied = process.platform === "linux" && existsSync(SETPRIV);

/** `spawn` for a program that runs until it is stopped. setpriv replaces itself, so the process id is that of the program. */
export function spawnTied(program, args, options) {
  return tied
    ? spawn(SETPRIV, ["--pdeathsig", "KILL", program, ...args], options)
    : spawn(program, args, options);
}
