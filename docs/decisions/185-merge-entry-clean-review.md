# The review result on the merge entry of the same head

Status: decided. The maintainer chose the recommended option ("Use
recommendation", 2026-12-02) on NeoTech/agent-swarm#185. Found in #156. The
gap row is in `docs/dataflow.md`, table "Expected and implemented now".

## Problem

The merge queue takes `--head` from the agent. The broker does not read
GitHub. It cannot know if a clean review exists on that head. Each merge
entry depended on the agent alone.

## Recommendation that the maintainer took

In a first step, the broker records the result of the review slot and
warns on a merge entry that has no clean review of its head. A refusal
comes later, behind a setting that the maintainer turns on.

## Chosen

- **The reviewer gives the result on release.** A review `release` takes an
  optional `verdict`: `clean` or `changes` (`coor queue review release
  --verdict <clean|changes>`). Only the holder of the active review lease
  gets to the release, with its agent, PR, head, base and `lease_id`. So
  only the agent that held the review slot records a result. An expired or
  forced-out reviewer records nothing.
- **A result is for the exact PR, head and base.** The broker stores the
  verdict, the reviewer agent and the broker time in the queue state
  (`reviews`). A new result of the same PR, head and base replaces the old
  one, so a later `changes` cancels an earlier `clean` and the reverse. The
  channel keeps at most 32 results. Above that, the oldest result that no
  queued merge entry needs goes first, so a reviewed entry that waits does
  not lose its result. The release of a merge lease keeps the result: a
  release is not always a merge (the merge can fail on GitHub), and the
  same head can then queue again without a new review.
- **The old review lock records no verdict.** A channel that turns the
  rule on must use the review queue.
- **The merge entry shows it, computed on each read.** Each merge entry in
  an answer, in `list` and in the console data has `review` (the result
  of its exact head) and `review_warning` when there is no clean result:
  `no_review`, `stale_review` (results only for a different head or base) or
  `changes_requested`. The event body has `review_warning` only (#242):
  the event stays small, and a monitor that needs the result reads the
  entry. The broker does not store these fields on the
  entry. A result that comes after the enqueue shows at once.
- **The warning does not block by default.** `enqueue`, `next` and `check`
  work as before. The terminal console shows `clean review` or `no clean
  review (<warning>)` on the queue line.
- **The refusal is an admin rule, off by default.** `rules` takes
  `require_clean_review` (`coor queue merge rules --require-clean-review
  true --reason <text>`). Only the full `admin` role changes it, as the
  other queue rules. While it is on, the broker fails closed:
  - a merge `enqueue` without a clean result of the head gets 409
    `review_required`;
  - `next` skips such an entry (as it skips a blocked dependency) and gets
    409 `review_required` when no eligible entry has a clean result;
  - a merge `check`, and a `next` that returns the active lease, get 409
    `review_required` when the head lost its clean result after the take.
- **Old clients and old state stay valid.** A release without `verdict`
  records nothing. A stored state or a format 2 snapshot without `reviews`
  loads as before. The rule is stored only while it is on, and `reviews`
  only while it is not empty, so a channel that does not use the feature
  writes the same state and the same snapshot as before. Restore validates
  each result strictly: known fields only, a 40 digit head, a branch name,
  a known verdict, an agent ID, a time not after the export time and one
  result for each PR, head and base.

## Dropped

- **Refuse at once.** The maintainer chose the warning first. An agent
  that does not send `--verdict` yet would be locked out of each merge.
- **The broker reads GitHub reviews.** The broker stays free of GitHub
  reads (decision 96). Passing checks and the draft state stay with the
  agent. The verdict is the word of the reviewer agent: it is not a GitHub
  approval, and the agent still checks GitHub before each merge.
- **Refuse a review by the agent that enqueues the merge.** The broker does
  not know the PR author. The agent that enqueues a merge is not always the
  author. The result names the reviewer, so a person can see a self-review.
- **Store the result on the merge entry.** A result that comes after the
  enqueue, or a later `changes`, would need a second write to each entry.
  A computed field cannot be out of date.
- **Remove the results of a PR on its merge release** (first draft, review
  of this change). A failed merge would then need a new review of the same
  head.
- **An audit line for the rule.** The rule change writes the
  `queue_rules` event with the actor and the reason, as the other queue
  rules do.
- **A new `verdict` operation.** It needs its own permission row and
  identity checks. The release already proves that the caller holds the
  review slot of that exact head.
