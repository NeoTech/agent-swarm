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

Dropped: a short id on a different line of the same table or paragraph does
not stop the record. Such rows often name the base of a trial merge.
