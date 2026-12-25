// The end of `npm test` (NeoTech/agent-swarm#664, the npm script "posttest"): names each coor process of this build that an ended test left, and fails. The process list is from the POSIX ps utility.

import { execFileSync } from "node:child_process";
import { fileURLToPath } from "node:url";

const SETTLE_MS = 5000;

/**
 * The lines of `ps -o ppid=,pid=,etime=,args=` with a process of `program` that has lost its parent. A process with
 * a parent belongs to a run that is in progress, for example `cargo test` in a different terminal.
 */
export function left(ps, program) {
  const rows = ps
    .split("\n")
    .filter((line) => line.trim() !== "")
    .map((line) => {
      const [ppid, pid, , command = ""] = line.trim().split(/\s+/);
      return { ppid, pid, command, line: line.trim() };
    });
  // A user service manager takes the processes with no parent, as process 1 does.
  const takers = new Set(rows.filter((row) => row.pid === "1" || row.command.endsWith("/systemd")).map((row) => row.pid));
  return rows.filter((row) => takers.has(row.ppid) && row.command === program).map((row) => row.line);
}

async function main() {
  if (process.platform === "win32") return;
  const program = process.env.COOR_BIN ?? fileURLToPath(new URL("../../target/debug/coor", import.meta.url));
  const end = Date.now() + SETTLE_MS;
  for (;;) {
    const ps = execFileSync("ps", ["-A", "-ww", "-o", "ppid=,pid=,etime=,args="], {
      encoding: "utf8",
      maxBuffer: 64 * 1024 * 1024,
    });
    const found = left(ps, program);
    if (found.length === 0) return;
    if (Date.now() >= end) {
      process.stderr.write(
        `A test of this run or of an earlier run left these processes (parent, process, age, command); end them with kill:\n${found.join("\n")}\n`,
      );
      process.exitCode = 1;
      return;
    }
    await new Promise((resolve) => setTimeout(resolve, 100));
  }
}

if (process.argv[1] === fileURLToPath(import.meta.url)) await main();
