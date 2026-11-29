// Starts coor monitor with isolated credentials and reads its JSON lines using the Node.js child process and readline APIs.

import { spawn } from "node:child_process";
import { mkdtemp, readFile, writeFile } from "node:fs/promises";
import { join } from "node:path";
import { createInterface } from "node:readline";
import { setTimeout as sleep } from "node:timers/promises";

export async function monitorHome(root, url, channel, agent, token) {
  const folder = await mkdtemp(join(root, "monitor-"));
  await writeFile(
    join(folder, "config.toml"),
    `worker_url = "${url}"\nchannel = "${channel}"\nagent_id = "${agent}"\n`,
  );
  await writeFile(join(folder, "credentials"), `token = "${token}"\n`, { mode: 0o600 });
  return { folder, cursor: join(folder, `cursor-${channel.replace("/", ".")}`) };
}

export function startMonitor(binary, home, args = []) {
  const child = spawn(binary, ["monitor", ...args], {
    env: { COOR_HOME: home.folder, PATH: process.env.PATH ?? "", SystemRoot: process.env.SystemRoot ?? "" },
    stdio: ["ignore", "pipe", "pipe"],
  });
  const lines = [];
  let failure;
  // Consume stderr without forwarding credential or response text.
  child.stderr.on("data", () => {
    failure ??= new Error("coor monitor wrote a diagnostic");
  });
  child.on("error", () => {
    failure ??= new Error("cannot start coor monitor");
  });
  const closed = new Promise((resolve) => child.once("close", resolve));
  const reader = createInterface({ input: child.stdout });
  reader.on("line", (line) => {
    const at = performance.now();
    try {
      lines.push({ message: JSON.parse(line), at });
    } catch {
      failure ??= new Error("coor monitor wrote invalid JSON");
    }
  });
  return {
    lines,
    async waitFor(count) {
      const deadline = performance.now() + 10_000;
      while (lines.length < count) {
        if (failure) throw failure;
        if (child.exitCode !== null || performance.now() >= deadline) break;
        await sleep(5);
      }
      if (failure) throw failure;
      if (lines.length !== count || child.exitCode !== null || child.signalCode !== null) {
        throw new Error(`coor monitor expected ${count} lines and received ${lines.length}`);
      }
    },
    async stop() {
      child.kill();
      await closed;
    },
  };
}

export async function waitForCursor(home, seq) {
  const deadline = performance.now() + 10_000;
  while (performance.now() < deadline) {
    if (Number(await readFile(home.cursor, "utf8")) === seq) return;
    await sleep(5);
  }
  throw new Error("coor monitor did not save its cursor");
}
