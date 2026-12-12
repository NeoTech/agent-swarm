// End-to-end test of NeoTech/agent-swarm#304: the real `coor runner` of an admin, a creating agent and a host against the Worker in workerd (Miniflare), with a fake GitHub on 127.0.0.1 and a shell script in place of actions/runner. Each token is made in the test run. Skipped when the binary is not built; no Cloudflare account, no GitHub.

import { test, before, after } from "node:test";
import assert from "node:assert/strict";
import { access, chmod, mkdir, mkdtemp, readFile, readdir, rm, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { replay } from "./support/broker.mjs";
import { BIN, skip as noBinary } from "./support/cli_bin.mjs";
import { runCli, startGitHub } from "./support/fake_github.mjs";
import { issueToken, startTokenBroker } from "./support/tokens.mjs";
import { waitFor } from "./support/wait.mjs";

const CHANNEL = "Example/Runner-E2E";
// The host side is for Linux and macOS.
const skip = noBinary || (process.platform === "win32" ? "coor runner add needs Linux or macOS" : false);

/** The runner of the test: it keeps what it got, calls the hook as actions/runner does, and waits when it must. */
const RUN_SH = `#!/bin/sh
printf '%s' "$ACTIONS_RUNNER_INPUT_JITCONFIG" > "$HOME/got-config"
env > "$HOME/got-env"
pwd > "$HOME/got-dir"
GITHUB_REPOSITORY=${CHANNEL} GITHUB_EVENT_NAME=pull_request "$ACTIONS_RUNNER_HOOK_JOB_STARTED" 2>> "$HOME/hook.log"
echo "pull_request $?" >> "$HOME/hook.log"
GITHUB_REPOSITORY=${CHANNEL} GITHUB_EVENT_NAME=workflow_dispatch "$ACTIONS_RUNNER_HOOK_JOB_STARTED" || exit 7
if [ -e "$HOME/slow" ]; then echo up > "$HOME/job-runs"; sleep 60; fi
exit 0
`;

let broker, url, dir, github;
const secrets = [];
const outputs = [];
before(async () => {
  if (skip) return;
  broker = await startTokenBroker({ listen: true });
  url = String(await broker.mf.ready).replace(/\/$/, "");
  dir = await mkdtemp(join(tmpdir(), "coor-runner-e2e-"));
  github = await startGitHub(CHANNEL);
});
after(async () => {
  await broker?.mf.dispose();
  await github?.close();
  if (dir) await rm(dir, { recursive: true, force: true });
});

/** The settings folder of one agent with a token of the broker. `run` starts coor in it. */
async function person(agent, role, extra = "", secretOnly = false) {
  const folder = await mkdtemp(join(dir, `${agent}-`));
  const { token } = await issueToken(broker.mf, broker.secret, agent, role, {}, { base: `${url}/v1/channels/${CHANNEL}` });
  secrets.push(token);
  await writeFile(
    join(folder, "config.toml"),
    `worker_url = "${url}"\nchannel = "${CHANNEL}"\nagent_id = "${agent}"\n`,
  );
  await writeFile(join(folder, "credentials"), secretOnly ? extra : `token = "${token}"\n${extra}`);
  await chmod(join(folder, "credentials"), 0o600);
  const env = {
    COOR_HOME: folder,
    HOME: folder,
    PATH: process.env.PATH ?? "",
    COOR_RUNNER_GITHUB_API: github.url,
    // A secret in the environment of coor: the job must not get it.
    GITHUB_TOKEN: "FAKE-environment-token",
  };
  const start = (line, ...more) => runCli(BIN, ["runner", ...line.split(" "), ...more], env, outputs);
  const run = (line, ...more) => start(line, ...more).done;
  const good = async (line, ...more) => {
    const answer = await run(line, ...more);
    assert.equal(answer.code, 0, `${line}: ${answer.stderr}`);
    return answer.stdout;
  };
  const refused = async (pattern, line, ...more) => {
    const answer = await run(line, ...more);
    assert.notEqual(answer.code, 0, line);
    assert.match(answer.stderr, pattern, line);
  };
  return { folder, token, start, run, good, refused };
}

const exists = (path) =>
  access(path).then(
    () => true,
    () => false,
  );

test("the whole path: turn on, approve, add and remove with one command, refusals, labels, and no secret in a text", { skip }, async () => {
  const boss = await person("boss", "admin");
  const root = await person("root", "reader", `admin_secret = "${broker.secret}"\n`, true);
  const team = await person("team", "channel-admin");
  const maker = await person("maker", "channel-admin", `[runner_tokens]\n"${CHANNEL.toLowerCase()}" = "${github.token}"\n`);
  const host = await person("host-one", "worker");
  const other = await person("host-two", "worker");
  secrets.push(github.token);
  const template = join(dir, "actions-runner");
  await mkdir(template);
  await writeFile(join(template, "run.sh"), RUN_SH, { mode: 0o755 });
  const add = ["--runner-dir", template, "--labels"];

  // Off until a person turns it on; each part is a setting of the channel.
  const makerKey = (await maker.good("key")).trim();
  const enrol = `enrol --creator maker --creator-fingerprint ${makerKey}`;
  const print = /Fingerprint: ([0-9a-f]{64})/.exec(await host.good(enrol))[1];
  await host.refused(/runners_off/, "add", ...add, "pr-test");
  await host.refused(/403 forbidden/, "config --creator host-one");
  const set = "config --creator maker --labels pr-test,big,cut --label-events workflow_dispatch";
  await team.good(set);
  await team.refused(/403 forbidden/, "config --protected cut");
  await boss.good("config --protected cut");
  await boss.refused(/Administration \(write\)[\s\S]*--confirm/, "config --wide-permission");
  await team.refused(/403 forbidden/, "config --wide-permission --confirm", CHANNEL);
  assert.match(await boss.good("config --wide-permission --confirm", CHANNEL), /wide permission/);
  assert.match(await root.good("config"), /Protected labels: cut\n/, "a folder with the admin secret only");
  assert.match(await root.good("list"), /host host-one: pending/);

  // An unapproved host is refused, and an approval needs the fingerprint that the host shows.
  await host.refused(/host_not_approved/, "add", ...add, "pr-test");
  await host.refused(/403 forbidden/, `approve host-one --fingerprint ${print} --labels pr-test`);
  await team.refused(/fingerprint/, `approve host-one --fingerprint ${"0".repeat(64)} --labels pr-test`);
  await team.good(`approve host-one --fingerprint ${print} --labels pr-test`);
  await other.good(enrol);
  await other.refused(/host_not_approved/, "add", ...add, "pr-test");
  // An unapproved label is refused: not of the channel, not of the host, and the protected one.
  await team.refused(/label_not_allowed/, `approve host-one --fingerprint ${print} --labels gpu`);
  for (const label of ["gpu", "big", "cut"]) await host.refused(/label_not_granted/, "add", ...add, label);
  assert.equal(github.made.length, 0, "no refused request reached GitHub");

  // The creating agent did not pin the key of the host: no runner.
  const served = (await maker.start("serve --interval 5")).child;
  try {
    await host.refused(/not_pinned/, "add", ...add, "pr-test");
    assert.equal(github.made.length, 0);
    await maker.good(`pin host-one --fingerprint ${print}`);

    // One command adds the runner, runs its job and removes it.
    const added = await host.good("add", ...add, "pr-test");
    const name = /^(coor-host-one-\S+) ended\.$/m.exec(added)[1];
    assert.deepEqual(
      github.made.map((runner) => [runner.name, runner.labels]),
      [[name, ["self-hosted", "pr-test"]]],
    );
    assert.equal(await readFile(join(host.folder, "got-config"), "utf8"), github.made[0].config);
    const env = await readFile(join(host.folder, "got-env"), "utf8");
    assert.ok(!env.includes("FAKE-environment-token") && !env.includes(host.token), "the job gets no token of coor");
    assert.match(await readFile(join(host.folder, "hook.log"), "utf8"), /does not take a job of this event\npull_request 1\n/);
    assert.equal(await exists((await readFile(join(host.folder, "got-dir"), "utf8")).trim()), false, "the files are gone");
    await waitFor(() => github.runners.length === 1, "the deletion of the ended runner on GitHub");

    // One command removes a runner that has a job, and the host stops it.
    await writeFile(join(host.folder, "slow"), "");
    const slow = host.start("add", ...add, "pr-test");
    await waitFor(() => exists(join(host.folder, "job-runs")), "the second job", { timeoutMs: 40_000 });
    const second = github.made[1].name;
    await other.refused(/not_owner/, "remove", second);
    assert.match(await host.good("remove", second), /removed, also on GitHub/);
    const stopped = await slow.done;
    assert.notEqual(stopped.code, 0);
    assert.match(stopped.stderr, /was stopped/);
    assert.deepEqual(github.runners.map((runner) => runner.name), ["machine-01"]);

    // The labels of an existing runner that coor did not make.
    const labels = () => github.runners[0].labels.filter((label) => label.type === "custom").map((label) => label.name);
    assert.equal(await team.good("labels machine-01 --add big"), "machine-01: pr-test -> big,pr-test\n");
    assert.deepEqual(labels().sort(), ["big", "pr-test"]);
    await team.good("labels machine-01 --remove big");
    assert.deepEqual(labels(), ["pr-test"]);
    await team.refused(/label_not_allowed/, "labels machine-01 --add gpu");
    await team.refused(/label_protected/, "labels machine-01 --add cut");
    await host.refused(/403 forbidden/, "labels machine-01 --add big");
    await boss.refused(/unknown_runner/, "labels machine-99 --add big");
    assert.deepEqual(labels(), ["pr-test"], "a refused change is no change");
    await boss.good("labels machine-01 --set cut,big");
    assert.deepEqual(labels().sort(), ["big", "cut"]);
    // The runner has a protected label now: each change needs an admin.
    await team.refused(/label_protected/, "labels machine-01 --set big");
    assert.deepEqual(labels().sort(), ["big", "cut"]);
    assert.match(await host.good("list"), /machine-01: online, labels (big,cut|cut,big)\n/);

    // A revoked host has no right, with the same key and token.
    await team.good("revoke host-one --reason", "the test ended");
    await host.refused(/host_not_approved/, "add", ...add, "pr-test");
  } finally {
    served.kill("SIGTERM");
  }

  // Who, which runner, the old and the new labels are in the audit.
  const base = `${url}/v1/channels/${CHANNEL}`;
  const audit = await (
    await broker.mf.dispatchFetch(`${base}/audit?limit=500`, { headers: { Authorization: `Bearer ${boss.token}` } })
  ).text();
  const change = JSON.parse(audit).entries.filter((entry) => JSON.stringify(entry).includes("machine-01"));
  assert.ok(change.some((entry) => /boss/.test(entry.who) && /pr-test.*(big|cut)/.test(entry.target)), audit);

  // No secret in the channel, the audit, the log lines or an output.
  const log = JSON.stringify((await replay(broker.mf, "?limit=500", { token: boss.token, base })).body);
  assert.ok(log.includes("runner_secret"), "the log has the unlock messages");
  const texts = { log, audit, console: broker.console(), output: outputs.join("\n") };
  for (const folder of [boss, team, maker, host, other]) {
    for (const file of await readdir(join(folder.folder, "runner")).catch(() => [])) {
      if (file.endsWith(".key")) secrets.push((await readFile(join(folder.folder, "runner", file), "utf8")).trim());
    }
  }
  assert.ok(secrets.length >= 9, "the tokens, the GitHub token and the private keys");
  for (const secret of [...secrets, broker.secret, ...github.made.map((runner) => runner.config)]) {
    for (const [where, text] of Object.entries(texts)) assert.ok(!text.includes(secret), `a secret is in ${where}`);
  }
});
