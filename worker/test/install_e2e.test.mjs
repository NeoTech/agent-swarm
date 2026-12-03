// End-to-end test of `coor install`: the real coor CLI uploads the built Worker (dist/) to a local mock of the Cloudflare REST API, and the uploaded modules and metadata then run in workerd (Miniflare). It is skipped if the binary is not built (`cargo build -p coor`). No Cloudflare account and no real token are used. Upload form: https://developers.cloudflare.com/workers/configuration/multipart-upload-metadata/.

import { test, before, after } from "node:test";
import assert from "node:assert/strict";
import { spawn } from "node:child_process";
import { randomBytes } from "node:crypto";
import { existsSync, readdirSync, readFileSync } from "node:fs";
import { chmod, mkdtemp, readFile, rm, writeFile } from "node:fs/promises";
import { createServer } from "node:http";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import { Miniflare } from "miniflare";

const exe = process.platform === "win32" ? "coor.exe" : "coor";
const BIN = process.env.COOR_BIN ?? fileURLToPath(new URL(`../../target/debug/${exe}`, import.meta.url));
const DIST = fileURLToPath(new URL("../dist", import.meta.url));
const skip = existsSync(BIN) ? false : `the coor binary is not built: run "cargo build -p coor" (looked for ${BIN})`;
const ACCOUNT = "0123456789abcdef0123456789abcdef";
/** A FAKE token, new for each run. It is not a credential of any service. */
const FAKE_TOKEN = `FAKE-cf-token-${randomBytes(12).toString("hex")}`;

let server;
let home;
const requests = [];

before(async () => {
  if (skip) return;
  home = await mkdtemp(join(tmpdir(), "coor-install-e2e-"));
  await writeFile(
    join(home, "cloudflare.json"),
    JSON.stringify([{ name: "test", account_id: ACCOUNT, api_token: FAKE_TOKEN }]),
  );
  await chmod(join(home, "cloudflare.json"), 0o600);
  server = createServer((req, res) => {
    const chunks = [];
    req.on("data", (chunk) => chunks.push(chunk));
    req.on("end", () => {
      requests.push({ method: req.method, url: req.url, headers: req.headers, body: Buffer.concat(chunks) });
      const scripts = `/client/v4/accounts/${ACCOUNT}/workers/scripts`;
      const result =
        req.url === scripts
          ? []
          : req.url === `/client/v4/accounts/${ACCOUNT}/workers/subdomain`
            ? { subdomain: "mock-team" }
            : {};
      res.writeHead(200, { "Content-Type": "application/json" });
      res.end(JSON.stringify({ success: true, errors: [], messages: [], result }));
    });
  });
  await new Promise((resolve) => server.listen(0, "127.0.0.1", resolve));
});
after(async () => {
  await new Promise((resolve) => (server ? server.close(resolve) : resolve()));
  if (home) await rm(home, { recursive: true, force: true });
});

/** Run coor with a clean environment. The user folder is the temporary one. Fails after 30 s. */
function coor(args) {
  return new Promise((resolve, reject) => {
    const env = {
      COOR_HOME: home,
      HOME: home,
      USERPROFILE: home,
      PATH: process.env.PATH ?? "",
      COOR_CF_API_URL: `http://127.0.0.1:${server.address().port}/client/v4`,
    };
    const child = spawn(BIN, args, { env, stdio: ["ignore", "pipe", "pipe"] });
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

/** Split a multipart/form-data body into { name, type, text } parts. */
function parseForm(contentType, body) {
  const boundary = /boundary=(.+)$/.exec(contentType)[1];
  const pieces = body.toString("utf8").split(`--${boundary}`);
  assert.equal(pieces.shift(), "");
  assert.equal(pieces.pop(), "--\r\n");
  return pieces.map((piece) => {
    const split = piece.indexOf("\r\n\r\n");
    const head = piece.slice(2, split);
    return {
      name: /name="([^"]+)"/.exec(head)[1],
      type: /Content-Type: (.+)/.exec(head)[1].trim(),
      text: piece.slice(split + 4, -2),
    };
  });
}

test("the build output is a flat set of ES modules that import each other by file name", () => {
  const files = readdirSync(DIST).filter((name) => name.endsWith(".js"));
  assert.ok(files.includes("index.js"));
  for (const file of files) {
    const text = readFileSync(join(DIST, file), "utf8");
    for (const match of text.matchAll(/^(?:import|export)\b[^;]*?\bfrom\s+"([^"]+)"/gm)) {
      assert.match(match[1], /^\.\/[A-Za-z0-9_.-]+\.js$/, `${file} imports ${match[1]}`);
      assert.ok(files.includes(match[1].slice(2)), `${file} imports ${match[1]}, which is not in dist/`);
    }
  }
});

test("the CLI and the Worker build have one rolling version", { skip }, async () => {
  // NeoTech/agent-swarm#23. If this fails, the two were built from different commits: run "npm run build" and "cargo build -p coor".
  const built = JSON.parse(readFileSync(join(DIST, "version.json"), "utf8"));
  const run = await coor(["--version"]);
  assert.equal(run.code, 0, run.stderr);
  assert.equal(run.stdout, `coor ${built.version} (protocol 1)\n`);
});

test("coor install uploads a Worker that runs: health answers and each caller is refused", { skip }, async () => {
  const built = JSON.parse(readFileSync(join(DIST, "version.json"), "utf8"));
  const run = await coor(["install", "--bundle", DIST]);
  assert.equal(run.code, 0, run.stderr);
  const adminFile = await readFile(join(home, "credentials-admin"), "utf8");
  const admin = /^admin_secret = "([0-9a-f]{64})"\n$/.exec(adminFile)[1];
  for (const text of [run.stdout, run.stderr]) {
    assert.ok(!text.includes(FAKE_TOKEN), "the output holds the FAKE token");
    assert.ok(!text.includes(admin), "the output holds the admin secret");
  }
  assert.match(run.stdout, /^broker URL: https:\/\/coor-broker\.mock-team\.workers\.dev$/m);
  for (const request of requests) {
    assert.equal(request.headers.authorization, `Bearer ${FAKE_TOKEN}`);
    assert.ok(
      !request.url.includes(FAKE_TOKEN) && !request.body.includes(FAKE_TOKEN),
      `${request.method} ${request.url}`,
    );
  }
  const upload = requests.find((request) => request.method === "PUT" && request.url.endsWith("/scripts/coor-broker"));
  const parts = parseForm(upload.headers["content-type"], upload.body);
  const metadata = JSON.parse(parts[0].text);
  const modules = parts.slice(1);
  assert.deepEqual(
    modules.map((part) => part.name).sort(),
    readdirSync(DIST)
      .filter((name) => name.endsWith(".js"))
      .sort(),
  );
  assert.equal(modules[0].name, metadata.main_module);
  for (const part of modules) {
    assert.equal(part.type, "application/javascript+module");
    assert.equal(part.text, readFileSync(join(DIST, part.name), "utf8"), `${part.name} is uploaded byte for byte`);
  }
  const secret = JSON.parse(requests.find((request) => request.url.endsWith("/secrets")).body.toString("utf8"));
  assert.deepEqual(secret, { name: "COOR_ADMIN_SECRET", text: admin, type: "secret_text" });

  // Run the upload as Cloudflare does: the modules by name, and the bindings of the metadata.
  const object = metadata.bindings.find((binding) => binding.type === "durable_object_namespace");
  const vars = Object.fromEntries(
    metadata.bindings.filter((binding) => binding.type === "plain_text").map((binding) => [binding.name, binding.text]),
  );
  assert.ok(metadata.migrations.new_sqlite_classes.includes(object.class_name), "the class has SQLite storage");
  assert.equal(vars.COOR_VERSION, built.version, "the install records the rolling version of the build");
  assert.match(vars.COOR_DEPLOYED_AT, /^\d{4}-\d{2}-\d{2}T\d{2}:\d{2}:\d{2}Z$/);
  assert.ok(!("COOR_DEV_AUTH" in vars), "the local test identity is never deployed");
  const mf = new Miniflare({
    modules: modules.map((part) => ({ type: "ESModule", path: part.name, contents: part.text })),
    compatibilityDate: metadata.compatibility_date,
    durableObjects: { [object.name]: { className: object.class_name, useSQLite: true } },
    bindings: { ...vars, [secret.name]: secret.text },
  });
  try {
    const health = await mf.dispatchFetch("http://localhost/health");
    assert.equal(health.status, 200);
    const text = await health.text();
    const { last_seq, broker_time, features, ...build } = JSON.parse(text);
    assert.equal(last_seq, 0);
    assert.ok(Array.isArray(features) && features.includes("preflight"), "health lists the broker features (#276)");
    assert.ok(Number.isFinite(Date.parse(broker_time)));
    assert.deepEqual(build, {
      ok: true,
      service: "coor",
      protocol: 1,
      version: built.version,
      commit: built.commit,
      deployed_at: vars.COOR_DEPLOYED_AT,
    });
    assert.ok(!text.includes(admin), "health shows the admin secret");
    // A deployed broker has no local test identity: the test token is refused.
    const refused = await mf.dispatchFetch("http://localhost/v1/channels/NeoTech/Camcraft/messages", {
      headers: { Authorization: "Bearer dev:m5-worker-1" },
    });
    assert.equal(refused.status, 401);
    await refused.arrayBuffer();
  } finally {
    await mf.dispose();
  }
});
