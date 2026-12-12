// The command of the merge train demo (NeoTech/agent-swarm#349, docs/decisions/349-merge-train.md section 13, stage 3): runs worker/scripts/train_demo/demo.mjs against a throwaway GitHub repository with a local broker (Miniflare), then prints the report as JSON. Usage: docs/merge-train-demo.md.
//
//   npm run demo:train -- --repo <owner>/coor-train-demo [--out <report.json>]
//
// It needs the built coor binary (cargo build -p coor), the GitHub CLI logged in with push, pull request and
// actions write on the repository, and git credentials for https://github.com (gh auth setup-git).

import { mkdtemp, rm, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { parseArgs } from "node:util";
import { startBroker } from "../../test/support/broker.mjs";
import { BIN, skip } from "../../test/support/cli_bin.mjs";
import { checkReport } from "./check.mjs";
import { checkRepo, runDemo } from "./demo.mjs";

const { values } = parseArgs({
  options: { repo: { type: "string" }, out: { type: "string" }, keep: { type: "boolean", default: false } },
});

let mf;
let dir;
try {
  if (skip) throw new Error(skip);
  const repo = checkRepo(values.repo);
  mf = await startBroker({ listen: true });
  const brokerUrl = String(await mf.ready).replace(/\/$/, "");
  dir = await mkdtemp(join(tmpdir(), "coor-train-demo-"));
  const report = await runDemo({
    repo,
    origin: `https://github.com/${repo}.git`,
    bin: BIN,
    brokerUrl,
    dir,
    log: (line) => process.stderr.write(`${line}\n`),
  });
  const text = `${JSON.stringify(report, null, 2)}\n`;
  if (values.out) await writeFile(values.out, text);
  process.stdout.write(text);
  checkReport(report);
  process.stderr.write("merge train demo: each check of the report passed\n");
} catch (error) {
  process.stderr.write(`merge train demo failed: ${error.message}\n`);
  process.exitCode = 1;
} finally {
  await mf?.dispose();
  if (dir && !values.keep) await rm(dir, { recursive: true, force: true });
}
