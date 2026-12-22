// Tests of scripts/wrap-live-test.sh (#482) with no tmux and no Claude login: the options, the case list, and that each case has a function and a row in docs/wrap-test.md.
import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { chmodSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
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
    "refuse_dialog() { return 1; }",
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

test("no file of the live test names a flag or a setting that skips the permission questions (#583)", () => {
  for (const file of [script, casesFile, doc]) {
    assert.doesNotMatch(
      readFileSync(file, "utf8"),
      /dangerously-skip-permissions|bypassPermissions|skipDangerousModePermissionPrompt|dontAsk|acceptEdits/,
      file,
    );
  }
});

// run_case with a case that passes, on a session with the given screen.
function runCaseOn(session, screenText) {
  const text = readFileSync(script, "utf8");
  const cases = readFileSync(casesFile, "utf8");
  const probe = [
    'ONLY=""; RESULTS=""; PASSED=0; FAILED=0; STOPPED_PID=""; WORK=/s; SOCKET=x; WHY=""',
    "wait_for() { return 0; }",
    "mark() { :; }",
    "sleep() { :; }",
    'first_line() { echo "(stub line)"; }',
    'screen() { printf "%s\\n" "$SCREEN"; }',
    'tmux() { echo "KEY:${!#}"; }',
    "case_idle_nudge() { return 0; }",
    ...["field_shows", "is_busy", "dialog_shows", "is_idle", "record", "run_case"].map((n) => extractFn(text, n)),
    ...["unexpected_dialog", "dialog_text", "refuse_dialog", "settle"].map((n) => extractFn(cases, n)),
    `run_case ${session} idle-nudge 2>/dev/null`,
    'printf "%s|%s\\n%s" "$PASSED" "$FAILED" "$RESULTS"',
  ].join("\n");
  const out = spawnSync("bash", ["-c", probe], { encoding: "utf8", env: { ...process.env, SCREEN: screenText } });
  assert.equal(out.status, 0, out.stderr);
  return out.stdout;
}

test("an unexpected permission dialog fails the case, names the dialog and gets Escape (#583)", () => {
  const dialog = [
    "❯ an old line of the user",
    "────────────────────────────────",
    " Bash command",
    "   tail -n 5 /s/monitor.log",
    " Do you want to proceed?",
    " ❯ 1. Yes",
    "   2. No",
    " Esc to cancel",
  ].join("\n");
  assert.equal(
    runCaseOn("type", dialog),
    "KEY:Escape\n0|1\nFAIL idle-nudge: an unexpected permission dialog showed in the type session: " +
      "Bash command tail -n 5 <scratch>/monitor.log Do you want to proceed? | log: (stub line)\n",
  );
  // An idle session: no key and a PASS.
  assert.equal(runCaseOn("type", "❯ "), "1|0\nPASS idle-nudge\n");
});

test("stop_sessions sends normal exit before report and wrap_exit_report reads counts", () => {
  const text = readFileSync(script, "utf8");
  const stopIdx = text.indexOf("\nstop_sessions\n");
  const reportIdx = text.indexOf('echo "== coor wrap live test =="');
  assert.ok(stopIdx !== -1 && reportIdx !== -1 && stopIdx < reportIdx, "stop_sessions must run before report");

  const dir = mkdtempSync(join(tmpdir(), "wrap-exit-"));
  try {
    for (const [name, logBody] of [
      ["type", "coor wrap: the monitor ended: closed\n"],
      ["hold", `coor wrap: 2 line(s) were not sent to the program: 1 not typed, 1 typed with no Enter. The messages are in the log ${dir}/broker/homes/gh-1.wrap-hold/wrap/monitor.log\n`],
    ]) {
      const logDir = join(dir, "broker", "homes", `gh-1.wrap-${name}`, "wrap");
      mkdirSync(logDir, { recursive: true });
      writeFileSync(join(logDir, "monitor.log"), logBody, "utf8");
    }
    const keysLog = join(dir, "keys.log");
    const aliveDir = join(dir, "alive");
    mkdirSync(aliveDir, { recursive: true });
    writeFileSync(join(aliveDir, "type"), "1", "utf8");
    writeFileSync(join(aliveDir, "hold"), "1", "utf8");

    const probe = [
      `WORK="${dir}"`,
      `BROKER_DIR="${dir}/broker"`,
      'SOCKET="coor-wrap-live-$$"',
      'STOPPED_PID=""',
      extractFn(text, "agent_of"),
      extractFn(text, "home_of"),
      extractFn(text, "log_of"),
      extractFn(text, "is_idle"),
      "field_shows() { return 0; }",
      "is_busy() { return 1; }",
      "dialog_shows() { return 1; }",
      extractFn(text, "wait_for"),
      extractFn(text, "stop_sessions"),
      extractFn(text, "wrap_exit_report"),
      `tmux() {
        shift 2
        local sub="$1"; shift
        case "$sub" in
          has-session)
            shift
            [ -f "${aliveDir}/$1" ]
            ;;
          send-keys)
            shift
            local t="$1"; shift
            [ "$1" = "-l" ] && shift
            printf '%s:%s\\n' "$t" "$1" >> "${keysLog}"
            if [ "$1" = "Enter" ]; then rm -f "${aliveDir}/$t"; fi
            ;;
        esac
      }`,
      "stop_sessions",
      "wrap_exit_report",
    ].join("\n");

    const out = spawnSync("bash", ["-c", probe], { encoding: "utf8" });
    assert.equal(out.status, 0, out.stderr);
    const keys = readFileSync(keysLog, "utf8");
    assert.match(keys, /^type:\/exit$/m);
    assert.match(keys, /^hold:\/exit$/m);
    assert.match(out.stdout, /^exit type: 0 not typed, 0 typed with no Enter$/m);
    assert.match(out.stdout, /^exit hold: .*2 line\(s\) were not sent to the program: 1 not typed, 1 typed with no Enter.*<scratch>/m);
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});
