// The command of the red main bisect demo (NeoTech/agent-swarm#367): runs worker/scripts/bisect_demo/demo.mjs against a throwaway GitHub repository with a local broker (Miniflare), checks the report and prints it as JSON. Usage: docs/red-main-bisect-demo.md.
//
//   npm run demo:bisect -- --repo <owner>/coor-bisect-demo [--out <report.json>]
//
// It needs the built coor binary (cargo build -p coor), the GitHub CLI logged in with contents, workflows, pull
// request and actions write on the repository, and git credentials for https://github.com (gh auth setup-git).

import { mkdtemp, rm, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { parseArgs } from "node:util";
import { startBroker } from "../../test/support/broker.mjs";
import { BIN, skip } from "../../test/support/cli_bin.mjs";
import { checkReport } from "./check.mjs";
import { checkRepo, runDemo } from "./demo.mjs";

let mf;
let dir;
try {
  const { values } = parseArgs({ options: { repo: { type: "string" }, out: { type: "string" } } });
  const repo = checkRepo(values.repo);
  if (skip) throw new Error(skip);
  mf = await startBroker({ listen: true });
  const brokerUrl = String(await mf.ready).replace(/\/$/, "");
  dir = await mkdtemp(join(tmpdir(), "coor-bisect-demo-"));
  const log = (line) => process.stderr.write(`${line}\n`);
  const report = await runDemo({ repo, origin: `https://github.com/${repo}.git`, bin: BIN, brokerUrl, dir, log });
  const text = `${JSON.stringify(report, null, 2)}\n`;
  // The report is written before the checks: a failed check must not lose it.
  if (values.out) await writeFile(values.out, text);
  process.stdout.write(text);
  checkReport(report);
  log("red main bisect demo: each check passed");
} catch (error) {
  process.stderr.write(`red main bisect demo failed: ${error.message}\n`);
  process.exitCode = 1;
} finally {
  await mf?.dispose();
  if (dir) await rm(dir, { recursive: true, force: true });
}
