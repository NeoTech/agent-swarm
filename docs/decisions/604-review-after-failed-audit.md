# 604 and 603: a review after a failed audit, and `changes no label`

Follow-up of #601 (PR #602), from its review and its hand walk.

1. **#604: the reviews are counted again without the dropped records.**
   `collect_reviews` keeps one review of each agent on the head, not always
   the newest. With `failed_audit_voids_review`, the review records of the
   head that are not newer than the failed audit are left out, and the
   count runs again. So a newer review counts, also from the agent whose
   older review failed the audit; the PR is then an `audit` entry. Dropped:
   a change of `collect_reviews` to keep the newest review of each agent.
   That changes `coor digest` for each repository, and this fix is for one
   setting.
2. **#603: `changes` with a negation right after it is no fail word**
   (`changes no label`, `changes nothing`). `not` is no such negation:
   `Verdict: changes not made` is a failed audit. Dropped:
   "a verdict that starts with a pass word fails only in its first
   sentence". It reads `Verdict: pass. But the test fails.` as a pass, and
   the reader fails an audit in doubt. One reader for `--help-wanted` and
   `--riders` stays open for PR #596.
