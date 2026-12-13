// Tests of scripts/wrap-live-test.sh (#482) with no tmux and no Claude login: the options, the case list, and that each case has a function and a row in docs/wrap-test.md.
import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { readFileSync } from "node:fs";
import { test } from "node:test";
import { fileURLToPath } from "node:url";

const script = fileURLToPath(new URL("wrap-live-test.sh", import.meta.url));
const casesFile = fileURLToPath(new URL("wrap-live-test-cases.sh", import.meta.url));
const doc = fileURLToPath(new URL("../docs/wrap-test.md", import.meta.url));
const release = fileURLToPath(new URL("../docs/release.md", import.meta.url));

function run(...args) {
  return spawnSync("bash", [script, ...args], { encoding: "utf8" });
}

function caseNames() {
  const out = run("--list");
  assert.equal(out.status, 0, out.stderr);
  return out.stdout.split("\n").filter(Boolean);
}

test("both files are valid bash", () => {
  for (const file of [script, casesFile]) {
    const out = spawnSync("bash", ["-n", file], { encoding: "utf8" });
    assert.equal(out.status, 0, `${file}: ${out.stderr}`);
  }
});

test("--list names each case of the issue once", () => {
  const names = caseNames();
  assert.equal(names.length, 16, names.join(" "));
  assert.equal(new Set(names).size, names.length);
  // The monitor end is the last case of its session: no message comes after it.
  assert.ok(names.indexOf("monitor-end") > names.indexOf("broadcast-no-nudge"));
});

test("each case has a function", () => {
  const text = readFileSync(casesFile, "utf8");
  for (const name of caseNames()) {
    const fn = `case_${name.replaceAll("-", "_")}()`;
    assert.ok(text.includes(fn), `no ${fn} in scripts/wrap-live-test-cases.sh`);
  }
});

test("docs/wrap-test.md has a row for each case, and the release step names the run", () => {
  const text = readFileSync(doc, "utf8");
  for (const name of caseNames()) {
    assert.ok(text.includes(`| \`${name}\` |`), `no row for ${name} in docs/wrap-test.md`);
  }
  assert.match(readFileSync(release, "utf8"), /scripts\/wrap-live-test\.sh/);
});

test("--help prints the usage", () => {
  const out = run("--help");
  assert.equal(out.status, 0, out.stderr);
  assert.match(out.stdout, /^Usage: scripts\/wrap-live-test\.sh/m);
  assert.match(out.stdout, /--case <name>/);
});

test("a bad option or an unknown case stops with exit 2 before a tool starts", () => {
  for (const args of [["--nope"], ["--case", "no-such-case"], ["--case"], ["--coor"]]) {
    const out = run(...args);
    assert.equal(out.status, 2, `${args.join(" ")}: ${out.stdout}${out.stderr}`);
    assert.match(out.stderr, /^wrap-live-test: /);
  }
});

test("the script starts as docs/wrap-test.md says: scripts/wrap-live-test.sh --list", () => {
  // No `bash` in front: the file must have its executable bit (#489 review).
  const out = spawnSync(script, ["--list"], { encoding: "utf8" });
  assert.equal(out.error, undefined, String(out.error));
  assert.equal(out.status, 0, out.stderr);
  assert.equal(out.stdout.split("\n").filter(Boolean).length, 16);
});

test("run_case records FAIL and skips the case when the session is not idle", () => {
  // The real record() and run_case() of the script, with stubs for the tmux
  // and log helpers: wait_for fails, as an idle wait that times out.
  const text = readFileSync(script, "utf8");
  const fn = (name) => {
    const m = text.match(new RegExp(`^${name}\\(\\) \\{\\n[\\s\\S]*?^\\}\\n`, "m"));
    assert.ok(m, `no ${name}() in scripts/wrap-live-test.sh`);
    return m[0];
  };
  const probe = [
    'ONLY=""; RESULTS=""; PASSED=0; FAILED=0; STOPPED_PID=""; RAN=0',
    "wait_for() { return 1; }",
    "mark() { :; }",
    'first_line() { echo "(stub line)"; }',
    "case_idle_nudge() { RAN=1; return 0; }",
    fn("record"),
    fn("run_case"),
    "run_case type idle-nudge 2>/dev/null",
    'printf "%s|%s|%s\\n%s" "$PASSED" "$FAILED" "$RAN" "$RESULTS"',
  ].join("\n");
  const out = spawnSync("bash", ["-c", probe], { encoding: "utf8" });
  assert.equal(out.status, 0, out.stderr);
  const [counts, line] = out.stdout.split("\n");
  assert.equal(counts, "0|1|0", out.stdout);
  assert.match(line, /^FAIL idle-nudge: the type session was not idle in 180 s \| log: \(stub line\)$/);
});

test("a known case is accepted by the option parser", () => {
  // --list ends the parse with exit 0 after a valid --case.
  const out = run("--case", "stop-9s", "--list");
  assert.equal(out.status, 0, out.stderr);
});
