// Local webhook tests for GitHub's HMAC delivery validation and the coor channel log.

import assert from "node:assert/strict";
import { createHmac, randomBytes, randomUUID } from "node:crypto";
import { test } from "node:test";
import { auth, BASE, openStream, replay, startBroker } from "./support/broker.mjs";

test("GitHub webhooks verify the exact bytes, deduplicate, and cache issue state", async (t) => {
  const secret = randomBytes(32).toString("hex");
  const mf = await startBroker({ bindings: { COOR_GITHUB_REPO: "example/test", COOR_GITHUB_WEBHOOK_SECRET: secret } });
  t.after(() => mf.dispose());
  const base = BASE.replace("NeoTech/Camcraft", "example/test");
  const delivery = randomUUID();
  const issue = {
    number: 17,
    state: "open",
    created_at: "2026-01-01T00:00:00Z",
    updated_at: "2026-01-02T00:00:00Z",
    labels: [{ name: "P4" }, { name: "arbitrary label" }],
    body: "arbitrary issue text",
  };
  const payload = { action: "opened", repository: { full_name: "example/test" }, issue };
  const post = (event, data, id, tamper = false) => {
    const body = JSON.stringify(data);
    return mf.dispatchFetch("http://localhost/v1/github/webhook", {
      method: "POST",
      headers: {
        "X-GitHub-Event": event,
        "X-GitHub-Delivery": id,
        "X-Hub-Signature-256": "sha256=" + createHmac("sha256", secret).update(body).digest("hex"),
      },
      body: tamper ? body + " " : body,
    });
  };
  assert.equal((await post("issues", payload, delivery, true)).status, 401);
  assert.equal((await post("issues", { ...payload, repository: { full_name: "other/test" } }, delivery)).status, 403);
  const reader = await openStream(mf, { base, subscribe: 0 });
  t.after(() => reader.close());
  const results = await Promise.all([post("issues", payload, delivery), post("issues", payload, delivery)]);
  assert.deepEqual(
    results.map((response) => response.status),
    [204, 204],
  );
  const pr = { action: "opened", repository: payload.repository, pull_request: { ...issue, number: 18 } };
  assert.equal((await post("pull_request", pr, randomUUID())).status, 204);
  await reader.until(() => reader.messages().length === 2, "two GitHub events");
  const messages = (await replay(mf, "", { base })).body.messages;
  assert.deepEqual(
    messages.map(({ kind, event }) => [kind, event]),
    [
      ["event", "github_issue_opened"],
      ["event", "github_pull_request_opened"],
    ],
  );
  assert.deepEqual(reader.messages(), messages);
  assert.ok(!JSON.stringify(messages).includes("arbitrary"));
  const cache = () => mf.dispatchFetch(base + "/github/issues", { headers: auth() });
  assert.deepEqual(await (await cache()).json(), [{ number: 17, created_at: issue.created_at, labels: ["P4"] }]);
  assert.equal((await mf.dispatchFetch(base + "/github/issues")).status, 401);
  const closed = {
    ...payload,
    action: "closed",
    issue: { ...issue, state: "closed", updated_at: "2026-01-03T00:00:00Z" },
  };
  assert.equal((await post("issues", closed, randomUUID())).status, 204);
  assert.equal((await post("issues", payload, randomUUID())).status, 204);
  assert.deepEqual(await (await cache()).json(), []);
});
