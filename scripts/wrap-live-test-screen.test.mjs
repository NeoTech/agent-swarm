// Tests of the key rule of scripts/wrap-live-test.sh (#583) with a fake tmux: which screens get a key, how a dialog fails a case, and how a session ends. The sample screens are those of cli/src/wrap/screen_tests.rs.
import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { test } from "node:test";
import { fileURLToPath } from "node:url";

const files = ["wrap-live-test.sh", "wrap-live-test-screen.sh", "wrap-live-test-cases.sh"].map((name) =>
  readFileSync(fileURLToPath(new URL(name, import.meta.url)), "utf8"),
);

// Each function of the three files, with no other line of the scripts.
const functions = files
  .flatMap((text) => text.match(/^\w+\(\) \{(?:[^\n]*\}|\n[\s\S]*?^\})$/gm))
  .join("\n");

const RULE = "─".repeat(40);
const STALE = `${RULE}\n❯\u00a0\n${RULE}`;
const IDLE = `banner\n${STALE}\n  manual mode on`;
const BUSY = `${IDLE} · esc to interrupt`;
// The menu of screen_tests.rs below a stale field: no question and no footer.
const BARE_MENU = `${STALE}\nBash command\n ❯ 1. Yes\n   2. No, and tell Claude`;
const DIALOG = [
  "❯ an old line of the user",
  RULE,
  " Bash command",
  "   tail -n 5 /s/monitor.log",
  " Do you want to proceed?",
  " ❯ 1. Yes",
  "   2. No",
  " Esc to cancel",
].join("\n");

// Run bash code with the functions of the scripts, a fake clock and a fake
// tmux with one session. Each key and each signal is one line of the output.
// AFTER_ESCAPE is the screen after Escape; ESCAPE_STATUS is its exit status.
function probe(code, { screen = IDLE, afterEscape = screen, escapeStatus = 0, work = "/s", session = "type" } = {}) {
  const lines = [
    'ONLY=""; RESULTS=""; PASSED=0; FAILED=0; STOPPED_PID=""; ENDED=""; SOCKET=x; WHY=""',
    'NBSP="$(printf \'\\302\\240\')"; NOW=1000; ALIVE=1; BROKER_DIR="$WORK/broker"',
    functions,
    'date() { echo "$NOW"; }',
    "sleep() { NOW=$((NOW + $1)); }",
    "mark() { :; }",
    'first_line() { echo "(stub line)"; }',
    "tool_pid() { [ $ALIVE = 1 ] && echo 4242; }",
    'kill() { echo "KILL:$*"; ALIVE=0; }',
    `tmux() {
      shift 2
      local sub="$1"
      case "$sub" in
        capture-pane) [ $ALIVE = 1 ] && printf '%s\\n' "$SCREEN" ;;
        has-session) [ $ALIVE = 1 ] && [ "$3" = "$SESSION" ] ;;
        kill-session) echo "KILL-SESSION"; ALIVE=0 ;;
        send-keys)
          echo "KEY:\${!#}"
          case "\${!#}" in
            Escape) [ "$ESCAPE_STATUS" = 0 ] || return 1; SCREEN="$AFTER_ESCAPE" ;;
            /exit) SCREEN="\${SCREEN/❯$NBSP/❯$NBSP/exit}" ;;
            Enter) ALIVE=0 ;;
          esac ;;
      esac
    }`,
    "case_idle_nudge() { return 0; }",
    code,
  ];
  const out = spawnSync("bash", ["-c", lines.join("\n")], {
    encoding: "utf8",
    env: {
      ...process.env,
      SCREEN: screen,
      AFTER_ESCAPE: afterEscape,
      ESCAPE_STATUS: String(escapeStatus),
      WORK: work,
      SESSION: session,
    },
  });
  assert.equal(out.status, 0, out.stderr);
  return out.stdout;
}

const RUN = 'run_case type idle-nudge 2>/dev/null; printf "%s|%s\\n%s" "$PASSED" "$FAILED" "$RESULTS"';

test("an idle session gives a PASS and gets no key", () => {
  assert.equal(probe(RUN), "1|0\nPASS idle-nudge\n");
});

test("a dialog after the case fails it, is named, and gets Escape", () => {
  // The dialog opens during the case.
  const code = `case_idle_nudge() { SCREEN="$DIALOG"; }\nDIALOG='${DIALOG}'\n${RUN}`;
  assert.equal(
    probe(code, { afterEscape: IDLE }),
    "KEY:Escape\n0|1\nFAIL idle-nudge: an unexpected permission dialog showed in the type session: " +
      "Bash command tail -n 5 <scratch>/monitor.log Do you want to proceed? | log: (stub line)\n",
  );
});

test("a menu with no question and no footer fails the case and is named", () => {
  const above = `Bash command\n❯ 1. Yes\n  2. No\n${STALE}`;
  for (const [menu, name] of [
    [BARE_MENU, "Bash command ❯ 1. Yes 2. No, and tell Claude"],
    [above, "Bash command ❯ 1. Yes 2. No"],
  ]) {
    const code = `case_idle_nudge() { SCREEN="$MENU"; }\nMENU='${menu}'\n${RUN}`;
    const out = probe(code, { afterEscape: IDLE });
    assert.equal(
      out,
      `KEY:Escape\n0|1\nFAIL idle-nudge: an unexpected permission dialog showed in the type session: ${name} | log: (stub line)\n`,
    );
  }
});

test("a numbered menu with no selection above a stale field fails the case and is named", () => {
  const menu = `   2. No\n   3. Other\n${STALE}`;
  const code = `case_idle_nudge() { SCREEN="$MENU"; }\nMENU='${menu}'\n${RUN}`;
  assert.equal(
    probe(code, { afterEscape: IDLE }),
    "KEY:Escape\n0|1\nFAIL idle-nudge: an unexpected permission dialog showed in the type session: 2. No 3. Other | log: (stub line)\n",
  );
});

test("a numbered menu with no selection above a stale field is not idle: no case runs on it, and no recovery ends on it", () => {
  const menu = `   2. No\n   3. Other\n${STALE}`;
  // At the start of a case: the case does not run, and the menu gets Escape.
  const entry = `case_idle_nudge() { echo RAN; }\n${RUN}`;
  assert.match(
    probe(entry, { screen: menu, afterEscape: IDLE }),
    /^KEY:Escape\n0\|1\nFAIL idle-nudge: an unexpected permission dialog showed in the type session: 2\. No 3\. Other \(also: the type session was not idle in 180 s\) \|/,
  );
  // After Escape: the same menu is not the prompt, so the session stops.
  const code = `case_idle_nudge() { SCREEN="$DIALOG"; }\nDIALOG='${DIALOG}'\n${RUN}`;
  assert.match(
    probe(code, { afterEscape: menu }),
    /^KEY:Escape\nKILL:4242\n0\|1\nFAIL idle-nudge: .*the prompt did not come back after Escape/,
  );
});

test("a dialog text above a stale field with no numbered option fails the case and gets Escape", () => {
  const ask = `Bash command\n Do you want to proceed?\n Esc to cancel\n${STALE}`;
  const code = `case_idle_nudge() { SCREEN="$ASK"; }\nASK='${ask}'\n${RUN}`;
  assert.equal(
    probe(code, { afterEscape: IDLE }),
    "KEY:Escape\n0|1\nFAIL idle-nudge: an unexpected permission dialog showed in the type session: " +
      "Bash command Do you want to proceed? | log: (stub line)\n",
  );
});

test("no case of the ask session starts on a menu or a dialog text above a stale field", () => {
  const entry = `case_idle_nudge() { echo RAN; }\nrun_case ask idle-nudge 2>/dev/null; printf "%s|%s\\n%s" "$PASSED" "$FAILED" "$RESULTS"`;
  for (const screen of [`   2. No\n   3. Other\n${STALE}`, `Bash command\n Do you want to proceed?\n${STALE}`]) {
    assert.equal(
      probe(entry, { screen, session: "ask" }),
      "0|1\nFAIL idle-nudge: the ask session was not idle in 180 s | log: (stub line)\n",
      screen,
    );
  }
  assert.equal(probe(entry, { session: "ask" }), "RAN\n1|0\nPASS idle-nudge\n");
});

test("a case that times out before it starts names only its own preflight lines", () => {
  const work = mkdtempSync(join(tmpdir(), "wrap-mark-"));
  try {
    const dir = join(work, "broker", "homes", "gh-1.wrap-type", "wrap");
    mkdirSync(dir, { recursive: true });
    writeFileSync(join(dir, "monitor.log"), "", "utf8");
    // The first case logs a changed level and leaves the session busy, so the
    // second case does not start.
    const code = [
      "log_of() { echo \"$BROKER_DIR/homes/gh-1.wrap-$1/wrap/monitor.log\"; }",
      "mark() { MARK=$(wc -c <\"$(log_of \"$1\")\"); }",
      `case_idle_nudge() { printf 'coor wrap: preflight READY review-only\\n' >>"$(log_of "$1")"; SCREEN="$BUSY"; WHY=boom; return 1; }`,
      `BUSY='${BUSY}'`,
      "run_case type idle-nudge 2>/dev/null",
      RUN,
    ].join("\n");
    const out = probe(code, { work });
    assert.match(out, /\nFAIL idle-nudge: .*boom\) \(the preflight level changed: preflight READY review-only\) \|/);
    assert.match(out, /\nFAIL idle-nudge: the type session was not idle in 180 s \| log: \(stub line\)\n$/);
  } finally {
    rmSync(work, { recursive: true, force: true });
  }
});

test("a preflight line of coor wrap in the case is named in the FAIL line", () => {
  const work = mkdtempSync(join(tmpdir(), "wrap-level-"));
  try {
    const dir = join(work, "broker", "homes", "gh-1.wrap-type", "wrap");
    mkdirSync(dir, { recursive: true });
    const log = join(dir, "monitor.log");
    writeFileSync(log, "coor wrap: preflight READY review-only from an earlier case\n", "utf8");
    // The case writes the line of a changed level, and moves MARK as start_turn does.
    const code = [
      "log_of() { echo \"$BROKER_DIR/homes/gh-1.wrap-$1/wrap/monitor.log\"; }",
      "mark() { MARK=$(wc -c <\"$(log_of \"$1\")\"); }",
      `case_idle_nudge() { printf 'coor wrap: preflight READY review-only\\n' >>"$(log_of "$1")"; mark "$1"; WHY=boom; return 1; }`,
      RUN,
    ].join("\n");
    assert.equal(
      probe(code, { work }),
      "0|1\nFAIL idle-nudge: boom (the preflight level changed: preflight READY review-only) | log: (stub line)\n",
    );
    // A case with no preflight line has no note.
    writeFileSync(log, "coor wrap: preflight READY full\n", "utf8");
    const quiet = code.replace(/printf [^;]*; /, "");
    assert.equal(probe(quiet, { work }), "0|1\nFAIL idle-nudge: boom | log: (stub line)\n");
  } finally {
    rmSync(work, { recursive: true, force: true });
  }
});

test("the run starts only when coor preflight gives READY full", () => {
  const work = mkdtempSync(join(tmpdir(), "wrap-preflight-"));
  try {
    const coor = join(work, "coor");
    for (const [line, status, ok] of [
      ["READY full", 0, true],
      ["READY review-only", 10, false],
      ["WAIT usage 88% retry=600", 20, false],
      ["", 3, false],
    ]) {
      writeFileSync(coor, `#!/bin/sh\necho "$*" >"${work}/args"\necho '${line}'\nexit ${status}\n`, { mode: 0o755 });
      const out = probe(`COOR='${coor}'; preflight_full type 2>&1 && echo GO || echo STOP`, { work });
      assert.match(out, ok ? /^GO\n$/ : /STOP\n$/, line);
      if (!ok) assert.match(out, new RegExp(`gives "${line || "no result"}" \\(exit ${status}\\), not "READY full"`));
      assert.equal(
        readFileSync(join(work, "args"), "utf8"),
        `preflight --tool claude --home ${work}/broker/homes/gh-1.wrap-type --allow-no-session\n`,
      );
    }
  } finally {
    rmSync(work, { recursive: true, force: true });
  }
});

test("a session that is still busy at the limit of settle fails the case", () => {
  const code = `case_idle_nudge() { SCREEN="$BUSY"; }\nBUSY='${BUSY}'\n${RUN}`;
  const out = probe(code);
  assert.match(out, /^0\|1\nFAIL idle-nudge: the type session was not idle 120 s after the case \| /);
});

test("a refusal that cannot be sent fails the case and stops the session", () => {
  const code = `case_idle_nudge() { SCREEN="$DIALOG"; }\nDIALOG='${DIALOG}'\n${RUN}`;
  const out = probe(code, { escapeStatus: 1 });
  assert.match(out, /^KEY:Escape\nKILL:4242\n0\|1\nFAIL idle-nudge: .*the refusal could not be sent/);
});

test("a dialog that stays after Escape stops the session, and the next case fails at once", () => {
  const code = `case_idle_nudge() { SCREEN="$DIALOG"; }\nDIALOG='${DIALOG}'\nrun_case type idle-nudge 2>/dev/null\n${RUN}`;
  const out = probe(code, { afterEscape: DIALOG });
  assert.match(out, /^KEY:Escape\nKILL:4242\n0\|2\nFAIL idle-nudge: .*the prompt did not come back after Escape/);
  assert.match(out, /\nFAIL idle-nudge: the script stopped the type session after an earlier failure \|/);
});

test("the end of a session: Escape, then /exit and Enter on the idle prompt only", () => {
  assert.equal(probe("stop_sessions"), "KEY:Escape\nKEY:C-u\nKEY:/exit\nKEY:Enter\n");
  // A dialog that Escape closes: the prompt is back.
  assert.equal(
    probe("stop_sessions", { screen: BARE_MENU, afterEscape: IDLE }),
    "KEY:Escape\nKEY:C-u\nKEY:/exit\nKEY:Enter\n",
  );
});

test("a menu, a busy session or an unknown screen gets no Enter at the end: the program ends", () => {
  const screens = {
    "menu with no question": BARE_MENU,
    "menu above the field": `Bash command\n❯ 1. Yes\n  2. No\n${STALE}`,
    "menu with no selection on the screen": `   2. No\n   3. Other\n${STALE}`,
    "full dialog": DIALOG,
    "trust question": `${RULE}\n Accessing workspace:\n\n ❯ No, exit\n   Yes, I trust this folder\n\n enter to confirm`,
    "transcript line with no field": "❯ an old line of the user\nsome output",
    "busy session": BUSY,
    "empty screen": "",
  };
  for (const [name, screen] of Object.entries(screens)) {
    for (const session of ["type", "ask"]) {
      assert.equal(probe("stop_sessions", { screen, session }), "KEY:Escape\nKILL:4242\n", `${name}, ${session}`);
    }
  }
});

test("a menu that opens after /exit was typed gets no Enter", () => {
  const code = `sleep() { NOW=$((NOW + $1)); [ "$1" = 1 ] && SCREEN="$MENU"; return 0; }\nMENU='${BARE_MENU}'\nstop_sessions`;
  assert.equal(probe(code), "KEY:Escape\nKEY:C-u\nKEY:/exit\nKILL:4242\n");
});

test("the check before the Enter of /exit reads one capture of the screen", () => {
  // Count the captures after /exit was typed. Two captures could see two
  // different screens: no menu in the first, a field with /exit in the second.
  const code = [
    // A capture runs in a subshell: the count goes into a file.
    'COUNT="$(mktemp)"',
    'eval "real_$(declare -f tmux)"',
    'tmux() { case "$3" in capture-pane) echo >>"$COUNT" ;; send-keys) [ "${!#}" = /exit ] && : >"$COUNT" ;; esac; real_tmux "$@"; }',
    'stop_sessions; echo "captures=$(wc -l <"$COUNT" | tr -d " ")"; rm -f "$COUNT"',
  ].join("\n");
  assert.equal(probe(code), "KEY:Escape\nKEY:C-u\nKEY:/exit\nKEY:Enter\ncaptures=1\n");
});

test("ready presses no key: the trust question, the bypass warning and a menu stop the run", () => {
  const work = mkdtempSync(join(tmpdir(), "wrap-ready-"));
  try {
    const code = "ready type 2>&1 && echo READY || echo STOP";
    assert.equal(probe(code, { work }), "READY\n");
    const trust = (row) => `${RULE}\n Accessing workspace:\n\n${row}\n\n enter to confirm`;
    for (const [screen, why] of [
      [trust(" ❯ No, exit\n   Yes, I trust this folder"), /does not answer/],
      [trust(" ❯ 1. Yes, I trust this folder\n   2. No, exit"), /does not answer/],
      [" ❯ 1. No, exit\n   2. Yes, I accept", /never accepts/],
      [" ❯ 1. Dark mode\n   2. Light mode", /no input field in 120 s/],
      [`${IDLE}\n  bypass permissions on`, /runs in the bypass mode/],
    ]) {
      const out = probe(code, { screen, work });
      assert.match(out, why);
      assert.match(out, /STOP\n$/);
      assert.doesNotMatch(out, /KEY:/);
    }
  } finally {
    rmSync(work, { recursive: true, force: true });
  }
});

test("the text of the user goes only into an idle prompt, and has no digit and no y", () => {
  const code = 'RUN_ID=wl123; push() { return 1; }; case_user_text_held type; echo "$WHY"';
  const keys = probe(code).match(/^KEY:(.*)$/m);
  assert.match(keys[1], /^draft[a-xz]+$/);
  assert.equal(probe(code, { screen: BARE_MENU }), "the type session showed no idle prompt for the text of the user\n");
});

test("each key of the scripts is in the known list", () => {
  // A new send-keys line needs a look at the key rule and a test above.
  const keys = files
    .flatMap((text) => text.split("\n"))
    .filter((line) => line.includes("send-keys"))
    .map((line) => line.match(/send-keys -t "\$1" (.*?)(?: 2>\/dev\/null.*|; then)?$/)?.[1] ?? line)
    .sort();
  assert.deepEqual(
    keys,
    ['-N "${#draft}" BSpace', '-l "$draft"', "-l /exit", "C-u", "Enter", "Escape", "Escape", "Escape"].sort(),
  );
});

test("wrap_exit_report reads the counts and names a session that the script ended", () => {
  const work = mkdtempSync(join(tmpdir(), "wrap-exit-"));
  try {
    for (const [name, log] of [
      ["type", "coor wrap: the monitor ended: closed\n"],
      ["hold", `coor wrap: 2 line(s) were not sent to the program: 1 not typed, 1 typed with no Enter. The messages are in the log ${work}/monitor.log\n`],
    ]) {
      const dir = join(work, "broker", "homes", `gh-1.wrap-${name}`, "wrap");
      mkdirSync(dir, { recursive: true });
      writeFileSync(join(dir, "monitor.log"), log, "utf8");
    }
    const out = probe('ALIVE=0; ENDED=" hold"; wrap_exit_report', { work });
    assert.match(out, /^exit type: 0 not typed, 0 typed with no Enter$/m);
    assert.match(out, /^exit hold: .*1 not typed, 1 typed with no Enter.*<scratch>.* \(the script ended the program: .*\)$/m);
    assert.match(probe("wrap_exit_report", { work }), /^exit type: did not exit cleanly$/m);
  } finally {
    rmSync(work, { recursive: true, force: true });
  }
  const main = files[0];
  assert.ok(main.indexOf("\nstop_sessions\n") < main.indexOf('echo "== coor wrap live test =="'));
});
