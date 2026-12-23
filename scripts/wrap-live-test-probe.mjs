// The fake tmux and the sample screens of the tests of scripts/wrap-live-test.sh (#583, #607). The sample screens are those of cli/src/wrap/screen_tests.rs.
import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { readFileSync } from "node:fs";
import { fileURLToPath } from "node:url";

export const files = ["wrap-live-test.sh", "wrap-live-test-screen.sh", "wrap-live-test-cases.sh"].map((name) =>
  readFileSync(fileURLToPath(new URL(name, import.meta.url)), "utf8"),
);

// Each function of the three files, with no other line of the scripts.
const functions = files
  .flatMap((text) => text.match(/^\w+\(\) \{(?:[^\n]*\}|\n[\s\S]*?^\})$/gm))
  .join("\n");

export const RULE = "─".repeat(40);
export const STALE = `${RULE}\n❯\u00a0\n${RULE}`;
export const IDLE = `banner\n${STALE}\n  manual mode on`;
export const BUSY = `${IDLE} · esc to interrupt`;
// The menu of screen_tests.rs below a stale field: no question and no footer.
export const BARE_MENU = `${STALE}\nBash command\n ❯ 1. Yes\n   2. No, and tell Claude`;
export const DIALOG = [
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
export function probe(code, { screen = IDLE, afterEscape = screen, escapeStatus = 0, work = "/s", session = "type" } = {}) {
  const lines = [
    'ONLY=""; RESULTS=""; PASSED=0; FAILED=0; STOPPED_PID=""; ENDED=""; BEGUN=""; SEEN=""; SOCKET=x; WHY=""',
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

export const RUN = 'run_case type idle-nudge 2>/dev/null; printf "%s|%s\\n%s" "$PASSED" "$FAILED" "$RESULTS"';
