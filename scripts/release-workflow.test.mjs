// Checks the release workflow (#456) against the GitHub Actions workflow syntax and `gh release create` (docs.github.com, cli.github.com).
import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { mkdtempSync, readFileSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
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

// The step that refuses a tag whose commit is not on main (#524).
const mainCheck = `
      - name: Check that the tag commit is on main
        if: github.event_name == 'push'
        shell: bash
        run: |
          if ! git merge-base --is-ancestor HEAD refs/remotes/origin/main; then
            echo "::error::The commit of $TAG is not on main. No release is made."
            exit 1
          fi
`;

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

  // The check needs the full history and runs before the first build step.
  const build = `${jobs.get("build").get("steps")}\n`;
  const at = build.indexOf(mainCheck);
  assert.ok(at >= 0, "the build job checks that the tag commit is on main");
  assert.ok(at < build.indexOf("- name: Build CLI"));
  assert.match(build.slice(0, at), /uses: actions\/checkout@[^]*fetch-depth: 0/);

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

test("the main check accepts a commit on main and refuses each other commit", () => {
  const dir = mkdtempSync(join(tmpdir(), "coor-main-check-"));
  const run = (command, args) =>
    spawnSync(command, args, {
      cwd: dir,
      encoding: "utf8",
      env: { ...process.env, TAG: "v9.9.9" },
    });
  const git = (...args) => {
    const identity = ["user.name=test", "user.email=test@example.invalid"];
    const config = [...identity, "commit.gpgsign=false", "tag.gpgsign=false"];
    const result = run("git", [...config.flatMap((c) => ["-c", c]), ...args]);
    assert.equal(result.status, 0, result.stderr);
  };
  const script = mainCheck.split("run: |\n")[1].replaceAll(/^ {10}/gm, "");
  // The shell and flags of `shell: bash` in GitHub Actions.
  const check = () =>
    run("bash", ["--noprofile", "--norc", "-eo", "pipefail", "-c", script]);
  try {
    git("init", "-q");
    git("commit", "-q", "--allow-empty", "-m", "release");
    git("tag", "release");
    assert.equal(check().status, 1, "no main: refuse");

    git("commit", "-q", "--allow-empty", "-m", "later");
    git("update-ref", "refs/remotes/origin/main", "HEAD");
    assert.equal(check().status, 0, "the tip of main");
    git("checkout", "-q", "release");
    assert.equal(check().status, 0, "an older commit of main");

    git("commit", "-q", "--allow-empty", "-m", "not merged");
    const refused = check();
    assert.equal(refused.status, 1);
    assert.match(refused.stdout, /::error::The commit of v9\.9\.9 is not on main/);
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});

for (const [name, from, to] of [
  ["a build without the main check", "git merge-base --is-ancestor", "true"],
  ["a shallow checkout", "          fetch-depth: 0\n", ""],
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
