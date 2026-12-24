// The real CLI exports and restores a channel over the 8 MiB limit with two local workerd brokers; temporary private homes and generated credentials (issue #630).

import assert from "node:assert/strict";
import { spawn } from "node:child_process";
import { chmod, mkdtemp, readFile, rm, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { test } from "node:test";
import { exportParts, largeChannel } from "./support/backup.mjs";
import { BASE, listLeases, replay, send } from "./support/broker.mjs";
import { BIN, skip } from "./support/cli_bin.mjs";
import { issueToken, startTokenBroker } from "./support/tokens.mjs";

const CHANNEL = "NeoTech/Camcraft";

async function call(mf, token, path, value) {
  const response = await mf.dispatchFetch(`${BASE}/${path}`, {
    method: value === undefined ? "GET" : "POST",
    headers: { Authorization: `Bearer ${token}`, "Content-Type": "application/json" },
    ...(value === undefined ? {} : { body: JSON.stringify(value) }),
  });
  return { status: response.status, body: await response.json() };
}

function coor(home, args) {
  return new Promise((resolve, reject) => {
    const child = spawn(BIN, args, {
      env: { COOR_HOME: home, PATH: process.env.PATH ?? "" },
      stdio: ["ignore", "pipe", "pipe"],
      timeout: 60_000,
    });
    let stderr = "";
    child.stdout.resume();
    child.stderr.on("data", (chunk) => {
      stderr += chunk;
    });
    child.once("error", reject);
    child.once("close", (code) => resolve({ code, stderr }));
  });
}

test("the answer of a refused export or restore names its cause", async (t) => {
  const broker = await startTokenBroker();
  t.after(() => broker.mf.dispose());
  const { token } = await issueToken(broker.mf, broker.secret, "admin", "admin");
  const refused = async (path, value, code, words) => {
    const { status, body } = await call(broker.mf, token, path, value);
    assert.deepEqual([status, body.error.code], [409, code]);
    assert.match(body.error.message, words);
  };
  await refused("backup/restore", { format: 2 }, "operation_refused", /snapshot is not valid/);
  await refused("backup/restore", { format: 3, after: 1 }, "operation_refused", /no restore is in progress/);
  assert.equal((await send(broker.mf, { body: "one", nonce: "cause-nonce-0001" }, { token })).status, 201);
  const snapshot = (await call(broker.mf, token, "backup/export")).body;
  await refused("backup/restore", snapshot, "operation_refused", /empty channel/);
  assert.equal((await call(broker.mf, token, "recovery/begin", { id: "outage-0630" })).status, 200);
  await refused("backup/export", undefined, "outage_active", /outage marker/);
  await refused("backup/export", {}, "outage_active", /outage marker/);
});

test("CLI export and restore of a channel over the limit", { skip }, async (t) => {
  const source = await startTokenBroker({ listen: true });
  const target = await startTokenBroker({ listen: true });
  const root = await mkdtemp(join(tmpdir(), "coor-backup-parts-"));
  t.after(async () => {
    await Promise.all([source.mf.dispose(), target.mf.dispose()]);
    await rm(root, { recursive: true, force: true });
  });
  const homes = [];
  for (const broker of [source, target]) {
    const { token } = await issueToken(broker.mf, broker.secret, "admin", "admin");
    const home = await mkdtemp(join(root, "home-"));
    const url = JSON.stringify(String(await broker.mf.ready));
    await writeFile(join(home, "config.toml"), `worker_url = ${url}\nchannel = "${CHANNEL}"\nagent_id = "admin"\n`);
    await writeFile(join(home, "credentials"), `token = ${JSON.stringify(token)}\n`);
    await chmod(join(home, "credentials"), 0o600);
    homes.push({ home, token });
  }
  const [from, to] = homes;
  // Fill the source through its restore route: the message rate limit makes 1100 sends too slow.
  const now = Date.now();
  let answer;
  for (const part of exportParts(largeChannel(CHANNEL, now).backup, CHANNEL, now))
    answer = await call(source.mf, from.token, "backup/restore", part);
  assert.deepEqual(answer, { status: 200, body: { restored: true } });

  const whole = await call(source.mf, from.token, "backup/export");
  assert.deepEqual([whole.status, whole.body.error.code], [409, "backup_too_large"]);
  assert.match(whole.body.error.message, /at least [0-9]{7} bytes .* limit of one snapshot is 8388608 bytes/);

  const path = join(root, "large.json");
  const exported = await coor(from.home, ["backup", "export", path]);
  assert.equal(exported.code, 0, exported.stderr);
  const file = JSON.parse(await readFile(path, "utf8"));
  assert.equal(file.format, 3);
  assert.ok(file.parts.length >= 3);

  // A file with no last part restores nothing, and the target takes the complete file after it.
  const cutPath = join(root, "cut.json");
  await writeFile(cutPath, JSON.stringify({ ...file, parts: file.parts.slice(0, -1) }), { mode: 0o600 });
  const incomplete = await coor(to.home, ["backup", "restore", cutPath]);
  assert.equal(incomplete.code === 0, false);
  assert.match(incomplete.stderr, /not complete/);
  assert.equal((await replay(target.mf, "", { token: to.token })).body.last_seq, 0);

  const restored = await coor(to.home, ["backup", "restore", path]);
  assert.equal(restored.code, 0, restored.stderr);
  const page = (await replay(target.mf, "?after=1099", { token: to.token })).body;
  assert.equal(page.last_seq, 1100);
  assert.equal(page.messages[0].body, "1100".padEnd(8000, "x"));
  assert.equal((await listLeases(target.mf, undefined, { token: to.token })).body.leases[0].key, "issue:20");
  const retry = await send(target.mf, { body: "1".padEnd(8000, "x"), nonce: "backup-part-1" }, { token: to.token });
  assert.equal(retry.status, 200);
  assert.equal((await retry.json()).seq, 1);
});
