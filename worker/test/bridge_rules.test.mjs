// The value rules of the GitHub bridge route (worker/src/bridge_rules.ts, worker/src/lease_rules.ts isBranch) against the shared cases of schema/bridge-values.json, which the CLI (cli/src/bridge_rules.rs) also tests: the two sides must agree (NeoTech/agent-swarm#202).

import { test } from "node:test";
import assert from "node:assert/strict";
import { readFile } from "node:fs/promises";
import { isBridgeHolder, parseBridgeBody } from "../dist/bridge_rules.js";
import { isBranch } from "../dist/lease_rules.js";

const shared = JSON.parse(await readFile(new URL("../../schema/bridge-values.json", import.meta.url), "utf8"));

test("the bridge login and branch rules agree with the shared cases of the CLI", () => {
  const rules = { login: (login) => isBridgeHolder(`github:${login}`), branch: isBranch };
  for (const [rule, check] of Object.entries(rules)) {
    assert.ok(shared[rule].ok.length > 0 && shared[rule].bad.length > 0, rule);
    for (const value of shared[rule].ok)
      assert.equal(check(value), true, `${rule} ${JSON.stringify(value)} must be ok`);
    for (const value of shared[rule].bad)
      assert.equal(check(value), false, `${rule} ${JSON.stringify(value)} must be bad`);
  }
});

test("a bridge take with a shared value: an ok value is taken, a bad value is a clean 400 refusal", () => {
  const take = (holder, branch) => parseBridgeBody(JSON.stringify({ op: "take", key: "issue:4", holder, branch }));
  for (const login of shared.login.ok) assert.equal(take(`github:${login}`, null).ok, true, login);
  for (const login of shared.login.bad) assert.equal(take(`github:${login}`, null).refusal?.status, 400, login);
  for (const branch of shared.branch.ok) assert.equal(take("github:sam", branch).ok, true, branch);
  for (const branch of shared.branch.bad) assert.equal(take("github:sam", branch).refusal?.status, 400, branch);
});
