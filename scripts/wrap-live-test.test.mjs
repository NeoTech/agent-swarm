// Tests of scripts/wrap-live-test.sh (#482) with no tmux and no Claude login: the options, the case list, and that each case has a function and a row in docs/wrap-test.md.
import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { chmodSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { test } from "node:test";
import { fileURLToPath } from "node:url";

const script = fileURLToPath(new URL("wrap-live-test.sh", import.meta.url));
const casesFile = fileURLToPath(new URL("wrap-live-test-cases.sh", import.meta.url));
const screenFile = fileURLToPath(new URL("wrap-live-test-screen.sh", import.meta.url));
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

test("the three files are valid bash", () => {
  for (const file of [script, screenFile, casesFile]) {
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
    'ONLY=""; RESULTS=""; PASSED=0; FAILED=0; STOPPED_PID=""; RAN=0; BEGUN=""',
    "wait_for() { return 1; }",
    "mark() { :; }",
    'first_line() { echo "(stub line)"; }',
    "refuse_dialog() { return 1; }",
    "ended() { return 1; }",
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

function extractFn(text, name) {
  const m = text.match(new RegExp(`^${name}\\(\\) \\{(?:[^\\n]*\\}|\\n[\\s\\S]*?^\\})\\n`, "m"));
  assert.ok(m, `no ${name}() in scripts/wrap-live-test.sh`);
  return m[0];
}

test("SOCKET includes the process id so concurrent runs stay separate", () => {
  const text = readFileSync(script, "utf8");
  const assign = text.match(/^SOCKET=.*$/m);
  assert.ok(assign, "no SOCKET assignment in scripts/wrap-live-test.sh");
  const probe = `${assign[0]}\nprintf '%s\\n' "$SOCKET"`;
  const a = spawnSync("bash", ["-c", probe], { encoding: "utf8" });
  const b = spawnSync("bash", ["-c", probe], { encoding: "utf8" });
  assert.equal(a.status, 0, a.stderr);
  assert.equal(b.status, 0, b.stderr);
  const sa = a.stdout.trim();
  const sb = b.stdout.trim();
  assert.match(sa, /^coor-wrap-live-\d+$/);
  assert.match(sb, /^coor-wrap-live-\d+$/);
  assert.notEqual(sa, sb);
});

test("start_session runs coor wrap in a clean environment", () => {
  const text = readFileSync(script, "utf8");
  const dir = mkdtempSync(join(tmpdir(), "wrap-clean-env-"));
  try {
    const fakeCoor = join(dir, "fake-coor");
    writeFileSync(
      fakeCoor,
      '#!/bin/sh\necho "ARGS:$*"\nprintenv | sort\n',
      "utf8",
    );
    chmodSync(fakeCoor, 0o755);
    const probe = [
      `WORK="${dir}"`,
      `BROKER_DIR="${dir}/broker"`,
      'RUN_ID="wl1"',
      'SOCKET="coor-wrap-live-$$"',
      'COLS=160',
      'ROWS=45',
      `COOR="${fakeCoor}"`,
      'CLAUDE="fake-claude"',
      'MODEL="haiku"',
      extractFn(text, "agent_of"),
      extractFn(text, "home_of"),
      extractFn(text, "clean_env_args"),
      extractFn(text, "start_session"),
      "attach_client() { :; }",
      'tmux() { while [ $# -gt 0 ]; do case "$1" in -c) shift 2 ;; -L|-f|-s|-x|-y) shift 2 ;; new-session|-d) shift ;; *) break ;; esac; done; "$@"; }',
      "start_session type --permission-mode manual",
    ].join("\n");
    const out = spawnSync("bash", ["-c", probe], {
      encoding: "utf8",
      env: {
        PATH: process.env.PATH,
        HOME: "/tmp/test-home",
        CLAUDE_CONFIG_DIR: "/tmp/test-claude-cfg",
        CLAUDECODE: "1",
        CLAUDE_CODE_ENTRYPOINT: "cli",
        CLAUDE_CODE_SSE_PORT: "54321",
        CLAUDE_CODE_SESSION_ID: "caller-session-99",
        COOR_HOME: "/tmp/caller-coor",
        COOR_WRAP_LOG: "/tmp/caller-wrap.log",
        COOR_AGENT_ID: "caller-agent",
      },
    });
    assert.equal(out.status, 0, out.stderr);
    assert.match(out.stdout, /^HOME=\/tmp\/test-home$/m);
    assert.match(out.stdout, /^CLAUDE_CONFIG_DIR=\/tmp\/test-claude-cfg$/m);
    assert.match(out.stdout, /^TERM=xterm-256color$/m);
    assert.match(out.stdout, /^COOR_WRAP_TRACE=1$/m);
    for (const leaked of [
      "CLAUDECODE=",
      "CLAUDE_CODE_ENTRYPOINT=",
      "CLAUDE_CODE_SSE_PORT=",
      "CLAUDE_CODE_SESSION_ID=",
      "COOR_HOME=",
      "COOR_WRAP_LOG=",
      "COOR_AGENT_ID=",
    ]) {
      assert.ok(!out.stdout.includes(leaked), `leaked ${leaked} into child env:\n${out.stdout}`);
    }
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});

test("ask session forces manual permission prompts for Bash", () => {
  const [settings, args] = permissionsOf("ask");
  assert.deepEqual(settings, { permissions: { defaultMode: "manual", ask: ["Bash", "Bash(*)"] } });
  assert.deepEqual(args, ["--permission-mode", "manual", "--settings", "/s/ask-settings.json"]);
});

// The settings file and the arguments that the script makes for a session.
function permissionsOf(session) {
  const cases = readFileSync(casesFile, "utf8");
  const probe = [
    "WORK=/s",
    'log_of() { echo "/s/$1/monitor.log"; }',
    extractFn(cases, "permission_settings"),
    extractFn(cases, "permission_args"),
    `permission_settings ${session}`,
    `permission_args ${session}`,
    'printf "%s\\n" "${PERMISSION_ARGS[@]}"',
  ].join("\n");
  const out = spawnSync("bash", ["-c", probe], { encoding: "utf8" });
  assert.equal(out.status, 0, out.stderr);
  const [json, ...args] = out.stdout.trim().split("\n");
  return [JSON.parse(json), args];
}

test("type and hold run in the manual mode and allow only the exact commands of the cases (#583)", () => {
  for (const session of ["type", "hold"]) {
    const [settings, args] = permissionsOf(session);
    assert.deepEqual(settings, {
      permissions: {
        defaultMode: "manual",
        allow: ["Bash(sleep 6)", `Read(//s/${session}/monitor.log)`],
      },
    });
    assert.deepEqual(args, [
      "--permission-mode", "manual", "--settings", `/s/${session}-settings.json`, "--setting-sources", "project",
    ]);
  }
});

test("a scratch path that JSON or the Read rule cannot hold stops the run (#583)", () => {
  const cases = readFileSync(casesFile, "utf8");
  for (const work of ['/t/a"b', "/t/a\\b", "/t/a*b", "/t/a?b", "/t/a[b]", "/t/a\tb"]) {
    const probe = [
      `WORK='${work}'`,
      'log_of() { echo "$WORK/$1/monitor.log"; }',
      extractFn(cases, "permission_settings"),
      "permission_settings type",
    ].join("\n");
    const out = spawnSync("bash", ["-c", probe], { encoding: "utf8" });
    assert.equal(out.status, 1, work);
    assert.equal(out.stdout, "", work);
    assert.match(out.stderr, /cannot hold; use a TMPDIR of letters/, work);
  }
  // A space and the usual folder names stay valid JSON.
  const probe = [
    "WORK='/t/My Trust/coor-wrap-live.a_b+c@d,e~f'",
    'log_of() { echo "$WORK/$1/monitor.log"; }',
    extractFn(cases, "permission_settings"),
    "permission_settings type",
  ].join("\n");
  const out = spawnSync("bash", ["-c", probe], { encoding: "utf8" });
  assert.equal(out.status, 0, out.stderr);
  assert.equal(
    JSON.parse(out.stdout).permissions.allow[1],
    "Read(//t/My Trust/coor-wrap-live.a_b+c@d,e~f/type/monitor.log)",
  );
});

test("no file of the live test names a flag or a setting that skips the permission questions (#583)", () => {
  for (const file of [script, screenFile, casesFile, doc]) {
    assert.doesNotMatch(
      readFileSync(file, "utf8"),
      /dangerously-skip-permissions|bypassPermissions|skipDangerousModePermissionPrompt|dontAsk|acceptEdits/,
      file,
    );
  }
});
