// The roles of the merge train operations of NeoTech/agent-swarm#349 over HTTP, in local workerd through Miniflare: the ci-reporter token reports a gate run and nothing else; a worker cannot report; the train lease goes to the agent of the token. Each secret and token is made in the test run. No Cloudflare account and no GitHub.

import { test, before, after } from "node:test";
import assert from "node:assert/strict";
import { issueToken, startTokenBroker } from "./support/tokens.mjs";

const head = (pr) => pr.toString(16).padStart(40, "a");
const sha = (n) => n.toString(16).padStart(40, "0");
let broker;
before(async () => {
  broker = await startTokenBroker();
});
after(async () => {
  await broker?.mf.dispose();
});

async function queue(base, token, body) {
  const res = await broker.mf.dispatchFetch(`${base}/queue`, {
    method: "POST",
    headers: { Authorization: `Bearer ${token}`, "Content-Type": "application/json" },
    body: JSON.stringify(body),
  });
  return { status: res.status, body: await res.json().catch(() => null) };
}

test("a train over HTTP: the ci-reporter reports the gate run, a worker cannot, and the holder lands", async () => {
  const base = "http://localhost/v1/channels/example/train-http";
  const admin = await issueToken(broker.mf, broker.secret, "boss", "admin", {}, { base });
  const merger = await issueToken(broker.mf, broker.secret, "merger", "worker", {}, { base });
  const reviewer = await issueToken(broker.mf, broker.secret, "reviewer", "worker", {}, { base });
  const ci = await issueToken(broker.mf, broker.secret, "ci-main", "ci-reporter", {}, { base });
  const id = (kind, pr) => ({ kind, pr, head: head(pr), base: "main" });
  for (const pr of [1, 2]) {
    assert.equal((await queue(base, reviewer.token, { op: "enqueue", ...id("review", pr), host: "h1" })).status, 201);
    const lease = await queue(base, reviewer.token, { op: "next", ...id("review", pr) });
    const release = { op: "release", ...id("review", pr), lease_id: lease.body.lease_id, verdict: "clean" };
    assert.equal((await queue(base, reviewer.token, release)).status, 200);
    assert.equal((await queue(base, merger.token, { op: "enqueue", ...id("merge", pr) })).status, 201);
  }
  const rules = { op: "rules", kind: "merge", require_clean_review: true, train: true, reason: "train" };
  assert.equal((await queue(base, merger.token, rules)).status, 403, "only an admin turns train mode on");
  assert.equal((await queue(base, admin.token, rules)).status, 200);
  const formed = await queue(base, merger.token, { op: "next", kind: "merge", base: "main" });
  assert.equal(formed.status, 201, JSON.stringify(formed.body));
  let t = formed.body.train;
  assert.equal(t.agent, "merger");
  const lease = { kind: "merge", base: "main", train: t.id, lease_id: t.lease_id };
  const candidate = sha(77);
  const built = { op: "train_built", ...lease, base_head: sha(1), candidate, prs: [1, 2] };
  assert.equal((await queue(base, ci.token, built)).status, 403, "a ci-reporter cannot build");
  assert.equal((await queue(base, merger.token, built)).status, 200);
  const report = { op: "train_result", kind: "merge", base: "main", train: t.id, candidate, run: 5, result: "green" };
  assert.equal((await queue(base, merger.token, report)).status, 403, "a worker cannot report a gate run");
  const started = { op: "train_started", kind: "merge", base: "main", train: t.id, candidate, run: 5 };
  assert.equal((await queue(base, ci.token, started)).status, 200);
  const green = await queue(base, ci.token, report);
  assert.equal(green.status, 200);
  assert.equal(green.body.train.state, "green");
  const stop = { op: "train_stop", kind: "merge", base: "main", train: t.id, reason: "x" };
  assert.equal((await queue(base, ci.token, stop)).status, 403, "a ci-reporter cannot stop a train");
  let mainHead = sha(1);
  for (const pr of [1, 2]) {
    assert.equal((await queue(base, merger.token, { op: "check", ...lease, pr, head: head(pr) })).status, 200);
    mainHead = sha(900 + pr);
    const land = { op: "train_land", ...lease, pr, head: head(pr), main_head: mainHead };
    t = (await queue(base, merger.token, land)).body.train;
  }
  const done = await queue(base, merger.token, { op: "train_done", ...lease, main_head: mainHead, tree_match: true });
  assert.equal(done.body.train.state, "landed");
  const list = await queue(base, merger.token, { op: "list", kind: "merge" });
  assert.deepEqual([list.body.trains, list.body.entries.filter((e) => e.kind === "merge")], [[], []]);
  for (const token of [admin.token, merger.token, reviewer.token, ci.token])
    assert.ok(!broker.console().includes(token), "no token in a log line");
});
