// integration: the merge train demo of NeoTech/agent-swarm#349 (docs/decisions/349-merge-train.md section 13, stage 3) on a real throwaway GitHub repository with GitHub-hosted gate runs. It runs only on request: COOR_TRAIN_DEMO_REPO=<owner>/coor-train-demo... (docs/merge-train-demo.md). The broker is local (Miniflare); no Cloudflare account.

import { test, before, after } from "node:test";
import assert from "node:assert/strict";
import { mkdtemp, rm, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { startBroker } from "./support/broker.mjs";
import { BIN, skip as noBinary } from "./support/cli_bin.mjs";
import { runDemo } from "../scripts/train_demo/demo.mjs";

const REPO = process.env.COOR_TRAIN_DEMO_REPO;
const skip = REPO ? noBinary : "integration: set COOR_TRAIN_DEMO_REPO to a throwaway repository to run it";

let mf;
let url;
let dir;
before(async () => {
  if (skip) return;
  mf = await startBroker({ listen: true });
  url = String(await mf.ready).replace(/\/$/, "");
  dir = await mkdtemp(join(tmpdir(), "coor-train-demo-live-"));
});
after(async () => {
  await mf?.dispose();
  if (dir) await rm(dir, { recursive: true, force: true });
});

test("integration: on GitHub, three PRs land on one gate run; a red PR leaves through the split", { skip, timeout: 3_600_000 }, async () => {
  const log = (line) => process.stderr.write(`${line}\n`);
  const report = await runDemo({ repo: REPO, origin: `https://github.com/${REPO}.git`, bin: BIN, brokerUrl: url, dir, log });
  if (process.env.COOR_TRAIN_DEMO_OUT) await writeFile(process.env.COOR_TRAIN_DEMO_OUT, JSON.stringify(report, null, 2));
  const [green, red] = report.phases;
  assert.equal(green.trains.length, 1);
  assert.equal(green.trains[0].gate_runs.length, 1, "one gate run for the train of three");
  assert.deepEqual(green.trains[0].landed, green.prs.map((p) => p.pr));
  assert.deepEqual(green.trains[0].tree_match, [true]);
  const failing = red.prs.find((p) => p.name === "red").pr;
  assert.equal(red.trains.flatMap((t) => t.landed).includes(failing), false);
  assert.deepEqual(red.trains.flatMap((t) => t.landed), red.prs.filter((p) => p.pr !== failing).map((p) => p.pr));
});
