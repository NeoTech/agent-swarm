# 483: `coor wrap` types over the prompt suggestion of Claude Code

Issue: NeoTech/agent-swarm#483. Status: taken by an agent (Autonomous Work
Law). The maintainer can change it.

## Problem

The fix of #451 (#471, in 0.1.16): dim text in the input field is text, unless
it matches a `hint` of the profile. Claude Code 2.1.346 can show a
suggestion of a next prompt in the empty field of an idle session after a
turn. Its text changes (for example `yes, write the tests`), so no hint
matches it. The field read as `Text`, and `coor wrap` typed nothing: no
nudge and no direct line, for as long as the suggestion showed. That is the
normal state of an idle session.

## Facts from a live run

Claude Code 2.1.346 with haiku in a private tmux server, 2026-12-13
(`tmux capture-pane -e`):

- The field row is `❯`, a no-break space, then the suggestion in dim
  (SGR 2) with the default colour. The cursor is at column 2, at the start
  of the suggestion. The form is the same as the `Try "..."` hint.
- One typed character replaces the suggestion: the field shows only that
  character, not dim. A typed line in one write also replaces it.
- Backspace to an empty field (or Ctrl+U) shows the suggestion again.
- Right and Tab take the suggestion as normal text (not dim): then it is
  text of the user.
- Enter on a field with only the suggestion does not submit it (two Enter
  presses, no turn started).
- With the code of 0.1.16, a nudge and a direct line waited for more than
  30 seconds while the suggestion showed. No `typed:` line.

In the sessions of the author the suggestions did not show with the
default settings. In a session of the reviewer, with no variable and no
setting, a suggestion showed after turn 1 and turn 2, and not after turn 3.
Thus the defect of 0.1.16 is probable in normal use. They always
showed with `CLAUDE_CODE_ENABLE_PROMPT_SUGGESTION=1` in the environment of
Claude Code, and with `"promptSuggestionEnabled": true` in a `--settings`
file. `CLAUDE_CODE_ENABLE_PROMPT_SUGGESTION=false` stopped them, also with
`"promptSuggestionEnabled": true`. `"promptSuggestionEnabled": false` did not
stop them when the variable was `1`. Its effect alone was not separate from
the default on this host, so it is not verified as a workaround.

## Chosen

1. **A profile key `dim_is_suggestion`.** `true`: a field with dim text and
   no other text counts as empty for typing. The built-in `claude` profile
   has `true`. A profile of `config.toml` has `false` unless it sets the
   key, so the rule of #451 stays for each other tool.
2. **The check before Enter stays as it is** (#451, #453). `screen::read`
   gives the whole field text, the dim text too, when the field has text.
   Enter goes only when `screen::compare` says that the field shows the
   typed line alone. After coor types, the field shows one of these:
   - the typed line alone (Claude Code): Enter;
   - the typed line and dim text: `Text`, the compare says `Other`, no
     Enter (`the input field showed a text that is not the typed line`);
   - dim text alone (the typed text did not show): `Empty` with no text, no
     Enter, and the Enter is owed (#476). A late Enter needs the typed line
     in the field, so it never goes on the dim text.

## Why this does not open #451 again

The defect of #451 was an Enter that submitted text that coor did not
write. Its fix had two parts: dim text is text for typing, and the compare before
Enter. This change gives up the first part only for a profile that sets
`dim_is_suggestion`. The second part stays for each profile. So coor never
submits dim text: the worst case is a line of coor typed next to dim text
of the user, and no Enter. The user must then remove the line of coor. For
Claude Code this case needs typed text that is dim; Claude Code 2.1.346
draws typed text normal (also seen in #476).

## Cost

- A tool that sets `dim_is_suggestion` and draws text of the user dim gets
  the line of coor next to that text (no Enter). If the field stays dim, the
  field reads empty: the Enter is owed, the line counts as lost after 60
  seconds, and the next line is typed after it. No text is submitted.
  Claude Code 2.1.346 draws typed text not dim, so the built-in profile
  does not have this case.
- A suggestion that wraps onto a second row of the field is not an empty
  field of one row: the field reads `Absent`, and the lines wait (fails
  closed). Not seen live.
- Not checked: a suggestion during a turn, and a suggestion that comes in
  the time between the check of the screen and the typed line (the typed
  character replaces it, as above).

## Dropped

- **Add the suggestion text to `hint`.** Its text changes after each turn.
- **A hint of `*` for claude.** The config refuses it (#451). A key with
  its own name says what it is for, and a profile of the file does not get
  it by accident.
- **Tell a suggestion from text of the user by position or colour.** The
  suggestion has the same form as the `Try "..."` hint and the dim text of
  #451: prompt, no-break space, dim, default colour, cursor at the start.
- **Send Right or Tab to take the suggestion away.** Both take it as text of
  the user.
- **Turn the suggestions off for the user.** coor does not change the
  settings of the tool.

## Tests

`cli/src/wrap/screen_suggestion_tests.rs` (the recorded screen: a
suggestion alone is empty, normal text is text, dim and normal text is
text and the compare says `Other`, a suggestion on two rows),
`cli/src/wrap/deliver_text_tests.rs` (screen, read and step: Enter when the
typed line replaces the suggestion, no Enter when the suggestion stays),
`cli/src/wrap/config.rs` (the key), `cli/src/wrap/pty_suggestion_tests.rs`
(a fake tool in a pseudo-terminal that draws the suggestion and replaces
it, or keeps it), `cli/src/wrap/pty_field_tests.rs` (#451 for a profile
without the key).
