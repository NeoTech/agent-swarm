// Real CLI backup and recovery commands against local workerd; temporary private homes and generated credentials from issue #20.

import assert from "node:assert/strict";
import { chmod, mkdtemp, readFile, readdir, rm, stat, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { setTimeout as delay } from "node:timers/promises";
import { test } from "node:test";
import { spawnTied } from "../scripts/tied.mjs";
import { BASE, replay, send } from "./support/broker.mjs";
import { BIN, skip } from "./support/cli_bin.mjs";
import { issueToken, startTokenBroker } from "./support/tokens.mjs";
import { waitForLog } from "./support/wait.mjs";

async function home(root, url, token) {
  const folder = await mkdtemp(join(root, "home-"));
  await writeFile(
    join(folder, "config.toml"),
    `worker_url = ${JSON.stringify(url)}\nchannel = "NeoTech/Camcraft"\nagent_id = "admin"\n`,
  );
  await writeFile(join(folder, "credentials"), `token = ${JSON.stringify(token)}\n`);
  await chmod(join(folder, "credentials"), 0o600);
  return folder;
}

function launch(folder, args) {
  const child = spawnTied(BIN, args, {
    env: { COOR_HOME: folder, PATH: process.env.PATH ?? "" },
    stdio: ["ignore", "pipe", "pipe"],
  });
  let stdout = "",
    stderr = "";
  const result = new Promise((resolve, reject) => {
    const timer = setTimeout(() => child.kill(), 15_000);
    child.stdout.on("data", (chunk) => {
      stdout += chunk;
    });
    child.stderr.on("data", (chunk) => {
      stderr += chunk;
    });
    child.once("error", (error) => {
      clearTimeout(timer);
      reject(error);
    });
    child.once("close", (code) => {
      clearTimeout(timer);
      resolve({ code, stdout, stderr });
    });
  });
  return { child, result, stderr: () => stderr };
}

test("CLI export, restore, hourly watch and outage markers use a local broker", { skip }, async (t) => {
  const source = await startTokenBroker({ listen: true });
  const target = await startTokenBroker({ listen: true });
  const root = await mkdtemp(join(tmpdir(), "coor-backup-cli-"));
  t.after(async () => {
    await Promise.all([source.mf.dispose(), target.mf.dispose()]);
    await rm(root, { recursive: true, force: true });
  });
  const admin = await issueToken(source.mf, source.secret, "admin", "admin");
  const destination = await issueToken(target.mf, target.secret, "admin", "admin");
  const sourceHome = await home(root, String(await source.mf.ready), admin.token);
  const targetHome = await home(root, String(await target.mf.ready), destination.token);
  assert.equal(
    (await send(source.mf, { body: "message", nonce: "cli-backup-0001" }, { token: admin.token })).status,
    201,
  );
  const path = join(root, "snapshot.json");
  const exported = await launch(sourceHome, ["backup", "export", path]).result;
  assert.equal(exported.code, 0, exported.stderr);
  const text = await readFile(path, "utf8");
  assert.ok(!text.includes(admin.token) && !text.includes(source.secret));
  if (process.platform !== "win32") assert.equal((await stat(path)).mode & 0o777, 0o600);
  const restored = await launch(targetHome, ["backup", "restore", path]).result;
  assert.equal(restored.code, 0, restored.stderr);
  assert.equal((await replay(target.mf, "", { token: destination.token })).body.messages[0].body, "message");
  assert.equal((await launch(targetHome, ["backup", "restore", path]).result).code, 1);
  assert.equal((await launch(sourceHome, ["backup", "export", path]).result).code, 1);

  const begin = await launch(sourceHome, ["recovery", "begin", "cli-outage-0001"]).result;
  assert.equal(begin.code, 0, begin.stderr);
  assert.equal((await launch(sourceHome, ["backup", "export", join(root, "during-outage.json")]).result).code, 1);
  const end = await launch(sourceHome, ["recovery", "end", "cli-outage-0001"]).result;
  assert.equal(end.code, 0, end.stderr);

  const watchFolder = join(root, "watch");
  const watching = launch(sourceHome, ["backup", "watch", watchFolder]);
  t.after(() => watching.child.kill());
  // Wait for the line of the CLI, not for a name in the folder: the CLI links the snapshot to its final name
  // and then removes the partial file, so the folder has two names for a moment. The line comes after that.
  await waitForLog(watching.stderr, "wrote the private channel backup", "watch writes its first private snapshot", {
    timeoutMs: 10_000,
  });
  const files = await readdir(watchFolder);
  assert.equal(files.length, 1, "watch writes its first private snapshot");
  assert.match(files[0], /^channel-.*\.json$/, "the snapshot has its final name");
  await delay(100);
  assert.equal((await readdir(watchFolder)).length, 1, "watch waits after the first snapshot");
  watching.child.kill();
  const watched = await watching.result;
  assert.ok(watched.stderr.includes("wrote the private channel backup"));
  assert.ok(!watched.stderr.includes(admin.token));
  assert.equal(
    (await source.mf.dispatchFetch(`${BASE}/backup/export`, { headers: { Authorization: `Bearer ${admin.token}` } }))
      .status,
    200,
  );
});
