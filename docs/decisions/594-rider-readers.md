# 594: three readers of `coor digest --riders` follow the records of Camcraft

On 2026-12-22, `coor digest --riders` of 0.1.19 gave no rider for
NeoTech/Camcraft, with 93 reviewed open PRs. This change corrects rows 2 to
4 of #594. Rows 1 (a review of a contributor) and 5 (the quick gate record)
are a later change.

1. **A free remark in brackets after the `NIT` count is canonical.** Before,
   only ` (inline)` was. Real reviews write `(in this body)` when the
   kit cannot post inline comments. The counts are still read in full by
   one anchored form. The remark cannot change them: a remark with a
   bracket in it, with a finding tag or with `not built` makes the line not
   canonical, as before. This also changes `coor digest` and
   `--help-wanted`, which use the same reader. Two recorded cases change
   their state: Camcraft#5702 (now `open`, 2 `BLOCKER`: it held before and
   holds now) and Camcraft#5757 review 6212499561 (now `clean`). Dropped:
   a list of permitted remarks. The reviews write new ones each week.
2. **The last tag can be `new NIT`.** An audit of Camcraft wrote `0 new
   NIT`. The `NIT` count is not used. `new BLOCKER` and `new SHOULD-FIX`
   are not read.
3. **`SHOULD-FIX` alone does not fail a rider.** Camcraft
   docs/process/review.md: only a `BLOCKER` is a change request and holds a
   merge. `merge_holding_findings` (`digest_review.rs`) is `open_findings`
   with `Findings::stops_count`: a `BLOCKER`, a `Not built` verdict and
   findings that cannot be read still fail condition 2. `coor digest`
   without `--riders` keeps `open_findings`: its mark is a help for the
   maintainer, and a `SHOULD-FIX` is worth his look. An audit with a
   `SHOULD-FIX` finding still does not pass.
4. **An audit can pass by its verdict line.** Camcraft asks an audit for
   the marker, the `Agent:` line and a table, not for a findings line, and
   its auditors write `Verdict: PASS`. The verdict is read only when the
   audit has no word about findings (no findings label, no line that starts
   with a finding tag, no negated or changes verdict, no `Not built`), so a
   findings line that cannot be read is never repaired by a verdict. The
   first word after the label must be `pass`, `passed` or `passes`, and
   the line must have no word of doubt. Dropped: `clean` and `ok` as pass
   words (no real audit of the sample needs them), and one reader for
   `--riders` and `--help-wanted`. `--help-wanted` reads an audit as passed
   unless it fails (`audit_failed`); a wrong pass there costs one audit
   that is not offered, and the merger still reads it. The two readers
   stay different until rows 1 and 5 are done.

A wrong `RIDER` line merges nothing: the merger reads each condition again.
