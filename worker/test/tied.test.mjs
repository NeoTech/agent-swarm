// A program that a test starts with spawnTied ends with the test process, also after a SIGKILL (NeoTech/agent-swarm#664). Linux only: the parent-death signal of prctl(2). The program is a second Node.js process, so no coor binary is necessary.

import { test } from "node:test";
import assert from "node:assert/strict";
import { spawn } from "node:child_process";
import { once } from "node:events";
import { left } from "../scripts/left_processes.mjs";
import { tied } from "../scripts/tied.mjs";
import { waitFor } from "./support/wait.mjs";

const alive = (pid) => {
  try {
    return process.kill(pid, 0);
  } catch {
    return false;
  }
};

/** The body of the process that the test kills: it starts a program that waits, and writes its process id. */
const STARTER = `
  const { spawnTied } = await import(process.argv[1]);
  const child = spawnTied(process.execPath, ["-e", "console.log('up'); setTimeout(() => {}, 60000)"], {
    stdio: ["ignore", "pipe", "inherit"],
  });
  child.stdout.once("data", () => console.log(child.pid));
`;

test("the end of npm test names only a process of this build with no parent", () => {
  const ps = [
    "    0     1    10:00 /sbin/init splash",
    "    1   700    09:00 /usr/lib/systemd/systemd --user",
    "  700   801 01-20:00:00 /t/debug/coor agent run bot",
    "    1   802    08:00 /t/debug/coor monitor",
    "  900   803    00:01 /t/debug/coor monitor",
    "  700   804    08:00 /home/a/.local/bin/coor monitor",
    "  700   900    00:02 node --test",
    "",
  ].join("\n");
  assert.deepEqual(left(ps, "/t/debug/coor"), [
    "700   801 01-20:00:00 /t/debug/coor agent run bot",
    "1   802    08:00 /t/debug/coor monitor",
  ]);
});

test("a killed test process leaves no program", { skip: tied ? false : "Linux with setpriv only" }, async (t) => {
  const module = new URL("../scripts/tied.mjs", import.meta.url).href;
  const starter = spawn(process.execPath, ["--input-type=module", "-e", STARTER, module], {
    stdio: ["ignore", "pipe", "inherit"],
  });
  t.after(() => starter.kill("SIGKILL"));
  const [line] = await once(starter.stdout, "data");
  const pid = Number(String(line).trim());
  assert.ok(pid > 0 && alive(pid), `the program runs: ${line}`);
  starter.kill("SIGKILL");
  await waitFor(() => !alive(pid), "the end of the program", { timeoutMs: 10_000 });
});
