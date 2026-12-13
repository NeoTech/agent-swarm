# 451: dim text in the input field of `coor wrap`

Issue: NeoTech/agent-swarm#451. Status: taken by an agent (Autonomous Work
Law). The maintainer can change it.

## Problem

`is_text()` in `cli/src/wrap/screen.rs` read each dim (SGR 2) cell as no
text, so that a dim hint did not block delivery. Text of the user that a
tool or theme draws dim then also read as no text. `field()` gave `Empty`,
`coor wrap` typed its line and sent Enter, and the text that was already in
the field was sent with it.

## Chosen

The two parts of the fix suggestion of the issue, both:

1. **Dim text is text, except a known hint.** A profile has a list `hint`
   (`[wrap.tool.<name>] hint = [...]`). The dim text of the field counts as
   empty only when all of it, with no whitespace, matches one hint. `*` in a
   hint matches any text. The built-in `claude` profile has the two dim
   hints of the screens recorded from Claude Code 2.1.346 on 2026-12-12
   (`cli/src/wrap/screen_tests.rs`): `Try "*"` and
   `Press up to edit queued messages`.
2. **Before Enter, the field holds the typed text alone.** `screen::read`
   gives the text of the field. `Deliverer` keeps the text that it typed.
   Enter goes only when the two are the same. Else, after the give-up time,
   no Enter, and the log line `the input field showed a text that is not
   the typed line`. #453 added the same check on `main` with a different
   text reader (`screen::field_text`, dim text not read). The merge keeps
   one check: the `Deliverer` and log lines of #453, and the text of
   `screen::read`, which also has dim text.

Whitespace is not compared, in the hints and in the typed text. A tool can
wrap a long line at a space and indent the next row, and Claude Code puts a
no-break space after `❯`. The visible characters are all compared, in order.

A hint of only `*` (or empty) is a config error: it would make each dim text
empty again.

`is_text()` (used by the screen model to mark text that a smaller window
cuts) now counts dim text too. A cut hint then keeps the field blocked until
the tool draws again. That fails closed.

## Why

- Part 1 stops the typing: a field with dim text of the user is `Text`, so
  coor types nothing into it.
- Part 2 is a second check for each case that part 1 misses (a tool that
  keeps old text out of view, a hint list that is too wide, a dim prefix
  next to the hint). coor sends no Enter on other text that it can see.
  The check compares all text of the field, also dim text that matches a
  hint (review of PR #471): a hint and dim text of the user in the form of
  a hint (for example `Try "rm -rf build"`) look the same. Such a draft
  still reads as an empty field, so coor types its line, but the check
  then sees the draft and sends no Enter. If a tool keeps a hint on the
  screen next to typed text, each Enter stops (fails closed); the recorded
  Claude Code screens do not show that, and no live session checked it.

Changed by #483: Claude Code 2.1.346 shows a suggestion of a next prompt
as dim text with a text that changes, so no hint matches it, and coor typed
nothing in an idle session. The profile key `dim_is_suggestion` (built in
for `claude`) makes dim text alone an empty field for typing. Part 2 stays
for each profile, so coor still never submits dim text
([decision 483](483-wrap-prompt-suggestion.md)).

## Cost

- A new dim hint of a new Claude Code version is not in the list. The field
  then reads as `Text`, and coor types nothing (fails closed). The messages
  stay in the log. Add the hint to the profile (built-in or `config.toml`).
- A tool that shows typed text in a different form (for example a long
  input as a short label) gets no Enter. Not seen with Claude Code 2.1.346
  for one-line input; not exercised for a line of 2000 characters.
- A profile in `config.toml` with no `hint` now reads each dim text as text.

## Dropped

- **Hide only dim text that touches the prompt.** Position does not tell a
  hint from dim text of the user.
- **Only the Enter check, no hint list.** Then coor types into a field with
  dim text of the user, the check stops Enter, and the field then holds the
  text of the user and the typed line together. The user must clean it up.
- **Exact hint texts, no `*`.** The recorded `Try` hint holds one example
  prompt in quotes. A fixed text matches only that one example, and an
  other example would block each delivery.
