// End-to-end test of NeoTech/agent-swarm#355: the real `coor preflight`, `coor doctor`, `coor who` and `coor model` with a local model endpoint (a node stub of GET /v1/models on 127.0.0.1) against the Worker in workerd (Miniflare). Skipped when the binary is not built; no Cloudflare account, no model server.

import { test, before, after } from "node:test";
import assert from "node:assert/strict";
import { spawn } from "node:child_process";
import { createServer } from "node:http";
import { chmod, mkdtemp, rm, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { openStream, startBroker } from "./support/broker.mjs";
import { BIN, skip } from "./support/cli_bin.mjs";

const CHANNEL = "NeoTech/e2e-model";
let mf, url, dir;
before(async () => {
  if (skip) return;
  mf = await startBroker({ listen: true });
  url = String(await mf.ready).replace(/\/$/, "");
  dir = await mkdtemp(join(tmpdir(), "coor-model-"));
});
after(async () => {
  await mf?.dispose();
  if (dir) await rm(dir, { recursive: true, force: true });
});

/** A settings folder whose host limits always pass and whose usage is low, with a `[model]` table. */
async function home(agent, model) {
  const folder = await mkdtemp(join(dir, `${agent}-`));
  const usage = join(folder, "usage.mjs");
  await writeFile(usage, 'console.log("Current session: 10% used");\n');
  await writeFile(
    join(folder, "config.toml"),
    `worker_url = "${url}"\nchannel = "${CHANNEL}"\nagent_id = "${agent}"\n\n` +
      "[preflight]\nmin_disk_gb = 0\nmax_load = 1e9\nmin_memory_mb = 0\nmax_swap_percent = 100\n\n" +
      `[preflight.usage.claude]\ncommand = ${JSON.stringify([process.execPath, usage])}\nlimits = ["Current session"]\nrequired = ["Current session"]\n\n` +
      model,
  );
  await writeFile(join(folder, "credentials"), `token = "dev:${agent}"\n`);
  await chmod(join(folder, "credentials"), 0o600);
  return folder;
}

function coor(folder, args) {
  return new Promise((resolve, reject) => {
    const child = spawn(BIN, args, {
      env: { COOR_HOME: folder, PATH: process.env.PATH ?? "" },
      stdio: ["ignore", "pipe", "pipe"],
    });
    let stdout = "",
      stderr = "";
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

/** A stub OpenAI-compatible server on `port` that lists `ids`. */
function modelServer(port, ids) {
  const server = createServer((request, response) => {
    if (request.url !== "/v1/models") return response.writeHead(404).end("not found");
    response.writeHead(200, { "Content-Type": "application/json" });
    response.end(JSON.stringify({ object: "list", data: ids.map((id) => ({ id, object: "model" })) }));
  });
  return new Promise((resolve) => server.listen(port, "127.0.0.1", () => resolve(server)));
}

test("a local agent: WAIT with the reason while the endpoint is down, READY when it comes back", { skip }, async () => {
  // A free port with nothing on it.
  const probe = await modelServer(0, []);
  const port = probe.address().port;
  await new Promise((resolve) => probe.close(resolve));
  const endpoint = `127.0.0.1:${port}`;
  const folder = await home(
    "local-1",
    `[model]\nclass = "local"\nid = "qwen3-35b-a3b"\nendpoint = "${endpoint}"\ntimeout = 5\n`,
  );
  const stream = await openStream(mf, { agent: "local-1", base: `${url}/v1/channels/${CHANNEL}` });
  const readerHome = await home("reader-1", "");

  const down = await coor(folder, ["preflight"]);
  assert.equal(down.code, 20, down.stderr);
  assert.equal(down.stdout, `WAIT endpoint down: ${endpoint} port closed retry=60\n`);
  const doctor = await coor(folder, ["doctor"]);
  assert.equal(doctor.code, 0, doctor.stderr);
  assert.match(doctor.stdout, new RegExp(`model=local qwen3-35b-a3b\nendpoint=down ${endpoint} port closed\n`));
  let who = await coor(readerHome, ["who"]);
  assert.equal(who.code, 0, who.stderr);
  assert.ok(who.stdout.includes(`  model: local qwen3-35b-a3b · endpoint down: ${endpoint} port closed\n`), who.stdout);

  const server = await modelServer(port, ["qwen3-35b-a3b"]);
  try {
    const up = await coor(folder, ["preflight"]);
    assert.equal(up.code, 0, up.stderr);
    assert.equal(up.stdout, "READY full\n");
    who = await coor(readerHome, ["who"]);
    assert.ok(who.stdout.includes(`  model: local qwen3-35b-a3b · endpoint up: ${endpoint}\n`), who.stdout);
    const check = await coor(folder, ["model", "check"]);
    assert.equal(check.code, 0, check.stderr);
    assert.equal(check.stdout, `model=local qwen3-35b-a3b\nendpoint up: ${endpoint}\n`);
  } finally {
    await new Promise((resolve) => server.close(resolve));
    stream.ws.close();
  }

  const recorded = await coor(folder, ["model", "record", "pr", "--role", "worker", "--count", "2"]);
  assert.equal(recorded.code, 0, recorded.stderr);
  assert.equal(recorded.stdout, "recorded pr x2 for qwen3-35b-a3b as worker\n");
  const summary = await coor(readerHome, ["model", "summary", "--json"]);
  assert.equal(summary.code, 0, summary.stderr);
  assert.deepEqual(JSON.parse(summary.stdout).tally, [
    {
      model_id: "qwen3-35b-a3b",
      model_class: "local",
      role: "worker",
      task: 0,
      pr: 2,
      finding: 0,
      rework: 0,
      contradicted: 0,
    },
  ]);
});

test("an endpoint with credentials stops coor preflight before any request", { skip }, async () => {
  const folder = await home(
    "local-2",
    `[model]\nclass = "local"\nid = "q"\nendpoint = "http://user:hunter2@127.0.0.1:9"\n`,
  );
  const answer = await coor(folder, ["preflight"]);
  assert.notEqual(answer.code, 0);
  assert.notEqual(answer.code, 20);
  assert.match(answer.stderr, /credentials/);
  assert.doesNotMatch(answer.stdout + answer.stderr, /hunter2/);
});
