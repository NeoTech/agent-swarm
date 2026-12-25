// Checks policy files against the ruleset and CODEOWNERS formats at https://docs.github.com/.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";

function readRepositoryFile(path) {
  return readFileSync(new URL(`../${path}`, import.meta.url), "utf8");
}

test("the ruleset protects only main and has no bypass actors", () => {
  const ruleset = JSON.parse(readRepositoryFile(".github/rulesets/main.json"));
  assert.equal(ruleset.target, "branch");
  assert.equal(ruleset.enforcement, "active");
  assert.deepEqual(ruleset.conditions.ref_name, {
    include: ["refs/heads/main"],
    exclude: [],
  });
  assert.deepEqual(ruleset.bypass_actors, []);

  const rules = new Map(
    ruleset.rules.map(({ type, parameters }) => [type, parameters]),
  );
  assert.equal(rules.size, ruleset.rules.length);
  assert.ok(rules.has("deletion"));
  assert.ok(rules.has("non_fast_forward"));

  const review = rules.get("pull_request");
  assert.equal(review.required_approving_review_count, 1);
  assert.equal(review.dismiss_stale_reviews_on_push, true);
  assert.equal(review.require_last_push_approval, true);
  assert.equal(review.require_code_owner_review, false);
  assert.deepEqual(review.allowed_merge_methods, ["merge"]);

  const checks = rules.get("required_status_checks").required_status_checks;
  assert.deepEqual(
    checks.map(({ context }) => context).sort(),
    [
      "Rust (macos-latest)",
      "Rust (ubuntu-latest)",
      "Rust (windows-latest)",
      "Worker and lint (ubuntu-latest)",
    ],
  );
  for (const check of checks) {
    assert.equal(check.integration_id, 15368);
  }
});

// The format is "Create a repository ruleset" at https://docs.github.com/en/rest/repos/rules.
test("only the two release accounts can create, move or delete a release tag", () => {
  const ruleset = JSON.parse(
    readRepositoryFile(".github/rulesets/release-tags.json"),
  );
  assert.deepEqual(ruleset, {
    name: "Protect release tags",
    target: "tag",
    enforcement: "active",
    // The accounts NeoTech (168627) and mkinney (2219838), from GET /users/{username}.
    bypass_actors: [
      { actor_id: 168627, actor_type: "User", bypass_mode: "always" },
      { actor_id: 2219838, actor_type: "User", bypass_mode: "always" },
    ],
    conditions: { ref_name: { include: ["refs/tags/v*"], exclude: [] } },
    rules: [
      { type: "creation" },
      { type: "update", parameters: { update_allows_fetch_and_merge: false } },
      { type: "deletion" },
      { type: "non_fast_forward" },
    ],
  });
});

test("the maintainer owns the sensitive paths", () => {
  const entries = readRepositoryFile(".github/CODEOWNERS")
    .split(/\r?\n/)
    .map((line) => line.trim())
    .filter((line) => line && !line.startsWith("#"))
    .map((line) => line.split(/\s+/));
  assert.deepEqual(
    entries.map(([path]) => path).sort(),
    [
      "/.github/",
      "/SECURITY.md",
      "/cli/src/credentials.rs",
      "/cli/src/token*",
      "/docs/permissions.md",
      "/docs/protocol.md",
      "/worker/src/auth*",
      "/worker/src/token*",
    ],
  );
  for (const [, ...owners] of entries) {
    assert.deepEqual(owners, ["@NeoTech"]);
  }
});

test("the security policy links to private GitHub reporting", () => {
  const policy = readRepositoryFile("SECURITY.md");
  assert.match(
    policy,
    /(?:\]\(|\]:\s+)https:\/\/github\.com\/NeoTech\/agent-swarm\/security\/advisories\/new(?:\)|\s|$)/,
  );
  for (const topic of [/tokens?/i, /leases?/i, /message injection/i]) {
    assert.match(policy, topic);
  }
});
