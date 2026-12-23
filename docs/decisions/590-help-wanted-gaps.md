# 590: gaps of `coor digest --help-wanted` and `--riders`

Issue: NeoTech/agent-swarm#590 (six points and one comment).

## Chosen

1. **`--refuse` is a mode of `--help-wanted`, next to `--take`.** It releases
   the lease first and sends the line second. A line with no release would
   say something that is not true; a release with no line is reported as an
   error, and the line waits in the outbox. The text is checked before the
   release, so that a text that `coor send` refuses releases nothing.
2. **The caller of `--refuse` is the agent of the token.** An option or a
   setting can name a different agent, and an admin token can release each
   lease. The lease must have this holder, and the release names its
   `lease_id` (#566).
3. **`--skip` is given by the caller.** coor does not keep a list of refused
   PRs: a refusal can end (a `HOLD` ends), and a stored list would hide the PR
   with no sign.
4. **`--all-authors` is an option of `--riders`.** The conditions do not
   change. An outside PR fails the conditions that it fails with `--author`.
5. **A writer is read from the PR comments and the commit messages.** The
   check covers `review` and `audit` only. A takeover by a writer is a normal
   continuation. A record counts only from a collaborator, so that a stranger
   cannot hide a PR from an agent. A released record counts, because the agent
   wrote on the branch.
6. **A failed read of the commit messages removes the entry, with a note.**
   In doubt the agent is not independent, and a review by a writer does not
   count.
7. **`--capacity` has the level names of the Camcraft skill
   `self-assess-compute`.** `review-only` permits only a review: the PR test
   runner can build for it. An audit runs a test of the review again, and a
   takeover needs a gate.
8. **The order has its own strict reader of "the fix"**
   (`cli/src/digest_help_fix.rs`). `names_fix` of `--riders` does not change:
   there, a PR in doubt must not ride.
9. **`BrokerClaims` moved to `digest_help_claims.rs`, and `WantedFilter` to
   `digest_help_filter.rs`**, because of the 400-line limit.

Point 4 of the issue (`audit_safety_only` and `audit_paths`) is on `main`
since #588.

## Dropped

- A read of the capacity from the `STATUS` lines of the channel: the text is
  free, and a line can be old.
- A read of the writer record on the linked issue: one more read for each
  linked issue, and the `Agent:` line of the commits covers most cases. The
  limit is in `docs/digest.md`.
- A match of commit authors by GitHub account: many agents share one account,
  and the list would become empty for each of them.
