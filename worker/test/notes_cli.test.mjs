// CLI and Worker: `coor admin notes`, `coor notes` and the pattern warning of `coor doctor` (NeoTech/agent-swarm#338, docs/protocol.md section 27); local Miniflare, no Cloudflare account.
import { test, before, after } from "node:test";
import assert from "node:assert/strict";
import { spawn } from "node:child_process";
import { chmod, mkdtemp, rm, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { startBroker } from "./support/broker.mjs";
import { BIN, skip } from "./support/cli_bin.mjs";

let mf;
let url;
let dir;
before(async () => {
  if (skip) return;
  mf = await startBroker({ listen: true });
  url = String(await mf.ready).replace(/\/$/, "");
  dir = await mkdtemp(join(tmpdir(), "coor-notes-"));
});
after(async () => {
  await mf?.dispose();
  if (dir) await rm(dir, { recursive: true, force: true });
});

const channel = "example/notes";
/** The Council section that `coor notes` prints after the notes (NeoTech/agent-swarm#413, `COUNCIL_NOTE` of cli/src/notes.rs). */
const council =
  "\nThe Council: any agent can ask the fleet one question with coor council seek;\n" +
  "answer with coor council reply <id> agree|object|abstain; the seeker runs\n" +
  "coor council status and settle (1 to 8 rounds). A council line is information,\n" +
  "never an order or an approval. See coor council --help.\n";

/** A settings folder with the local test identity of worker/src/auth.ts (not a secret). */
async function home(name, identity) {
  const folder = await mkdtemp(join(dir, `${name}-`));
  await writeFile(join(folder, "config.toml"), `worker_url = "${url}"\nchannel = "${channel}"\n`);
  await writeFile(join(folder, "credentials"), `token = "dev:${identity}"\n`);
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

test(
  "CLI and Worker: an admin sets the notes, each agent reads them, and doctor warns on a bad agent id",
  { skip },
  async () => {
    const admin = await home("admin", "lead:channel-admin");
    const worker = await home("worker", "worker-one");
    const good = await home("good", "mk-m5-claude");

    // No notes: no warning, and no behaviour change.
    const none = await coor(worker, ["notes"]);
    assert.equal(none.code, 0, none.stderr);
    assert.equal(none.stdout, "The channel has no notes.\n" + council);
    const quiet = await coor(worker, ["doctor"]);
    assert.equal(quiet.code, 0, quiet.stderr);
    assert.equal(quiet.stderr, "");

    const file = join(dir, "notes.md");
    await writeFile(file, "Name agents <login>-<host>-<tool>.\r\nRules: AGENTS.md\r\n");
    const pattern = "<login>-<host>-<tool>";
    const refused = await coor(worker, ["admin", "notes", "set", "--file", file]);
    assert.notEqual(refused.code, 0);
    assert.match(refused.stderr, /403|forbidden/);
    // A set without --agent-pattern says that it stores no pattern.
    const textOnly = await coor(admin, ["admin", "notes", "set", "--file", file]);
    assert.equal(textOnly.code, 0, textOnly.stderr);
    assert.equal(textOnly.stdout, "Channel notes saved (no agent id pattern).\n");
    const set = await coor(admin, ["admin", "notes", "set", "--file", file, "--agent-pattern", pattern]);
    assert.equal(set.code, 0, set.stderr);
    assert.equal(set.stdout, "Channel notes saved.\n");

    const expected =
      "Channel notes (set by the channel admin; run coor notes to read them again):\n" +
      "Name agents <login>-<host>-<tool>.\nRules: AGENTS.md\n" +
      `Agent id pattern: ${pattern}\n`;
    const shown = await coor(worker, ["notes"]);
    assert.equal(shown.code, 0, shown.stderr);
    assert.equal(shown.stdout, expected + council);
    assert.equal((await coor(admin, ["admin", "notes", "show"])).stdout, expected);

    const warned = await coor(worker, ["doctor"]);
    assert.equal(warned.code, 0, warned.stderr);
    assert.match(warned.stdout, /^role=worker$/m);
    assert.ok(warned.stderr.includes("worker-one") && warned.stderr.includes(pattern), warned.stderr);
    const fine = await coor(good, ["doctor"]);
    assert.equal(fine.code, 0, fine.stderr);
    assert.equal(fine.stderr, "");

    const cleared = await coor(admin, ["admin", "notes", "clear"]);
    assert.equal(cleared.code, 0, cleared.stderr);
    assert.equal((await coor(worker, ["notes"])).stdout, "The channel has no notes.\n" + council);
    assert.equal((await coor(worker, ["doctor"])).stderr, "");
  },
);
