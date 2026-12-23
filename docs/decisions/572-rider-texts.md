# 572: four texts that `coor digest --riders` read wrong

Issue: #572. It continues `535-digest-riders.md`.

- **A `Maintainer:` line in a code block is not his word.** One function,
  `maintainer_lines`, reads the lines for `coor digest`, `--help-wanted` and
  `--riders`. It uses the fenced code blocks of `digest_fence.rs`. A line
  that starts with `>` did not count before and does not count now. This
  holds for each decision: a hold in a code block does not count either.
- **A list number before a verdict.** `1. Verdict: FAIL` is a failed verdict.
  The reader of the findings already removed such a number. The audit reader
  now uses the same function.
- **The head of a gate record.** A gate line that does not name the full head
  needs an own line that names it. A head in a quote or in a code block does
  not count. A different full id still makes the head unsure, also in a
  quote.
- **A short id on the gate line.** A line that names a different commit by a
  short id (7 to 39 hex digits) is not a record of the head. Two exceptions:
  - The line names the full head too. Then the short id is often the base
    (`main 3c857306c4`), and the line counts.
  - The id has decimal digits only. A run number or a date has the same form
    (`quick-20261222-100617`). It is a commit id only after `on`, `at`,
    `head`, `commit` or `sha`.
- **`is not a` denies nothing.** Only `is not a fix` and `is not the fix` say
  that a PR is not the fix of a red main. In doubt, a named PR is the fix.

## After the review of PR #574

- **A fence can open a list item.** `- ~~~text` and `1. ~~~` open a fenced
  code block (CommonMark, "List items"), also with a backtick fence. The
  list marks count for the indent of the block. A fence that ends a block
  cannot follow a list mark: a block that does not end hides more lines,
  and that is the safe side for a `Maintainer:` line and a gate record.
- **A tab after a list mark.** `1.<tab>Verdict: FAIL` is a failed verdict.
  `strip_list_number` takes a space or a tab after the mark.
- **An indented head.** A head on a line indented by 4 columns or more is
  in an indented code block. It is not the head of the record.
- **Each parent of a stacked line.** Each `#<number>` after the stacked word,
  up to the end of the sentence, is a parent: `Stacked on #12 and #13` has
  two parents. A number in a later sentence (`Stacked on #12. Fixes #40`) is
  not a parent.
- **A run in an edited text.** A run link in a text that a different account
  edited is still read. A green run that only such a text names is dropped;
  each other run stays. In doubt, a red run is red. A run that cannot be
  read fails condition 4, as before.
- **The body of a red-main issue.** The reader takes the issue body with
  the comments. `coor digest --help-wanted` uses the same reader, so its
  front order sees the body too.

## After the second review of PR #574

- **The end fence of a list item.** A fence that opens a list item
  (`- ~~~text`) ends at a fence with up to 3 columns more than the item
  (CommonMark, "Fenced code blocks"): a `~~~` line with 4 spaces ends it. A block that does
  not end would hide a failed verdict after it, so here the spec is the
  safe side. A fence with 4 columns or more than the item is still code.
- **Nested list marks.** The verdict reader removes list marks, numbers and
  emphasis marks until none is left: `+ 1. Verdict: FAIL` and
  `1. 1. Verdict: FAIL` are failed verdicts.
- **The end of a stacked sentence.** A `.`, `;`, `!` or `?` ends the
  sentence only before a space or the end of the line. The periods of a
  link (`[#12](../pull/12)`) do not end it. A parent named only by a URL is
  not read, as before: the rule reads `#<number>`.
- **A quote in a list item.** A line that is a quote after its list marks
  (`- > head ...`) is a quote: its head is not the head of the record.

## After the third review of PR #574

- **A list fence ends with its item.** A text line with fewer columns than
  the list item of an open fence ends the item, and the fenced block ends
  with it (CommonMark, "List items" and "Fenced code blocks"). The line is
  then read again outside the block: `Verdict: FAIL`, a new item
  (`- Verdict: FAIL`), a newer `Maintainer:` hold line, or a fence at the
  left edge that opens a new block. A blank line does not end the item.
  This takes back the safe side of the second review for this case: a block
  that does not end hid a failed verdict and a newer hold.
- **Indented code in a list item.** A list mark with 5 columns or more
  after it (`-     head ...`) starts an indented code block (CommonMark,
  "List items"). Its head is not the head of the record.
- **Indented fences and `Maintainer:` lines (fifth review).** A line with 4
  columns of indent more than its list item (0 for none) is indented code
  or text, so it opens no fenced block (CommonMark, "Fenced code blocks").
  A `Maintainer:` line that can be indented code is an example, as in the
  rider readers. In doubt, this drops also a hold line with 4 columns of
  indent; such a line shows as code on GitHub, so it is not a usual hold.
  The findings reader skips a quote after list marks (`1. > Findings`).

Dropped: a short id on a different line of the same table or paragraph does
not stop the record. Such rows often name the base of a trial merge.
