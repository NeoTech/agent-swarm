# 588: the front of the order of `coor digest --help-wanted`

NeoTech/Camcraft#8241 lets free agents take the next review or audit
themselves, with `coor digest --help-wanted --take` (#529). Its order needs
two classes in front of the priority.

1. **A front class in the entry, no new command.** `WantedEntry` gets the
   field `front`. `sort_wanted` reads it before the priority. Dropped: a
   second command (`coor next --kind review`). The list, the lease and the
   second read of `--take` exist; a second command would repeat them.
2. **The fix of a red main is read from the issue comments only.** The
   reader is `names_fix` of `--riders`. `--riders` also reads a link from
   the PR to the issue, because a fix must not ride a train in doubt. Here a
   wrong hit would put a PR first that is not the fix, so the link is not
   read (Camcraft: a `Fixes #N` line in a different PR does not make that PR
   the fix). The account of the comment is not checked: the order gives no
   permission.
3. **The release list is a label of the rules: `release_labels`.** The
   built-in profile has `cut-list` and `cutlist`. The rule, the
   `release-cut` skill and `cargo xtask release-notes` of Camcraft name
   `cut-list`; the review of PR #591 found that the repository has only
   the label `cutlist`. Which name stays is a decision of Camcraft, so both
   are read. The label is read on the PR and on each open issue that
   it links. A closed issue keeps its labels, so the state of each linked
   issue outside the open list is read with its labels, and only an open
   issue counts. Camcraft counts only a label that the
   maintainer set. The label event is not read here: one more call for each
   PR, for an order that gives no permission. A rules file without the key
   puts no PR in this class.
4. **A read error of the red-main issues stops the command.** As in
   `--riders`: a list that can be cut can hide the issue that names the fix.
5. **The old reviewed head is text in the reason, not a new kind.** coor
   cannot classify the commits after a reviewed head (Camcraft uses `cargo
   xtask merge-plan --delta`). The agent that takes the entry classifies
   them first.
6. **The built-in profile sets `audit_safety_only = true`** (the Camcraft
   maintainer session, 2026-12-22). Camcraft needs the audit before the
   merge only under the safety floor. Without the key, `--take` gave an
   audit for each reviewed PR of the normal level, before the reviews of
   the same priority. The safety test is that of `coor digest`
   (`safety_paths`, `safety_words`) and the path list `audit_paths` of
   `--riders`: `crates/geometry/src` is only there, and a PR that changes
   only that path needs its audit. The two lists together are the paths
   of Camcraft docs/process/review.md ("The class follows the diff", "A
   safety PR is read from the diff"); a test pins each path. Cost: one `gh pr diff` for each PR with no hit of
   `safety_paths`.

Not in this change (see the issues that #588 names): a take that ends when
the work does not start, a refusal with a reason, `--riders` for each
author, and the capacity of the caller.
