// Tests of scripts/file-length.sh (#423): the line limit and the growth limit as settings, in throwaway git repositories.
import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { mkdirSync, mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { test } from "node:test";
import { fileURLToPath } from "node:url";

const script = fileURLToPath(new URL("file-length.sh", import.meta.url));

// Only the settings of the test: a LINT_* value of the shell must not change a result.
function cleanEnv(settings) {
  const env = { ...process.env };
  for (const key of Object.keys(env)) {
    if (key.startsWith("LINT_") || key.startsWith("GIT_")) delete env[key];
  }
  return { ...env, ...settings };
}

function git(dir, ...args) {
  const out = spawnSync(
    "git",
    [
      "-c",
      "user.name=test",
      "-c",
      "user.email=test@example.invalid",
      "-c",
      "commit.gpgsign=false",
      ...args,
    ],
    { cwd: dir, encoding: "utf8", env: cleanEnv({}) },
  );
  assert.equal(out.status, 0, `git ${args.join(" ")}: ${out.stderr}`);
  return out.stdout.trim();
}

function lines(n) {
  return "x\n".repeat(n);
}

// A repository with one commit; `files` maps a path to its line count.
function repo(t, files) {
  const dir = mkdtempSync(join(tmpdir(), "file-length-"));
  t.after(() => rmSync(dir, { recursive: true, force: true }));
  git(dir, "init", "-q", "-b", "main");
  for (const [path, n] of Object.entries(files)) {
    writeFileSync(join(dir, path), lines(n));
  }
  git(dir, "add", "-A");
  git(dir, "commit", "-q", "-m", "base");
  return dir;
}

function run(dir, settings = {}) {
  return spawnSync("bash", [script], {
    cwd: dir,
    encoding: "utf8",
    env: cleanEnv(settings),
  });
}

test("the default limit is 400 lines", (t) => {
  const dir = repo(t, { "ok.rs": 400, "notes.md": 900 });
  assert.equal(run(dir).status, 0);

  writeFileSync(join(dir, "big.ts"), lines(401));
  const out = run(dir);
  assert.equal(out.status, 1);
  assert.match(out.stdout, /^big\.ts: 401 lines \(the limit is 400, LINT_MAX_LINES;/m);
  assert.doesNotMatch(out.stdout, /ok\.rs|notes\.md/);
});

test("LINT_MAX_LINES sets the line limit, and 0 turns it off", (t) => {
  const dir = repo(t, { "a.mjs": 120 });
  const out = run(dir, { LINT_MAX_LINES: "100" });
  assert.equal(out.status, 1);
  assert.match(out.stdout, /^a\.mjs: 120 lines \(the limit is 100,/m);
  assert.equal(run(dir, { LINT_MAX_LINES: "120" }).status, 0);

  writeFileSync(join(dir, "huge.sh"), lines(5000));
  assert.equal(run(dir, { LINT_MAX_LINES: "0" }).status, 0);
});

test("LINT_MAX_GROWTH fails a file that grew too much against LINT_BASE", (t) => {
  const dir = repo(t, { "grow.rs": 100, "steady.rs": 100 });
  const base = git(dir, "rev-parse", "HEAD");
  writeFileSync(join(dir, "grow.rs"), lines(151));
  writeFileSync(join(dir, "steady.rs"), lines(150));
  git(dir, "commit", "-q", "-am", "change");

  const out = run(dir, { LINT_MAX_GROWTH: "50", LINT_BASE: base });
  assert.equal(out.status, 1);
  assert.match(
    out.stdout,
    /^grow\.rs: grew by 51 lines, from 100 to 151 \(the limit is 50 for each change, LINT_MAX_GROWTH; base [0-9a-f]+\)$/m,
  );
  assert.doesNotMatch(out.stdout, /steady\.rs/);

  // Off by default: the same change passes without the setting.
  assert.equal(run(dir, { LINT_BASE: base }).status, 0);
});

test("a new file grows from 0 lines, and a smaller file passes", (t) => {
  const dir = repo(t, { "shrink.ts": 300 });
  const base = git(dir, "rev-parse", "HEAD");
  writeFileSync(join(dir, "shrink.ts"), lines(10));
  writeFileSync(join(dir, "new.js"), lines(80));

  const out = run(dir, { LINT_MAX_GROWTH: "79", LINT_BASE: base });
  assert.equal(out.status, 1);
  assert.match(out.stdout, /^new\.js: grew by 80 lines, from 0 to 80 /m);
  assert.doesNotMatch(out.stdout, /shrink\.ts/);
  assert.equal(run(dir, { LINT_MAX_GROWTH: "80", LINT_BASE: base }).status, 0);
});

test("a renamed file keeps its line count; a split into a new file grows", (t) => {
  const dir = repo(t, { "old.rs": 300 });
  const base = git(dir, "rev-parse", "HEAD");
  git(dir, "mv", "old.rs", "moved.rs");
  git(dir, "commit", "-q", "-m", "move");
  assert.equal(run(dir, { LINT_MAX_GROWTH: "10", LINT_BASE: base }).status, 0);

  // A split moves lines into a new file: that file grows from 0 lines.
  writeFileSync(join(dir, "moved.rs"), lines(150));
  writeFileSync(join(dir, "part.rs"), lines(150));
  const out = run(dir, { LINT_MAX_GROWTH: "100", LINT_BASE: base });
  assert.equal(out.status, 1);
  assert.match(out.stdout, /^part\.rs: grew by 150 lines, from 0 to 150 /m);
  assert.doesNotMatch(out.stdout, /moved\.rs/);
});

test("a run from a subfolder checks the whole tree with root paths", (t) => {
  const dir = repo(t, { "a.rs": 10 });
  mkdirSync(join(dir, "sub"));
  writeFileSync(join(dir, "sub", "b.rs"), lines(5));
  git(dir, "add", "-A");
  const base = git(dir, "rev-parse", "HEAD");
  git(dir, "commit", "-q", "-m", "sub");

  // Without the move to the root, a.rs would count as new and fail.
  assert.equal(run(join(dir, "sub"), { LINT_MAX_GROWTH: "5", LINT_BASE: base }).status, 0);
  writeFileSync(join(dir, "a.rs"), lines(30));
  const out = run(join(dir, "sub"), { LINT_MAX_LINES: "20" });
  assert.equal(out.status, 1);
  assert.match(out.stdout, /^a\.rs: 30 lines /m);
});

test("the default base is the merge base with origin/main", (t) => {
  const dir = repo(t, { "a.rs": 10 });
  git(dir, "update-ref", "refs/remotes/origin/main", "HEAD");
  writeFileSync(join(dir, "a.rs"), lines(40));
  git(dir, "commit", "-q", "-am", "grow");

  const out = run(dir, { LINT_MAX_GROWTH: "20" });
  assert.equal(out.status, 1);
  assert.match(out.stdout, /^a\.rs: grew by 30 lines, from 10 to 40 /m);
});

test("a growth limit without a base is a clean error, not a pass", (t) => {
  const dir = repo(t, { "a.rs": 10 });
  const noOrigin = run(dir, { LINT_MAX_GROWTH: "20" });
  assert.equal(noOrigin.status, 2);
  assert.match(noOrigin.stderr, /LINT_MAX_GROWTH needs a base: fetch origin\/main or set LINT_BASE/);

  const badBase = run(dir, { LINT_MAX_GROWTH: "20", LINT_BASE: "no-such-ref" });
  assert.equal(badBase.status, 2);
  assert.match(badBase.stderr, /LINT_BASE 'no-such-ref' is not a commit/);
});

test("a bad setting is a clean error", (t) => {
  const dir = repo(t, { "a.rs": 10 });
  for (const [key, value] of [
    ["LINT_MAX_LINES", "four hundred"],
    ["LINT_MAX_LINES", "-1"],
    ["LINT_MAX_LINES", ""],
    ["LINT_MAX_GROWTH", "1e3"],
    ["LINT_MAX_GROWTH", "9999999999"],
  ]) {
    const out = run(dir, { [key]: value });
    if (value === "") {
      // An empty value means the default, as for an unset variable.
      assert.equal(out.status, 0, `${key}=''`);
      continue;
    }
    assert.equal(out.status, 2, `${key}=${value}`);
    assert.match(out.stderr, new RegExp(`${key} must be a whole number`));
  }
  // A leading zero is still a decimal number.
  assert.equal(run(dir, { LINT_MAX_LINES: "010" }).status, 0);
  writeFileSync(join(dir, "a.rs"), lines(11));
  assert.equal(run(dir, { LINT_MAX_LINES: "010" }).status, 1);
});

test("ignored files and other file types are not checked", (t) => {
  const dir = repo(t, { ".gitignore": 0, "README.md": 1000 });
  writeFileSync(join(dir, ".gitignore"), "build/\n");
  mkdirSync(join(dir, "build"));
  writeFileSync(join(dir, "build", "gen.rs"), lines(1000));
  assert.equal(run(dir, { LINT_MAX_LINES: "5" }).status, 0);
});
