# 583: The live test of `coor wrap` asks for permissions

Status: taken by the worker of #583 alone (Autonomous Work Law). The details
can change. This record replaces the part of
[482](482-wrap-live-test.md) on the warning of the mode that skips the
permission questions.

## Chosen

1. **The `type` and `hold` sessions run in the manual mode with a settings
   file in the scratch folder**, as the `ask` session. No session uses the
   mode that skips the questions.
2. **The list has two rules**: `Bash(sleep 6)` and a read of the wrap log of
   the session. The cases make the model do only these two things. The log
   needs a rule because it is outside the work folder.
3. **These two sessions do not load the user settings**
   (`--setting-sources project`). A wide allow rule of the user would make
   the list wider, and the result would be different on each machine.
4. **An unexpected dialog fails the case.** The script waits for the end of
   the turn, records the text of the dialog and presses Escape. Escape
   refuses the command.
5. **The script stops when a session shows the warning of the bypass mode or
   runs in it.** It is a second check: no argument of the script asks for
   that mode.
6. **The script sends Enter, a digit or `y` only to the idle prompt.** The
   prompt is the framed field that `cli/src/wrap/screen.rs` also reads. A
   numbered menu blocks these keys, also with no question on the screen.
7. **A session that does not come back to the prompt ends by a signal**, not
   by a key. Its later cases fail.
8. **The script does not answer the folder trust question.** Rule 6 has no
   exception. A person trusts a parent folder one time and gives it in
   `TMPDIR`. This replaces the part of [482](482-wrap-live-test.md) on the
   trust question.
9. **A row that starts with a number counts as a menu in `type` and `hold`**,
   also with no selected option. A false `FAIL` on a numbered list of the
   model is visible; a false `PASS` on a menu is not.
10. **The run starts only on `READY full`.** A run on 0.1.20 at 88 % of the
    usage limit got `READY review-only`, and the level line started turns
    that no case expects. The script runs `coor preflight` with the same
    settings first and stops with exit 2 on another result. A `FAIL` line
    names the preflight lines of `coor wrap` in its case.
11. **The scratch path has a safe set of characters.** It goes into JSON and
    into a `Read` path pattern. One check that refuses the other characters
    is simpler than two kinds of escape.

## Dropped

- **`Bash(*)`, or a list of shell commands that a model can use.** The rule
  must stay as narrow as the cases.
- **A mode that refuses each question with no dialog.** It hides the dialog,
  and the case must name it.
- **An early end of the case when a dialog shows.** The waits of the case
  have limits, so the case ends without it.
- **An exception of rule 6 for the trust question.** The script then presses
  Enter on a menu, and a changed menu can have a different selected item.
- **A write of the trust into the configuration of Claude Code.** That file
  is of the user.
- **`[wrap] preflight = false` for the run.** The release must be tested with
  its default settings.
- **A wait in the script until the level is `READY full`.** A usage limit
  can need hours. A clear stop is better.
