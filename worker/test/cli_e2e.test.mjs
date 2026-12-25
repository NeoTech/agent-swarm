// End-to-end test: the real coor CLI binary against the real Worker in workerd (Miniflare) on 127.0.0.1. It is skipped, with a warning line, if the binary is not built (`cargo build -p coor`); `npm run test:e2e` builds it first and fails if it is missing. No Cloudflare account is used.

import { test, before, after } from "node:test";
import assert from "node:assert/strict";
import { spawn } from "node:child_process";
import { randomUUID } from "node:crypto";
import { chmod, mkdtemp, rm, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { setTimeout as delay } from "node:timers/promises";
import { checkRoundTrip } from "../scripts/probe.mjs";
import { spawnTied } from "../scripts/tied.mjs";
import { heartbeat, startBroker } from "./support/broker.mjs";
import { BIN, skip } from "./support/cli_bin.mjs";
import { waitFor } from "./support/wait.mjs";

let mf;
let url;
let dir;
before(async () => {
  if (skip) return;
  mf = await startBroker({ listen: true });
  url = String(await mf.ready).replace(/\/$/, "");
  dir = await mkdtemp(join(tmpdir(), "coor-e2e-"));
});
after(async () => {
  await mf?.dispose();
  if (dir) await rm(dir, { recursive: true, force: true });
});

/** A settings folder for one agent. The token is the local test identity of worker/src/auth.ts. It is not a secret. */
async function home(agent, channel, workerUrl = url) {
  const folder = await mkdtemp(join(dir, `${agent}-`));
  await writeFile(
    join(folder, "config.toml"),
    `worker_url = "${workerUrl}"\nchannel = "${channel}"\nagent_id = "${agent}"\n`,
  );
  await writeFile(join(folder, "credentials"), `token = "dev:${agent}"\n`);
  await chmod(join(folder, "credentials"), 0o600);
  return folder;
}

/** Run coor with a clean environment. Fails after 30 s. */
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

const json = (run) => JSON.parse(run.stdout);

test("CLI and Worker: two agents race for one lease and exactly one wins", { skip }, async () => {
  const channel = "NeoTech/e2e-race";
  const homes = [await home("m5-worker-1", channel), await home("m5-worker-2", channel)];
  for (let round = 1; round <= 8; round++) {
    const runs = await Promise.all(homes.map((folder) => coor(folder, ["lease", "take", String(round)])));
    assert.deepEqual(
      runs.map((run) => run.code).sort(),
      [0, 4],
      `round ${round}: ${runs.map((run) => run.stderr).join(" | ")}`,
    );
    const won = runs.find((run) => run.code === 0);
    const lost = runs.find((run) => run.code === 4);
    assert.equal(lost.stdout, "");
    assert.ok(lost.stderr.includes(`${json(won).holder} holds issue:${round}`), lost.stderr);
  }
  const list = json(await coor(homes[0], ["lease", "list"]));
  assert.equal(list.leases.length, 8);
});

test(
  "CLI and Worker: take, renew by the holder only, release, the review lock and the overlap warning",
  { skip },
  async () => {
    const channel = "NeoTech/e2e-flow";
    const one = await home("m5-worker-1", channel);
    const two = await home("m5-worker-2", channel);
    const taken = await coor(one, ["lease", "take", "7", "--modules", "crates/post,docs/"]);
    assert.equal(taken.code, 0, taken.stderr);
    assert.deepEqual(json(taken).modules, ["crates/post", "docs"]);
    assert.equal((await coor(one, ["lease", "take", "7"])).code, 0, "the holder renews with a second take");
    assert.equal(json(await coor(one, ["lease", "renew", "7"])).leases[0].key, "issue:7");
    assert.equal((await coor(two, ["lease", "renew", "7"])).code, 4, "a different agent cannot renew");
    assert.equal((await coor(two, ["lease", "release", "7"])).code, 4, "a different agent cannot release");

    const overlap = await coor(two, ["lease", "take", "8", "--modules", "crates/post/src"]);
    assert.equal(overlap.code, 0, "an overlap is a warning");
    assert.equal(overlap.stderr, "coor lease: warning: your modules overlap the lease issue:7\n");

    const lock = await coor(one, ["lease", "take", "review", "--pr", "4410"]);
    assert.equal(lock.code, 0, lock.stderr);
    const busy = await coor(two, ["lease", "take", "review", "--pr", "4411"]);
    assert.equal(busy.code, 4);
    assert.ok(busy.stderr.includes("m5-worker-1 holds review"), busy.stderr);
    assert.equal((await coor(one, ["lease", "release", "review"])).code, 0);
    assert.equal((await coor(two, ["lease", "take", "review", "--pr", "4411"])).code, 0);

    const file = "file:.claude/PROCESS_VERSION";
    assert.equal((await coor(one, ["lease", "take", file])).code, 0);
    assert.equal((await coor(two, ["lease", "take", file])).code, 4);
    assert.equal((await coor(one, ["lease", "release", file])).code, 0, "the encoded key reaches the broker");
    assert.equal((await coor(one, ["lease", "release", "7"])).code, 0);
    assert.equal((await coor(one, ["lease", "release", "7"])).code, 4, "nothing to release");

    // `coor monitor --all --from 0` prints the lease and warning messages of the channel as the broker wrote them.
    const monitor = spawnTied(BIN, ["monitor", "--all", "--from", "0"], {
      env: { COOR_HOME: two, PATH: process.env.PATH ?? "" },
      stdio: ["ignore", "pipe", "pipe"],
    });
    let stdout = "";
    monitor.stdout.on("data", (chunk) => (stdout += chunk));
    try {
      // Ten messages: seven takes and releases before the last three lines, two warnings, and the last release.
      await waitFor(() => stdout.split("\n").length >= 11, "ten monitor lines", { timeoutMs: 30_000 });
    } finally {
      monitor.kill();
    }
    const lines = stdout
      .trim()
      .split("\n")
      .map((text) => JSON.parse(text));
    assert.deepEqual(
      lines.map((m) => m.seq),
      lines.map((_, i) => i + 1),
      "no gap and no repeat",
    );
    assert.deepEqual(
      lines.slice(0, 4).map((m) => [m.kind, m.from, m.to, m.lease?.op ?? m.event]),
      [
        ["lease", "m5-worker-1", "all", "take"],
        ["lease", "m5-worker-2", "all", "take"],
        ["event", "broker", "m5-worker-2", "lease_overlap"],
        ["event", "broker", "m5-worker-1", "lease_overlap"],
      ],
    );
    assert.equal(lines.length, 10);
    assert.equal(lines.filter((m) => m.lease?.op === "release").length, 3);
  },
);

test(
  "CLI and Worker: a lease expires when its heartbeat stops, and `coor lease renew` keeps one live",
  { skip },
  async () => {
    // This broker has a lease limit of 2 s (local test mode). The clock is still the broker clock only.
    const fast = await startBroker({ listen: true, bindings: { COOR_TEST_LEASE_TTL_MS: "2000" } });
    try {
      const fastUrl = String(await fast.ready).replace(/\/$/, "");
      const channel = "NeoTech/e2e-expiry";
      const silent = await home("m5-worker-1", channel, fastUrl);
      const busy = await home("m5-worker-2", channel, fastUrl);
      const waiting = await home("m5-worker-3", channel, fastUrl);
      const base = `http://localhost/v1/channels/${channel}`;
      // Agent 1 takes a lease and sends nothing. Agent 3 tries the key until the broker clock frees it.
      // Each verdict uses the broker clock in the answers, not the test clock (issue #219).
      const lost = await coor(silent, ["lease", "take", "1"]);
      assert.equal(lost.code, 0, lost.stderr);
      const freed = await waitFor(
        async () => {
          const tried = await coor(waiting, ["lease", "take", "1"]);
          assert.ok([0, 4].includes(tried.code), tried.stderr);
          return tried.code === 0 ? json(tried) : null;
        },
        "the key of the silent agent is free",
        { timeoutMs: 30_000, everyMs: 100 },
      );
      assert.ok(Date.parse(freed.taken_at) >= Date.parse(json(lost).expires_at), "not before the limit");
      assert.equal((await coor(silent, ["lease", "renew", "1"])).code, 4, "the lease of the silent agent is gone");

      // Agent 2 renews until the broker clock is past the first expiry of its lease; then agent 3
      // cannot take the key. A runner that stalls longer than the limit ends the lease correctly:
      // the broker clock proves the stall, and the check starts again with a new key.
      for (let attempt = 1; ; attempt++) {
        const key = String(1 + attempt);
        const taken = await coor(busy, ["lease", "take", key]);
        assert.equal(taken.code, 0, taken.stderr);
        const firstExpiry = Date.parse(json(taken).expires_at);
        let last = json(taken);
        let live = true;
        for (;;) {
          const renewed = await coor(busy, ["lease", "renew", key]);
          if (renewed.code !== 0) {
            assert.equal(renewed.code, 4, renewed.stderr);
            // The refusal is correct only if the lease ended: the broker no longer has it, and its clock is past the expiry.
            const beat = await heartbeat(fast, "m5-worker-2", { base });
            assert.ok(
              !beat.body.leases.some((lease) => lease.key === `issue:${key}`),
              "refused, but the lease is live",
            );
            assert.ok(Date.parse(beat.body.now) >= Date.parse(last.expires_at), `issue:${key} ended before its expiry`);
            live = false;
            break;
          }
          const now = Date.parse(json(renewed).now);
          const lease = json(renewed).leases.find((item) => item.key === `issue:${key}`);
          assert.ok(lease !== undefined, renewed.stdout);
          assert.ok(now < Date.parse(last.expires_at), `issue:${key} is live at ${now}, after ${last.expires_at}`);
          last = lease;
          if (now > firstExpiry) break;
          // Only a pace for the request rate. The verdict does not depend on it.
          await delay(100);
        }
        if (live) {
          const other = await coor(waiting, ["lease", "take", key]);
          if (other.code === 4) {
            assert.ok(other.stderr.includes(`m5-worker-2 holds issue:${key}`), other.stderr);
            break;
          }
          // Only a stall after the last renewal can free the key, and only after its expiry.
          assert.equal(other.code, 0, other.stderr);
          assert.ok(Date.parse(json(other).taken_at) >= Date.parse(last.expires_at), "two holders of one lease");
        }
        assert.ok(attempt < 5, "the runner stalled longer than 2000 ms in each of 5 attempts");
      }
    } finally {
      await fast.dispose();
    }
  },
);

test(
  "CLI and Worker: six agents run `coor next` at the same time; each issue has one holder and each lane holds its limit",
  { skip },
  async () => {
    const channel = "NeoTech/e2e-next";
    const agents = [1, 2, 3, 4, 5, 6].map((n) => `m5-worker-${n}`);
    const homes = await Promise.all(agents.map((agent) => home(agent, channel)));
    // A fake GitHub issue list. No GitHub call is made: `--issues` reads the file.
    const issue = (number, day, labels) => ({
      number,
      createdAt: `2026-10-${String(day).padStart(2, "0")}T00:00:00Z`,
      labels: labels.map((name) => ({ name })),
      comments: [],
    });
    const list = [
      issue(11, 9, ["bug", "P2"]),
      issue(12, 5, ["bug", "P1", "source:agent"]),
      issue(13, 7, ["bug", "P1"]),
      issue(14, 1, ["bug", "P1", "blocked"]),
      issue(21, 3, ["enhancement", "P6", "source:agent"]),
      issue(22, 8, ["enhancement", "P7"]),
      issue(23, 2, ["enhancement", "P4"]),
    ];
    const file = join(dir, "issues.json");
    await writeFile(file, JSON.stringify(list));
    const order = json(await coor(homes[0], ["next", "--issues", file, "--dry-run"]));
    assert.deepEqual(
      order.candidates.map((item) => item.issue),
      [13, 12, 11, 23, 22, 21],
      "the hand Pick of the list",
    );

    const runs = await Promise.all(homes.map((folder) => coor(folder, ["next", "--issues", file])));
    assert.deepEqual(runs.map((run) => run.code).sort(), [0, 0, 0, 0, 5, 5], runs.map((run) => run.stderr).join(" | "));
    const won = runs.filter((run) => run.code === 0).map(json);
    // Two slots in each lane: the two first issues of each lane, each with one holder.
    assert.deepEqual(won.map((lease) => lease.key).sort(), ["issue:12", "issue:13", "issue:22", "issue:23"]);
    assert.equal(new Set(won.map((lease) => lease.holder)).size, 4);
    for (const lost of runs.filter((run) => run.code === 5)) assert.equal(lost.stdout, "");
    const live = json(await coor(homes[0], ["lease", "list"]));
    assert.deepEqual(
      live.leases.map((lease) => [lease.key, lease.lane]),
      [
        ["issue:12", "bug"],
        ["issue:13", "bug"],
        ["issue:22", "enhancement"],
        ["issue:23", "enhancement"],
      ],
    );
    for (const lease of won) assert.equal(live.leases.find((item) => item.key === lease.key).holder, lease.holder);

    // A release frees a slot: the next call gives the next issue of that lane.
    const holder = homes[agents.indexOf(won.find((lease) => lease.key === "issue:13").holder)];
    assert.equal((await coor(holder, ["lease", "release", "13"])).code, 0);
    const again = await coor(homes[agents.indexOf(won.find((lease) => lease.key === "issue:12").holder)], [
      "next",
      "--issues",
      file,
    ]);
    assert.equal(again.code, 0, again.stderr);
    assert.equal(json(again).key, "issue:13");
    assert.equal(
      (await coor(holder, ["next", "--issues", file, "--lane", "bug"])).code,
      5,
      "the bug lane is full again",
    );
  },
);

test(
  "CLI and Worker: the shared agent skill uses shell commands for doctor and one-message monitor",
  { skip },
  async () => {
    const channel = "example/agent-compatibility";
    const sender = await home("sender", channel);
    const skill = await coor(sender, ["skill", "show"]);
    assert.equal(skill.code, 0, skill.stderr);
    assert.ok(skill.stdout.includes("### Codex, Grok Build and Google Antigravity (`AGENTS.md`)"));
    for (const agent of ["codex", "grok", "agy"]) {
      const folder = await home(agent, channel);
      const doctor = await coor(folder, ["doctor"]);
      assert.equal(doctor.code, 0, doctor.stderr);
      assert.match(doctor.stdout, /^role=worker$/m);
      const sent = await coor(sender, ["send", "--to", agent, "compatibility check"]);
      assert.equal(sent.code, 0, sent.stderr);
      const read = await coor(folder, ["monitor", "--once", "--from", String(json(sent).seq - 1)]);
      assert.equal(read.code, 0, read.stderr);
      assert.equal(json(read).body, "compatibility check");
    }
  },
);

test("the external probe sends and replays the same message through the CLI", { skip }, async () => {
  const channel = "example/_probe";
  const first = await home("probe-one", channel);
  const second = await home("probe-two", channel);
  const nonce = randomUUID();
  assert.equal(await checkRoundTrip(BIN, first, url, channel, nonce), true);
  assert.equal(await checkRoundTrip(BIN, second, url, channel, randomUUID()), true);
  // A lost confirmation can cause a retry after another host sent a message.
  assert.equal(await checkRoundTrip(BIN, first, url, channel, nonce), true);
});

test(
  "CLI and Worker: the fleet chooses a coordinator with 'coor lease take coordinator:main', and only it sets the hold",
  { skip },
  async () => {
    const channel = "NeoTech/e2e-coordinator";
    const homes = [await home("fleet-a", channel), await home("fleet-b", channel)];
    const runs = await Promise.all(homes.map((folder) => coor(folder, ["lease", "take", "coordinator:main"])));
    assert.deepEqual(runs.map((run) => run.code).sort(), [0, 4], runs.map((run) => run.stderr).join(" | "));
    const lead = runs.findIndex((run) => run.code === 0);
    assert.equal(json(runs[lead]).kind, "coordinator");
    const other = homes[1 - lead];
    const hold = (folder, value) => coor(folder, ["queue", "merge", "hold", "--hold", value, "--reason", "cut v1"]);
    const refused = await hold(other, "true");
    assert.notEqual(refused.code, 0);
    assert.ok(refused.stderr.includes("coordinator:main"), refused.stderr);
    assert.equal((await hold(homes[lead], "true")).code, 0);
    // The lead hands over: the next holder clears the hold.
    assert.equal((await coor(homes[lead], ["lease", "release", "coordinator:main"])).code, 0);
    assert.equal((await coor(other, ["lease", "take", "coordinator:main"])).code, 0);
    const cleared = await hold(other, "false");
    assert.equal(cleared.code, 0, cleared.stderr);
  },
);
