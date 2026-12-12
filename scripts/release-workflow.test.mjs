// Checks the release workflow (#456) against the GitHub Actions workflow syntax and `gh release create` (docs.github.com, cli.github.com).
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";

const workflow = readFileSync(
  new URL("../.github/workflows/release.yml", import.meta.url),
  "utf8",
).replaceAll("\r\n", "\n");

// Splits block-style YAML at the keys of one indent. Returns key -> text of the value.
function blocks(text, indent) {
  const found = new Map();
  let key;
  for (const line of text.split("\n")) {
    if (/^\s*(#|$)/.test(line)) continue;
    const start = line.match(new RegExp(`^ {${indent}}([\\w-]+):(.*)$`));
    if (start) {
      key = start[1];
      assert.ok(!found.has(key), `duplicate key ${key}`);
      found.set(key, start[2].trim());
    } else if (key) found.set(key, `${found.get(key)}\n${line}`);
  }
  return found;
}

function checkReleaseWorkflow(text) {
  const top = blocks(text, 0);
  assert.equal(
    top.get("on"),
    '\n  push:\n    tags: ["v*.*.*"]\n  workflow_dispatch:',
    "the triggers are a version tag and a manual dry run",
  );
  assert.equal(top.get("permissions"), "\n  contents: read");

  const jobs = new Map(
    [...blocks(top.get("jobs"), 2)].map(([name, body]) => [
      name,
      blocks(body, 4),
    ]),
  );
  assert.deepEqual([...jobs.keys()], ["build", "package", "attest", "publish"]);
  const keys = (key) => [...jobs.values()].map((job) => job.get(key));
  assert.deepEqual(keys("needs"), [undefined, "build", "package", "attest"]);
  // A dry run skips `package`. A job without `if` is skipped when a job that it needs is skipped.
  assert.deepEqual(keys("if"), [
    undefined,
    "github.event_name == 'push'",
    undefined,
    undefined,
  ]);
  assert.doesNotMatch(text, /continue-on-error/);

  for (const [name, job] of jobs)
    assert.equal(
      /contents: write/.test(job.get("permissions")),
      name === "publish",
      `only publish can write a release, not ${name}`,
    );

  // The exact command: no `--draft` or `-d`, the tag must exist, all assets.
  const commands = text.match(/^.*\bgh (release|api)\b.*$/gm) ?? [];
  assert.deepEqual(
    commands.map((line) => line.trim()),
    [
      'run: gh release create "$TAG" --verify-tag --generate-notes --title "$TAG" release/*',
    ],
  );
  const steps = jobs.get("publish").get("steps");
  assert.ok(steps.includes(commands[0]), "the publish job makes the release");
  assert.doesNotMatch(steps, /^\s*(- )?if:/m, "no publish step is conditional");
}

test("the tag workflow publishes the release after build, package and attest", () => {
  checkReleaseWorkflow(workflow);
});

for (const [name, from, to] of [
  ["a draft release", "gh release create", "gh release create --draft"],
  ["a short draft flag", "--verify-tag", "--verify-tag -d"],
  ["publish without attest", "needs: attest", "needs: package"],
  ["attest without package", "needs: package", "needs: build"],
  ["package without build", "    needs: build\n", ""],
  ["no tag gate", "    if: github.event_name == 'push'\n    needs", "    needs"],
  [
    "publish after a skipped job",
    "    needs: attest\n",
    "    needs: attest\n    if: always()\n",
  ],
  ["a new trigger", "  workflow_dispatch:\n", "  workflow_dispatch:\n  release:\n"],
])
  test(`the workflow check refuses ${name}`, () => {
    const changed = workflow.replace(from, to);
    assert.notEqual(changed, workflow, "the fixture must change the workflow");
    assert.throws(() => checkReleaseWorkflow(changed), assert.AssertionError);
  });
