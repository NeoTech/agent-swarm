# 616: the block reader fails closed on unclear Markdown blocks

The review of PR #574 found five more texts that the block reader of
`coor digest` reads wrong (#616). Each fix of PR #574 added one more
CommonMark rule (list items, tab stops, indents of end fences), and each
review found one more gap. The rules for fences in list items, in quotes
and after tabs are long.

**Chosen.** Less parsing, and a safe side for the rest
(`cli/src/digest_fence.rs`, `blocks`):

1. Only a fence at the left edge with an end fence at the left edge is
   read. The lines in it are code.
2. A text is unclear when it has a fence-like line in a different place (a
   list item, a quote, an indent), an end fence with an indent, a fence
   with no end, a tab in the indent or the marks of a line outside a
   block, or an HTML comment over more than one line. The review of
   PR #618 added two forms: an end fence with white space other than
   spaces and tabs after it (a no-break space), and a carriage return with
   no line feed after it (CommonMark ends a line there). The reader of
   an unclear text splits its lines there too, so a hold or a fail after
   such a carriage return still counts.
3. An unclear text gives no positive word: no clean findings
   (`findings unreadable (unclear Markdown blocks)`), no merge line and
   no green quick gate record. Its negative words (a hold, a blocker, a
   fail verdict, `Not built`) are read from each line, also from the lines
   in a block.
4. In a clear text, a line indented by 4 columns or more can be indented
   code. It gives no positive word (a clean findings line, a merge line, a
   gate line), but its negative words count. Thus an indented
   `Maintainer:` hold now holds the PR.

The list-item tracking of the fence reader (`track_items`, the item
column of an open fence) is removed.

**Cost.** A clean review or audit that puts a fence in a list item or in
a quote is now `findings unreadable`. The reviewer moves the fence to the
left edge, or writes the review again. Real reviews in
`schema/digest-review-cases.json` keep their result.

**Dropped.**

- A full CommonMark block parser (a new dependency or more code). It
  reads more texts as clean, but each gap in it can hide a fail.
- A fix of only the five texts of #616. The next text of the same class
  would hide a fail again.

**Leftovers (rare, not fixed here).**

- A lazy continuation line after a `>` quote (`> quote` and then a line
  with no `>`) is in the quote in CommonMark. The reader reads it as an
  own line. The line is still a text of the same author.
- An HTML block other than a comment (`<details>`, `<pre>`) is read as
  text.
