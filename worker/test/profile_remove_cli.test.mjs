// CLI and Worker: `coor admin profile remove`, also with a broker that does not list the feature (docs/protocol.md, sections 12 and 22); local Miniflare, no Cloudflare account.
import assert from "node:assert/strict";
import { spawn } from "node:child_process";
import { mkdtemp, rm, writeFile } from "node:fs/promises";
import { createServer } from "node:http";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { test } from "node:test";
import { startBroker } from "./support/broker.mjs";
import { BIN, skip } from "./support/cli_bin.mjs";

/** Run the CLI as the local test identity of an admin (worker/src/auth.ts, not a secret). */
async function cli(t, url) {
  const folder = await mkdtemp(join(tmpdir(), "coor-profile-"));
  t.after(() => rm(folder, { recursive: true, force: true }));
  await writeFile(join(folder, "config.toml"), `worker_url = "${url}"\nchannel = "example/profiles"\n`);
  await writeFile(join(folder, "credentials"), 'token = "dev:lead:channel-admin"\n', { mode: 0o600 });
  return (...args) =>
    new Promise((resolve, reject) => {
      const child = spawn(BIN, ["admin", "profile", ...args], {
        env: { COOR_HOME: folder, PATH: process.env.PATH ?? "", SystemRoot: process.env.SystemRoot ?? "" },
        stdio: ["ignore", "pipe", "pipe"],
      });
      let stdout = "";
      let stderr = "";
      child.stdout.on("data", (chunk) => (stdout += chunk));
      child.stderr.on("data", (chunk) => (stderr += chunk));
      child.on("error", reject);
      child.on("close", (code) => resolve({ code, stdout, stderr }));
    });
}

test("an admin removes a profile with the CLI", { skip }, async (t) => {
  const mf = await startBroker({ listen: true });
  t.after(() => mf.dispose());
  const profile = await cli(t, String(await mf.ready).replace(/\/$/, ""));
  assert.equal((await profile("set", "worker-one", "--purpose", "Build")).code, 0);
  assert.match((await profile("list")).stdout, /worker-one/);
  assert.deepEqual(await profile("remove", "worker-one"), { code: 0, stdout: "Profile removed.\n", stderr: "" });
  assert.doesNotMatch((await profile("list")).stdout, /worker-one/);
  const again = await profile("remove", "worker-one");
  assert.notEqual(again.code, 0);
  assert.match(again.stderr, /no profile of this agent/);
});

test("the CLI does not send the removal to a broker without the feature", { skip }, async (t) => {
  const methods = [];
  const server = createServer((request, response) => {
    methods.push(request.method);
    response.setHeader("Content-Type", "application/json");
    response.end(
      JSON.stringify({ ok: true, service: "coor", protocol: 1, version: "0.1.22", features: ["profiles"], last_seq: 0 }),
    );
  });
  await new Promise((resolve) => server.listen(0, "127.0.0.1", resolve));
  t.after(() => server.close());
  const profile = await cli(t, `http://127.0.0.1:${server.address().port}`);
  const answer = await profile("remove", "worker-one");
  assert.equal(answer.code, 3);
  assert.match(answer.stderr, /has no 'profile-remove'/);
  assert.deepEqual([...new Set(methods)], ["GET"]);
});
