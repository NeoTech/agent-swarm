# 449: dialog detection of the built-in claude profile

**Status**: proposed

**Chosen**:

1. The built-in `claude` profile has four dialog texts: `Do you want to`
   (the permission question), `Esc to cancel` (its footer), and
   `Enter to confirm` / `enter to confirm` (the footer of a selection, for
   example the folder trust question). When one shows anywhere on the
   screen, `field()` gives `Field::Absent`.
2. For each profile, a row other than the input line that starts with the
   prompt glyph and a numbered option (`❯ 1. Yes`, spaces allowed) gives
   `Field::Absent`. This check uses the layout of a menu, not its words, so
   it holds when the tool changes the text of a dialog.
3. The dialog texts are not searched in the rows of the input field. Else a
   direct message such as `Do you want to rebase?` would get no Enter after
   coor typed it, and the text in the field would hold each later line.
4. The two checks also apply before Enter. A dialog that opens after coor
   typed a line stops the Enter. This changes the case in "Risk" of
   [464](464-wrap-type-when-busy.md), where coor sent Enter. If the dialog
   stays for more than 5 seconds, the text stays in the field until the
   user sends or removes it.

**Why**: the audit of #447 found that the profile had no dialog text, so a
dialog with an empty framed field on the same screen gave `Field::Empty`.
Then coor typed a line and Enter, and Enter could accept the selected
option of a permission question. The two checks are independent: a dialog
with new words still shows a numbered cursor, and a dialog with no numbered
menu (the trust question) still shows its footer. The cost of a false hit
is only a held line: coor never types on `Field::Absent`, and the line
waits in the log (its age limit gives the nudge later).

**Dropped**:

- Only the menu layout check, with no texts: a dialog without a numbered
  option would pass.
- Only the texts: a new wording of the tool would pass silently.
- Require that the input field is the lowest content of the screen: the
  footer rows of Claude Code are below the field, and a dialog can show
  above a field that was not cleared, so this check would not block the
  case of the audit.
- Match the texts case-insensitively for each profile: it changes the
  meaning of `dialog` for user profiles in `config.toml`. Both spellings of
  the footer are listed instead.
