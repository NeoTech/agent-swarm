// End-to-end test of the review result on the merge entry of NeoTech/agent-swarm#185: the real coor CLI binary against the real Worker in workerd (Miniflare). It is skipped, with a warning line, if the binary is not built (`cargo build -p coor`). No Cloudflare account is used.

import { test, before, after } from "node:test";
import assert from "node:assert/strict";
import { spawn } from "node:child_process";
import { chmod, mkdtemp, rm, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { startBroker } from "./support/broker.mjs";
import { BIN, skip } from "./support/cli_bin.mjs";

const CHANNEL = "NeoTech/e2e-review-gate";
const HEAD = "e".repeat(40);
let mf;
let url;
let dir;
before(async () => {
  if (skip) return;
  mf = await startBroker({ listen: true });
  url = String(await mf.ready).replace(/\/$/, "");
  dir = await mkdtemp(join(tmpdir(), "coor-review-gate-"));
});
after(async () => {
  await mf?.dispose();
  if (dir) await rm(dir, { recursive: true, force: true });
});

/** A settings folder for one agent. The token is the local test identity of worker/src/auth.ts. It is not a secret. */
async function home(agent, role = "") {
  const folder = await mkdtemp(join(dir, `${agent}-`));
  await writeFile(
    join(folder, "config.toml"),
    `worker_url = "${url}"\nchannel = "${CHANNEL}"\nagent_id = "${agent}"\n`,
  );
  await writeFile(join(folder, "credentials"), `token = "dev:${agent}${role === "" ? "" : `:${role}`}"\n`);
  await chmod(join(folder, "credentials"), 0o600);
  return folder;
}

function coor(folder, args) {
  return new Promise((resolve, reject) => {
    const child = spawn(BIN, args, {
      env: { COOR_HOME: folder, PATH: process.env.PATH ?? "" },
      stdio: ["ignore", "pipe", "pipe"],
    });
    let stdout = "";
    let stderr = "";
    child.stdout.on("data", (chunk) => (stdout += chunk));
    child.stderr.on("data", (chunk) => (stderr += chunk));
    const timer = setTimeout(() => child.kill(), 30000);
    child.on("error", reject);
    child.on("close", (code) => {
      clearTimeout(timer);
      resolve({ code, stdout, stderr });
    });
  });
}
const ok = (run) => {
  assert.equal(run.code, 0, run.stderr);
  return JSON.parse(run.stdout);
};
const id = (pr) => ["--pr", String(pr), "--head", HEAD, "--base", "main"];

test(
  "CLI and Worker: a review release with --verdict shows on the merge entry, and the rule refuses an unreviewed merge",
  { skip },
  async () => {
    const reviewer = await home("m5-reviewer-1");
    const author = await home("m5-author-1");
    const admin = await home("m5-admin-1", "admin");
    ok(await coor(reviewer, ["queue", "review", "enqueue", ...id(31), "--host", "h1"]));
    const lease = ok(await coor(reviewer, ["queue", "review", "next", ...id(31)]));
    const released = ok(
      await coor(reviewer, [
        "queue",
        "review",
        "release",
        ...id(31),
        "--lease-id",
        lease.lease_id,
        "--verdict",
        "clean",
      ]),
    );
    assert.equal(released.verdict, "clean");
    const entry = ok(await coor(author, ["queue", "merge", "enqueue", ...id(31)]));
    assert.equal(entry.review.verdict, "clean");
    assert.equal("review_warning" in entry, false);
    assert.equal(ok(await coor(author, ["queue", "merge", "enqueue", ...id(32)])).review_warning, "no_review");
    const rule = ["queue", "merge", "rules", "--require-clean-review", "true", "--reason", "clean review gate"];
    assert.notEqual((await coor(author, rule)).code, 0, "a worker cannot turn on the rule");
    assert.equal(ok(await coor(admin, rule)).require_clean_review, true);
    const refused = await coor(author, ["queue", "merge", "enqueue", ...id(33)]);
    assert.notEqual(refused.code, 0);
    assert.match(refused.stderr, /review_required|clean review/);
    assert.equal(
      (await coor(reviewer, ["queue", "review", "release", ...id(31), "--lease-id", lease.lease_id, "--verdict", "ok"]))
        .code,
      2,
    );
  },
);
