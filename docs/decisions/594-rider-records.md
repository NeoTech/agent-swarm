# 594: `coor digest --riders` reads the review of a contributor and four more forms of the quick gate record

Rows 1 and 5 of #594. Rows 2 to 4 are in `594-rider-readers.md`.

1. **A review of a contributor counts only with the reviewed label of a
   collaborator.** Camcraft counts a review of an account without push
   access (docs/process/review.md, "Only collaborators' reviews count",
   condition 1). Its merger then reads the review owner record, the writers
   of each commit and the records on the linked issues. `coor digest` has
   none of these reads. It takes one fact in their place: a collaborator
   set `clean-head` after the review (`outside_review_label`). The review
   names the head, so the label is also newer than the head. Dropped:
   counting each clean review of each account (one account with no access
   could make a rider), and the reads of the merger (many requests for each
   PR). A review of the account of the PR author does not count for a
   contributor: the commit writers are not read.
2. **A finding of a contributor holds.** With the label rule, a record with
   the review marker of each account is read. A `BLOCKER` of a contributor
   is a change request in Camcraft. An account with no access can thus hold
   a PR out of the list with one record. That is the safe direction, and
   the list merges nothing.
3. **`<n> steps, 0 failed` is a green result.** `cargo xtask gate quick`
   ends with this summary, and the authors copy it with no green word.
   Before, `0 failed` alone was not a result, on purpose. That stays: the
   line needs a number of steps that is not 0. A plan with `0 steps` is
   not read: the authors write it in several forms, each with `no` or
   `nothing`.
4. **The gate by its name.** A record line can name `quick gate` or `quick
   plan` (`gate_names`) in place of the command. The other tests of the
   line stay: a result, no red word, no intent word, the head.
5. **`no file changed` is cut** (`gate_ignore_phrases`). The authors write
   "no file changed after it" in the record line to say that the gate ran
   on the head. `no` is a red word. The phrase is cut from each line of the
   record. Dropped: `no` and `not` as red words only next to a list of
   result words. A list of harmless phrases is easier to check than a list
   of all results.
6. **The head by a short id, and the base.** A record line that names the
   head by 7 hex digits or more, and no different short id, is a record of
   the head. The full id after the word `base` is not a different head.
7. **Not done: the table of the steps.** Many records have the head and the
   command on one line and the result in a table of steps below it, or in a
   comment. Reading that table safely needs the rows of the plan (the
   number of steps that the text names against the number of rows). It is
   a different change. Also not done: a record that counts for a later head
   in class SAME (git objects are not read).

No run against NeoTech/Camcraft was possible for the author (no local
build). The count of riders before and after is not known.
