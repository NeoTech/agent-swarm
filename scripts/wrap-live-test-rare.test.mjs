// Tests of the three rare cases of scripts/wrap-live-test.sh of #607, with the fake tmux of wrap-live-test-probe.mjs: a dialog in one capture only, the preflight lines of the session start, and the path check of the ask session.
import assert from "node:assert/strict";
import { mkdirSync, mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { test } from "node:test";
import { BUSY, DIALOG, IDLE, RUN, probe } from "./wrap-live-test-probe.mjs";

const NAMED =
  "FAIL idle-nudge: an unexpected permission dialog showed in the type session: " +
  "Bash command tail -n 5 <scratch>/monitor.log Do you want to proceed?";

// Run the case with the dialog in capture number <at> only. <other> is the
// screen of each other capture after the start check and before Escape.
function dialogInCapture(at, other = IDLE) {
  return probe(
    [
      // A capture runs in a subshell: the count goes into a file.
      'COUNT="$(mktemp)"; ESCAPED=0',
      `DIALOG='${DIALOG}'; OTHER='${other}'`,
      'eval "real_$(declare -f tmux)"',
      `tmux() {
        if [ "$3" = capture-pane ]; then
          echo >>"$COUNT"
          local n
          n=$(($(wc -l <"$COUNT")))
          if [ "$n" = ${at} ]; then printf '%s\\n' "$DIALOG"; return; fi
          if [ "$n" -gt 1 ] && [ "$ESCAPED" = 0 ]; then printf '%s\\n' "$OTHER"; return; fi
        fi
        [ "\${!#}" = Escape ] && ESCAPED=1
        real_tmux "$@"
      }`,
      RUN,
      'rm -f "$COUNT"',
    ].join("\n"),
  );
}

test("a dialog in one capture only fails the case, is named, and gets no key when it is gone", () => {
  // Capture 1 is the start check, 2 and 3 are the two reads of settle, and 4
  // is the last look. Each of the last three can be the one with the dialog.
  for (const at of [2, 3, 4]) {
    assert.equal(dialogInCapture(at), `0|1\n${NAMED} | log: (stub line)\n`, `capture ${at}`);
  }
  // There is no capture 5: the case passed before it.
  assert.equal(dialogInCapture(5), "1|0\nPASS idle-nudge\n");
});

test("a dialog that is gone while the session is busy still gets Escape", () => {
  assert.equal(dialogInCapture(2, BUSY), `KEY:Escape\n0|1\n${NAMED} | log: (stub line)\n`);
});

test("the first case of a session names the preflight lines of the session start, the next one does not", () => {
  const work = mkdtempSync(join(tmpdir(), "wrap-start-"));
  try {
    const dir = join(work, "broker", "homes", "gh-1.wrap-type", "wrap");
    mkdirSync(dir, { recursive: true });
    const line = "coor wrap: preflight READY review-only: session starts review-only\n";
    writeFileSync(join(dir, "monitor.log"), line, "utf8");
    const code = [
      'log_of() { echo "$BROKER_DIR/homes/gh-1.wrap-$1/wrap/monitor.log"; }',
      'mark() { MARK=$(($(wc -c <"$(log_of "$1")"))); }',
      "case_idle_nudge() { WHY=boom; return 1; }",
      "run_case type idle-nudge 2>/dev/null",
      RUN,
    ].join("\n");
    assert.equal(
      probe(code, { work }),
      "0|2\n" +
        "FAIL idle-nudge: boom (the preflight level changed: preflight READY review-only: session starts review-only) | log: (stub line)\n" +
        "FAIL idle-nudge: boom | log: (stub line)\n",
    );
  } finally {
    rmSync(work, { recursive: true, force: true });
  }
});

test("a scratch path with a character of sed stops the run in each session, also in ask", () => {
  for (const session of ["type", "hold", "ask"]) {
    const check = `log_of() { echo "$WORK/$1/monitor.log"; }; permission_settings ${session} 2>&1; echo "exit $?"`;
    for (const work of ["/t/a|b", "/t/a&b", "/t/a[b", "/t/a\\b"]) {
      assert.match(probe(check, { work }), /cannot hold; use a TMPDIR of letters.*\nexit 1\n$/, `${session} ${work}`);
    }
    assert.match(probe(check, { work: "/t/a b" }), /^\{"permissions":.*\}\nexit 0\n$/, session);
  }
});
