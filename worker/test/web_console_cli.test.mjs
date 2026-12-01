// Web sends through local workerd and the Rust CLI parser; WHATWG Fetch and docs/protocol.md, no real credentials or homes.
import assert from "node:assert/strict";
import { execFile } from "node:child_process";
import { createHash, randomBytes } from "node:crypto";
import { chmod, mkdtemp, rm, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { promisify } from "node:util";
import { test } from "node:test";
import { BASE, startBroker } from "./support/broker.mjs";
import { BIN, skip } from "./support/cli_bin.mjs";
import { issueToken, newAdminSecret } from "./support/tokens.mjs";
import { browser } from "./helpers/web_console_browser.mjs";

const run = promisify(execFile);
test("web sends reach the CLI parser and the sender's Recent messages", { skip }, async (t) => {
  const password = randomBytes(32).toString("base64url");
  const secret = newAdminSecret();
  const mf = await startBroker({
    listen: true,
    devAuth: false,
    bindings: {
      COOR_ADMIN_SECRET: secret,
      COOR_WEB_CONSOLE_AUTH: `operator:${createHash("sha256").update(password).digest("hex")}`,
    },
  });
  t.after(() => mf.dispose());
  const folder = await mkdtemp(join(tmpdir(), "coor-web-parser-"));
  t.after(() => rm(folder, { recursive: true, force: true }));
  const reader = await issueToken(mf, secret, "reader", "reader");
  await writeFile(
    join(folder, "config.toml"),
    `worker_url = ${JSON.stringify(String(await mf.ready))}\nchannel = "NeoTech/Camcraft"\nagent_id = "reader"\n`,
  );
  await writeFile(join(folder, "credentials"), `token = ${JSON.stringify(reader.token)}\n`);
  await chmod(join(folder, "credentials"), 0o600);
  const headers = { Authorization: `Basic ${Buffer.from(`operator:${password}`).toString("base64")}` };
  const base = BASE.replace("http:", "https:");
  const sent = await mf.dispatchFetch(`${base}/messages`, {
    method: "POST",
    headers: { ...headers, "Content-Type": "application/json" },
    body: JSON.stringify({ to: "all", body: "Check the build.", nonce: "web-cli-parser-130" }),
  });
  assert.equal(sent.status, 201);
  const message = await sent.json();
  assert.equal(message.from, "web-console-operator");
  const result = await run(BIN, ["monitor", "--once", "--from", "0"], {
    env: { COOR_HOME: folder, PATH: process.env.PATH ?? "" },
    timeout: 15_000,
  });
  assert.equal(result.stderr, "");
  assert.deepEqual(JSON.parse(result.stdout), message);
  const snapshot = await (await mf.dispatchFetch(`${base}/console?after=0`, { headers })).json();
  const ui = await browser({
    channels: ["NeoTech/Camcraft"],
    writable: true,
    snapshot: async () => ({ ok: true, json: async () => snapshot }),
  });
  assert.match(ui.el("messages").textContent, /web-console-operator/);
  assert.match(ui.el("messages").textContent, /Check the build\./);
  assert.doesNotMatch(ui.el("messages").textContent, /Warning:/);
});
