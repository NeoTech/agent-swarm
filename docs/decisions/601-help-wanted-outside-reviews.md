# 601: two review rules of one repository are settings of the rules file

The pre-tag check of 0.1.20 found two wrong classes in `coor digest
--help-wanted` on NeoTech/Camcraft: a PR with a review of a contributor was
listed for a review, and a PR whose review failed its audit was listed for
a second audit.

1. **Each rule is a setting, off by default.** Both are rules of
   NeoTech/Camcraft, not of each repository (the maintainer, 2026-12-22).
   `outside_reviews` and `failed_audit_voids_review` are `false` when the
   rules file does not have them, and `true` in the built-in Camcraft
   profile, as `audit_safety_only` is. A test pins that rules without them
   give the list of 0.1.20, and make no new read. Dropped: the new
   behaviour for each repository.
2. **A contributor's record is read only when it is sure.** The account is
   not the account of the PR author; no different account edited the
   record; its findings line can be read. Each other record is not read,
   as before this change. Dropped: reading a record whose findings cannot
   be read as a hold. For a collaborator that is the rule, but on
   2026-12-22 it would have hidden Camcraft PRs 7709 and 7997 from the
   list, whose findings line has a remark that this reader does not read
   yet (#594, PR #596).
3. **The label `clean-head` is not asked for.** In `--help-wanted` the
   question is "does this PR need a review". A PR with a clean review of a
   contributor needs the label of a collaborator, not a second review.
   `--riders` asks for the label (PR #597).
4. **One more read, only where it is needed.** The editors come from
   GraphQL (`read_edits` of `--riders`), only for a PR that has a review
   record of a contributor. The read is tried two times. If it fails, the
   records of contributors on that PR are not read, and the command does
   not stop.
5. **Only the newest audit of the head can void a review.** The audit
   marker names the head, not the review. When the newest audit failed,
   each review of the head that is not newer does not count. A later audit
   that passes ends the failed one (Camcraft PRs 8094 and 8122: the auditor
   passed the review after the missing rows came). Dropped: each failed
   audit voids, which lists those two PRs for a review that they have.
6. **`audit_failed` is not changed.** It reads an audit as failed in doubt.
   With the new setting a wrong "failed" lists a PR for a review, before it
   listed it for an audit. Both cost one job and merge nothing.

A fact that this change does not touch: a repository with no rules file
gets the built-in Camcraft profile (`load_rules`), so it gets the two
settings as `true`. That is so for each key of the profile since #351.
