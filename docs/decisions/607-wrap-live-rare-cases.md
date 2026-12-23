# 607: Three rare cases of the live test of `coor wrap`

Status: taken by the worker of #607 alone (Autonomous Work Law). The details
can change. This record adds to [583](583-wrap-live-permissions.md).

## Chosen

1. **The capture that shows the dialog decides.** `settle` reads one capture
   for each look. When it shows an unexpected dialog, the text of that
   capture stays in `SEEN`, and `refuse_dialog` uses it. A dialog that is gone
   one moment later thus still fails the case and is named.
2. **A dialog that is gone gets no key.** If the session shows the idle prompt
   again, Escape has nothing to refuse. In each other state the script
   presses Escape, as before.
3. **The first case of a session starts its preflight lines at the start of
   the log.** The log is new in each run, so no older line can be in it. The
   line `session starts review-only` is then in the `FAIL` line of that case.
4. **The check of the scratch path runs for the `ask` session too.** Its
   settings file does not have the path, but `sed` gets the path to hide it in
   the report.

## Dropped

- **A mark for each session before `start_session`.** It is always 0, and the
  bash 3.2 of macOS has no associative array to keep it.
- **An escape of the path for `sed`.** One check that refuses the characters
  is simpler (rule 11 of 583).
- **A `PASS` for a dialog that closes with no key.** A false `FAIL` is visible;
  a false `PASS` is not (rule 9 of 583).
