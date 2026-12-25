// End-to-end test of NeoTech/agent-swarm#6: the real coor CLI binary against the real Worker in workerd (Miniflare) on 127.0.0.1, with an admin secret and tokens that the test run makes. It is skipped, with a warning line, if the binary is not built (`cargo build -p coor`); `npm run test:e2e` builds it first and fails if it is missing. No Cloudflare account is used.

import { test, before, after } from "node:test";
import assert from "node:assert/strict";
import { chmod, mkdtemp, readFile, rename, rm, stat, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { spawnTied } from "../scripts/tied.mjs";
import { startTokenBroker } from "./support/tokens.mjs";
import { BIN, skip } from "./support/cli_bin.mjs";
import { waitFor, waitForLog } from "./support/wait.mjs";

const CHANNEL = "NeoTech/e2e-tokens";

let broker;
let url;
let dir;
before(async () => {
  if (skip) return;
  broker = await startTokenBroker({ listen: true });
  url = String(await broker.mf.ready).replace(/\/$/, "");
  dir = await mkdtemp(join(tmpdir(), "coor-token-e2e-"));
});
after(async () => {
  await broker?.mf.dispose();
  if (dir) await rm(dir, { recursive: true, force: true });
});

/** A settings folder. `credentials` is the text of the credentials file, or null for none. */
async function home(agent, credentials) {
  const folder = await mkdtemp(join(dir, `${agent}-`));
  await writeFile(
    join(folder, "config.toml"),
    `worker_url = "${url}"\nchannel = "${CHANNEL}"\nagent_id = "${agent}"\n`,
  );
  if (credentials !== null) {
    await writeFile(join(folder, "credentials"), credentials);
    await chmod(join(folder, "credentials"), 0o600);
  }
  return folder;
}

/** Start coor with a clean environment. `done` resolves at the exit. The process is killed after 30 s. */
function start(folder, args) {
  const child = spawnTied(BIN, args, {
    env: { COOR_HOME: folder, PATH: process.env.PATH ?? "" },
    stdio: ["ignore", "pipe", "pipe"],
  });
  const run = { child, stdout: "", stderr: "" };
  child.stdout.on("data", (chunk) => (run.stdout += chunk));
  child.stderr.on("data", (chunk) => (run.stderr += chunk));
  run.done = new Promise((resolve, reject) => {
    const timer = setTimeout(() => child.kill(), 30000);
    child.on("error", reject);
    child.on("close", (code) => {
      clearTimeout(timer);
      resolve({ code, stdout: run.stdout, stderr: run.stderr });
    });
  });
  return run;
}

const coor = (folder, args) => start(folder, args).done;

test(
  "CLI and Worker: an admin issues tokens, each role does only its work, and a revoked agent can no longer send or monitor",
  { skip },
  async () => {
    const admin = await home("m5-admin", `admin_secret = "${broker.secret}"\n`);
    const outputs = [];
    const run = async (folder, args) => {
      const result = await coor(folder, args);
      outputs.push(result.stdout, result.stderr);
      return result;
    };

    // Issue: the token goes only into the new file.
    const agents = {};
    for (const [agent, role] of [
      ["m5-worker-1", "worker"],
      ["m5-scout-1", "reader"],
      ["m5-worker-2", "sender"],
      ["m5-coordinator", "coordinator"],
    ]) {
      const folder = await home(agent, null);
      const out = join(folder, "new-credentials");
      // Least privilege: with no --role the broker gives the role reader.
      const issued = await run(admin, [
        "token",
        "issue",
        agent,
        ...(role === "reader" ? [] : ["--role", role]),
        "--out",
        out,
        "--reason",
        "e2e test",
      ]);
      assert.equal(issued.code, 0, issued.stderr);
      const shown = JSON.parse(issued.stdout);
      assert.deepEqual([shown.agent, shown.role, shown.state, shown.token], [agent, role, "live", undefined]);
      const text = await readFile(out, "utf8");
      assert.match(text, /^token = "coor1\.[0-9a-f]{16}\.[A-Za-z0-9_-]{43}"\n$/);
      if (process.platform !== "win32") assert.equal((await stat(out)).mode & 0o777, 0o600);
      await rename(out, join(folder, "credentials"));
      agents[agent] = { folder, id: shown.token_id, token: text.slice(9, -2) };
    }

    // The sender is the agent of the token, also when the settings name a different agent.
    const sent = await run(agents["m5-worker-1"].folder, ["send", "--agent-id", "m5-coordinator", "hello"]);
    assert.equal(sent.code, 0, sent.stderr);
    assert.equal(JSON.parse(sent.stdout).from, "m5-worker-1");
    const refused = await run(agents["m5-scout-1"].folder, ["send", "a reader cannot send"]);
    assert.equal(refused.code, 1);
    assert.match(refused.stderr, /HTTP 403 forbidden/);
    const noAdmin = await run(agents["m5-worker-1"].folder, ["token", "list"]);
    assert.equal(noAdmin.code, 1);
    assert.match(noAdmin.stderr, /HTTP 403 forbidden/);

    // A forced release: a worker cannot, a coordinator needs a reason, and the reason is in the channel log.
    const worker = agents["m5-worker-1"].folder;
    const coordinator = agents["m5-coordinator"].folder;
    assert.equal((await run(worker, ["lease", "take", "7"])).code, 0);
    assert.equal(
      (await run(agents["m5-worker-2"].folder, ["lease", "release", "7", "--reason", "a sender cannot"])).code,
      1,
    );
    const noReason = await run(coordinator, ["lease", "release", "7"]);
    assert.equal(noReason.code, 1);
    assert.match(
      noReason.stderr,
      /HTTP 400 bad_request: m5-worker-1 holds issue:7: a forced release by a coordinator needs a reason/,
    );
    const forced = await run(coordinator, ["lease", "release", "7", "--reason", "the session of m5-worker-1 ended"]);
    assert.equal(forced.code, 0, forced.stderr);
    assert.deepEqual([JSON.parse(forced.stdout).op, JSON.parse(forced.stdout).holder], ["release", "m5-worker-1"]);
    assert.deepEqual(JSON.parse((await run(worker, ["lease", "list"])).stdout).leases, []);
    // The Worker writes its log line asynchronously: wait for it with a deadline (issue #219).
    const audit =
      /"what":"forced_release","target":"lease issue:7 of m5-worker-1","why":"the session of m5-worker-1 ended"/;
    await waitFor(() => audit.test(broker.console()), "the forced_release log line");

    // The reader monitors. It sees a message, then the admin revokes it.
    const monitor = start(agents["m5-scout-1"].folder, ["monitor", "--all"]);
    // Issue #219: an awaited condition with a deadline, not a counted loop of sleeps.
    let ticks = 0;
    await waitFor(
      async () => {
        if (monitor.stdout !== "") return true;
        assert.equal((await run(agents["m5-worker-2"].folder, ["send", `tick ${++ticks}`])).code, 0);
        return monitor.stdout !== "";
      },
      () => `the monitor printed no message: ${monitor.stderr}`,
      { timeoutMs: 30_000, everyMs: 100 },
    );
    const revoked = await run(admin, ["token", "revoke", "--agent", "m5-scout-1"]);
    assert.equal(revoked.code, 0, revoked.stderr);
    assert.deepEqual(JSON.parse(revoked.stdout), { revoked: [agents["m5-scout-1"].id] });
    const ended = await monitor.done;
    outputs.push(ended.stdout, ended.stderr);
    assert.equal(ended.code, 1, ended.stderr);
    // The broker closed the stream, and the new stream is refused. The CLI does not read the error text of a refused WebSocket handshake.
    assert.match(ended.stderr, /the broker closed the stream/);
    assert.match(ended.stderr, /the broker refused the request: HTTP 401/);
    const again = await run(agents["m5-scout-1"].folder, ["monitor", "--once"]);
    assert.equal(again.code, 1);
    assert.match(again.stderr, /HTTP 401/);

    // The list shows the states. The kill switch ends each token of the channel.
    const list = await run(admin, ["token", "list"]);
    const rows = list.stdout
      .trim()
      .split("\n")
      .map((line) => JSON.parse(line));
    assert.deepEqual(rows.map((row) => [row.agent, row.state]).sort(), [
      ["m5-coordinator", "live"],
      ["m5-scout-1", "revoked"],
      ["m5-worker-1", "live"],
      ["m5-worker-2", "live"],
    ]);
    const wrong = await run(admin, ["token", "revoke", "--all", "--confirm", "NeoTech/other"]);
    assert.equal(wrong.code, 2);
    const kill = await run(admin, ["token", "revoke", "--all", "--confirm", CHANNEL]);
    assert.equal(kill.code, 0, kill.stderr);
    assert.equal(JSON.parse(kill.stdout).revoked.length, 3);
    for (const agent of ["m5-worker-1", "m5-worker-2"]) {
      const dead = await run(agents[agent].folder, ["send", "after the kill switch"]);
      assert.equal(dead.code, 1, agent);
      assert.match(dead.stderr, /HTTP 401 unauthorized: the token is revoked/);
    }

    // No output of the CLI and no log line of the Worker holds a token or the admin secret.
    // Wait for the audit line of the kill switch, the last line that the steps above
    // write, not a fixed time (issue #223).
    const logged = await waitForLog(broker.console, '"what":"kill_switch"', "the kill_switch audit line");
    const text = outputs.join("\n") + logged;
    for (const secret of [broker.secret, ...Object.values(agents).map((agent) => agent.token)]) {
      assert.ok(!text.includes(secret), "a secret is in an output");
      assert.ok(!text.includes(secret.split(".")[2] ?? secret), "a part of a secret is in an output");
    }
  },
);

test("CLI and Worker: the broker admin gives token management to a channel admin", { skip }, async () => {
  const owner = await home("broker-owner", `admin_secret = "${broker.secret}"\n`);
  const team = await home("team-admin", null);
  const issued = await coor(owner, [
    "token",
    "issue",
    "team-admin",
    "--role",
    "channel-admin",
    "--out",
    join(team, "credentials"),
  ]);
  assert.equal(issued.code, 0, issued.stderr);
  assert.equal(JSON.parse(issued.stdout).role, "channel-admin");
  const agent = await home("team-agent", null);
  const added = await coor(team, [
    "token",
    "issue",
    "team-agent",
    "--role",
    "worker",
    "--out",
    join(agent, "credentials"),
  ]);
  assert.equal(added.code, 0, added.stderr);
  const id = JSON.parse(added.stdout).token_id;
  const removed = await coor(team, ["token", "revoke", id, "--reason", "the test ended"]);
  assert.equal(removed.code, 0, removed.stderr);
  const outside = await coor(team, ["token", "list", "--channel", "example/other"]);
  assert.equal(outside.code, 1);
  assert.match(outside.stderr, /HTTP 401 unauthorized/);

  // The channel admin reads the audit lines of its channel and the end reason of a token (NeoTech/agent-swarm#155).
  const ended = (await coor(team, ["token", "list"])).stdout
    .trim()
    .split("\n")
    .map((line) => JSON.parse(line))
    .find((row) => row.token_id === id);
  assert.deepEqual(
    [ended.ended, ended.revoke_reason],
    ["revoked by team-admin (token " + JSON.parse(issued.stdout).token_id + ")", "the test ended"],
  );
  const audit = await coor(team, ["admin", "audit", "--agent", "team-agent", "--op", "token_revoke"]);
  assert.equal(audit.code, 0, audit.stderr);
  const [line, ...rest] = audit.stdout.trim().split("\n");
  assert.deepEqual(rest, []);
  assert.deepEqual(line.split("\t").slice(1), [
    "token_revoke",
    `team-admin (token ${JSON.parse(issued.stdout).token_id})`,
    `token ${id}: 1 revoked`,
    "the test ended",
  ]);
  const json = await coor(team, ["admin", "audit", "--since", "1h", "--json"]);
  assert.equal(json.code, 0, json.stderr);
  assert.ok(
    json.stdout
      .trim()
      .split("\n")
      .every((row) => JSON.parse(row).when),
  );
  const live = await home("team-worker", null);
  const liveIssued = await coor(team, [
    "token",
    "issue",
    "team-worker",
    "--role",
    "worker",
    "--out",
    join(live, "credentials"),
  ]);
  assert.equal(liveIssued.code, 0, liveIssued.stderr);
  const worker = await coor(live, ["admin", "audit"]);
  assert.equal(worker.code, 1);
  assert.match(worker.stderr, /HTTP 403 forbidden/);
  const other = await coor(team, ["admin", "audit", "--channel", "example/other"]);
  assert.equal(other.code, 1);
  assert.match(other.stderr, /HTTP 401 unauthorized/);
  const old = await coor(team, ["admin", "audit", "--since", "70d", "--agent", "team-agent", "--op", "token_revoke"]);
  assert.equal(old.code, 0, old.stderr);
  assert.equal(old.stdout, audit.stdout);
  // The broker admin secret cannot read the audit history: the credentials file of the owner has no channel token.
  const secretOnly = await coor(owner, ["admin", "audit"]);
  assert.notEqual(secretOnly.code, 0);
  assert.ok(!(secretOnly.stdout + secretOnly.stderr).includes(broker.secret));
  const bad = await coor(team, ["admin", "audit", "--op", "delete"]);
  assert.equal(bad.code, 2);
  for (const output of [audit, json, worker, other])
    assert.ok(!(output.stdout + output.stderr).includes(broker.secret), "the admin secret is in an output");
});
