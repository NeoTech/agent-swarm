// The link chain of NeoTech/agent-swarm#188 through the Worker in local workerd (Miniflare): take, link, log, queue enqueue and lease list.

import { test } from "node:test";
import assert from "node:assert/strict";
import { auth, listLeases, replay, startBroker, take } from "./support/broker.mjs";

const HEAD = "b".repeat(40);

test("a lease links its branch and PR, the log keeps the link, and the list shows the chain", async (t) => {
  const mf = await startBroker();
  t.after(() => mf.dispose());
  const base = "http://localhost/v1/channels/example/links";
  const queue = async (input, agent = "agent-a") => {
    const response = await mf.dispatchFetch(`${base}/queue`, {
      method: "POST",
      headers: { ...auth(agent), "Content-Type": "application/json" },
      body: JSON.stringify(input),
    });
    return { status: response.status, body: await response.json() };
  };

  // An old client: no link fields in the answer, no new fields in the list.
  const old = await take(mf, "agent-b", { key: "issue:187", kind: "work" }, { base });
  assert.equal(old.status, 201);
  assert.equal(Object.hasOwn(old.body, "branch"), false);
  assert.equal(Object.hasOwn(old.body, "pr"), false);

  const first = await take(mf, "agent-a", { key: "issue:188", kind: "work", branch: "issue/188-link" }, { base });
  assert.equal(first.status, 201);
  assert.equal(first.body.branch, "issue/188-link");
  // A take with a pull request later sets the link: one `lease` message, the lease id stays.
  const linked = await take(mf, "agent-a", { key: "issue:188", kind: "work", pr: 202 }, { base });
  assert.equal(linked.status, 200);
  assert.deepEqual([linked.body.branch, linked.body.pr], ["issue/188-link", 202]);
  assert.equal(linked.body.lease_id, first.body.lease_id);
  // The same take again is a plain renew and writes nothing.
  assert.equal((await take(mf, "agent-a", { key: "issue:188", kind: "work", pr: 202 }, { base })).status, 200);
  const messages = (await replay(mf, "", { base })).body.messages.filter((m) => m.kind === "lease");
  assert.deepEqual(
    messages.map((m) => m.body),
    [
      "agent-b took issue:187 (work)",
      "agent-a took issue:188 (work), linked to branch issue/188-link",
      "agent-a linked issue:188 to branch issue/188-link and pull request 202",
    ],
  );
  assert.equal(messages[2].lease.pr, 202);

  // Bad links are refused at the edge.
  for (const body of [
    { key: "issue:188", kind: "work", branch: "a..b" },
    { key: "issue:188", kind: "work", pr: 0 },
    { key: "file:a", kind: "file", branch: "main" },
  ])
    assert.equal((await take(mf, "agent-a", body, { base })).status, 400, JSON.stringify(body));

  const review = { kind: "review", pr: 202, head: HEAD, base: "main", host: "host-a", branch: "issue/188-link" };
  const queued = await queue({ ...review, op: "enqueue" }, "agent-r");
  assert.equal(queued.status, 201);
  assert.equal(queued.body.branch, "issue/188-link");
  assert.equal((await queue({ ...review, op: "enqueue", branch: "a b" }, "agent-r")).status, 400);
  assert.equal((await queue({ kind: "merge", pr: 202, head: HEAD, base: "main", op: "enqueue" })).status, 201);

  const listed = (await listLeases(mf, "agent-a", { base })).body;
  const mine = listed.leases.find((l) => l.key === "issue:188");
  assert.deepEqual([mine.branch, mine.pr], ["issue/188-link", 202]);
  assert.equal(mine.review_slot.key, "review:202");
  assert.equal(mine.review_slot.branch, "issue/188-link");
  assert.equal(mine.merge_entry.key, "merge:main");
  assert.equal(mine.merge_entry.pr, 202);
  const theirs = listed.leases.find((l) => l.key === "issue:187");
  assert.equal(Object.hasOwn(theirs, "review_slot"), false, "a lease with no link gets no chain");
  assert.ok(Array.isArray(listed.queue.entries), "the queue snapshot stays in the answer");
});

test("a branch that holds a token form is refused on a lease take and on an enqueue, and nothing is stored", async (t) => {
  const mf = await startBroker();
  t.after(() => mf.dispose());
  const base = "http://localhost/v1/channels/example/link-tokens";
  // Fixed test texts of the token forms (worker/src/token_rules.ts). They are not secrets. Each one also obeys the branch rule.
  const branches = [
    `issue/coor1.${"0123456789abcdef"}.${"A".repeat(43)}`,
    `ghp_${"a".repeat(36)}`,
    `fix/github_pat_${"B1".repeat(20)}`,
  ];
  for (const branch of branches) {
    const answer = await take(mf, "agent-a", { key: "issue:188", kind: "work", branch }, { base });
    assert.equal(answer.status, 400, branch);
    const response = await mf.dispatchFetch(`${base}/queue`, {
      method: "POST",
      headers: { ...auth("agent-a"), "Content-Type": "application/json" },
      body: JSON.stringify({ op: "enqueue", kind: "merge", pr: 202, head: HEAD, base: "main", branch }),
    });
    assert.equal(response.status, 400, branch);
    assert.equal(JSON.stringify(await response.json()).includes(branch), false, "the answer does not repeat the text");
  }
  const listed = (await listLeases(mf, "agent-a", { base })).body;
  assert.deepEqual(listed.leases, []);
  assert.deepEqual(listed.queue.entries, []);
  const messages = (await replay(mf, "", { base })).body.messages;
  assert.equal(
    messages.some((m) => branches.some((branch) => JSON.stringify(m).includes(branch))),
    false,
  );
});
