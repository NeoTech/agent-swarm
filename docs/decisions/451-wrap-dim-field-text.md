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
   no Enter, and the log line `the input field did not show the typed text
   alone (other text was in the field)`.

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
  One case is not seen: dim text of the user that matches a hint in full
  (for example `Try "rm -rf build"`). The check drops a hint before it
  compares, so dim text of that form next to the typed line does not stop
  Enter. The risk is small: it needs dim text of the user that has the
  exact form of a hint. Comparing the dim text too would close it, but then
  a hint that stays next to typed text would stop each Enter, and no live
  Claude Code screen shows if that happens. Left open for a live check
  (review of PR #471).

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
