# 476: `coor wrap` sends a late Enter after a stall of the host

Status: proposed (decided by the worker of #476). The maintainer can change
each item.

## Problem

On 2026-12-12, `coor wrap` 0.1.15 typed a nudge into two idle Claude Code
2.1.346 sessions and logged
`no Enter for the typed line: the input field did not show the typed text`
in each. The text was in the field: the user pressed Enter 53 minutes later.

## Cause

A stall of the host longer than the give-up time of 5 seconds. The kernel
log of the host had a page allocation stall of 13 seconds while swap was
full, in the same minute as the typed line in both wrap logs (between the
messages of 20:40:39 and 20:42:19 UTC). The tool showed the typed text after
the give-up time. coor stopped, and nothing sent the Enter later.

The nudge was correct by the rules of `docs/wrap.md`. It was owed for an
earlier line to the agent id (a broker event of 20:14:46 in one log, a
message of 20:03:17 in the other), not for the lease broadcast before the
typed line. It waited because a nudge needs 1.5 seconds with no output, and
Claude Code updates the time of a running background agent each second.

## Decision

1. **The Enter is owed after the give-up time.** The line
   `no Enter ... (field: <state>, screen: <cols>x<rows>)` stays at 5 seconds,
   so that each slow tool stays visible in the log. Then the Enter is owed.
2. **Proof before a late Enter.** coor reads the first row of the field after
   the prompt (`screen::typed`). The row must be the start of the typed line,
   with at least 5 characters (`[coor`) or the whole line when it is
   shorter. A shorter start waits. The user must have pressed no key after
   the text was typed. The key check is made again under the writer lock,
   as for the normal Enter. Log:
   `coor wrap: late Enter for the typed line after <n> s`.
   A line longer than the first row can show as the paste mark of the tool
   (Claude Code 2.1.346 showed a direct line of 1241 characters as
   `[Pasted text #1]`, and `[Pasted text #1 +N lines]` for more lines). The profile key
   `paste_mark` gives the start of the mark (built in for `claude`:
   `[Pasted text #`; none for a profile of the file unless it sets it). A
   first row that starts with the mark is the typed line. The key check
   stays, so a paste of the user after the typed text gets no Enter. One
   case stays open: the user pastes text during a stall, 3 seconds or more
   before coor types, while the screen model still reads an empty field.
   The field then starts with the mark of the paste of the user, and a
   late Enter submits the paste of the user together with the line of
   coor. The reviewer found this case in the code and did not run it.
3. **No Enter on doubt.** A key of the user or other text in the field ends
   the owed Enter with no Enter: `coor wrap: no late Enter for the typed
   line: <reason>`. The line stays with the user, as before.
4. **Nothing on top.** While the Enter is owed, coor types no other line, also
   when the field reads empty or absent: during a stall the screen model can
   show the old empty field. 60 seconds after the typed text
   (`Timings::owed`), the line counts as lost
   (`... showed no text in 60 s: the line counts as lost`) and the next line
   can be typed only when the field reads empty and the tool wrote output
   after the typed text: only then the screen model is newer than the text.
   A tool that wrote nothing since keeps the Enter owed with no limit, and
   the log gets one line (`the Enter of the typed line stays owed: ...`).
   The review found the first form of this rule (60 seconds with an empty
   field) wrong: after a longer stall the next line went on top of the old
   one, and the field held both lines with no Enter.
5. **Diagnostics.** The 5-second line has the field state and the screen
   size. `COOR_WRAP_TRACE=1` adds the form of the lower 12 rows of the screen
   model before each typed line and at the stop: frame lines, the prompt row
   and the counts of text and dim cells, never the text.

## Dropped

- **A longer give-up time only.** A stall has no upper limit, and a long
  give-up time also delays the log line of a real problem.
- **The text check on the normal Enter path.** A wrong compare (for example
  a tool that draws the prompt row in a different form) would turn each good
  Enter into a line with no Enter. Before 5 seconds the key check is
  enough. This stays for #453.
- **Move the 5-second line to the 60-second bound.** The event then shows
  only after a minute, and a late Enter would hide that the tool was slow.
- **A fixed bound with no output check.** See item 4.
- **The text check on the paste mark for each line length.** A line that
  fits on the first row never becomes a mark, so the mark is other text
  then.
- **An Enter with no text proof.** After a stall the user can have typed or
  changed the field; an Enter could send text of the user.

## Candidates excluded by tests

Done in a private tmux server with the panes of the report (125x30 and
148x30, client 480x89), a mock broker and Claude Code 2.1.346 (haiku), with a
temporary dump of the screen model and of the raw output:

- a resize of the window or client before, at and after the typed text
  (also in the same 50 ms tick; Claude Code draws the full screen again);
- 9 minutes idle; a background shell; a running background agent with its
  list below the field; the recap block; the dim prompt suggestion; a
  scrolled transcript (Claude Code turns on mouse reports, `?1003`);
- dim typed text (it is not dim);
- focus reports (no new drawing; a pane without focus still draws);
- the focus in the task pill or in the agent list (`❯ ● main`): the typed
  line goes into the field and gets its Enter;
- a stopped tmux client: tmux still reads the panes.
