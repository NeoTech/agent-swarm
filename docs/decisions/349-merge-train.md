# 349: merge train, an optional mode of the merge queue (design)

Status: accepted (the maintainer approved the design on 2026-12-06).
Stage 2 is built behind the switch; section 16 lists where the code
differs from this design. Written by
the agent `coor349design-mkinney` (Contributor Trust). Section 14 has the
questions for the maintainer, each with a recommended answer. Until he
answers, the recommended answers apply to the design work only. Nothing
changes on a live broker or on NeoTech/Camcraft before stage 2 and the
switch.

Source: issue #349. Related: [the review and merge queues](82-review-merge-queues.md),
[the clean review rule](185-merge-entry-clean-review.md),
[dependency order](186-merge-order-after.md),
[the red-main hold](190-red-main-hold.md),
[the queue limits](334-queue-limits.md),
[the refresh order](352-queue-refresh-order.md),
[the removal of the GitHub App](96-remove-github-app.md),
the [threat model](19-threat-model.md) and `docs/protocol.md`, section 20.

## 1. Problem, with numbers

The merge queue serves one merge entry at a time for each base. On
NeoTech/Camcraft the merger merges each PR into `main`. Each merge commit
starts one run of `post-merge.yml` (the batch gate on a self-hosted
runner). The process rules (`docs/process/merge.md`, **Merge batches are
small**, **Post-merge hold**, **Red main hold**) then control the next
merge:

- A batch has at most four PRs.
- A merge waits for a free post-merge runner, and for the run of the
  current head of `main` to be in the run list.
- A run that is not green stops all merges. A red run makes `main` red,
  and only the fix of it merges until a later run is green.

Measured on 2026-12-06 with `gh run list -R NeoTech/Camcraft --workflow
post-merge.yml` (times are `updatedAt - createdAt` of completed runs):

| Sample | Runs | Result | Median | p90 | Max |
| --- | --- | --- | --- | --- | --- |
| Last 50 (2026-12-05T17:01Z to 2026-12-06T13:36Z) | 49 completed, 1 running | 48 `success`, 1 `cancelled` | 22.0 min | 36.2 min | 50.8 min |
| Last 50, runs longer than 5 min (4 runs skip for docs-only commits) | 45 | | 23.5 min | 36.2 min | 50.8 min |
| Last 200 (2026-12-03T14:05Z to 2026-12-06T13:36Z), `success` over 5 min | 160 | | 23.4 min | 34.5 min | 65.4 min |
| Last 200, `failure` | 12 | | 28.3 min | 75.8 min | 79.5 min |
| Last 200, `cancelled` | 13 | | 21.9 min | 29.0 min | 64.8 min |

What the numbers say:

1. **One gate run for each merged PR.** In the 50-run window, 51 PRs
   merged. 48 runs came from `push` and 2 from `workflow_dispatch`. Thus the cost is about one run of
   about 23 minutes of runner time for each PR.
2. **A red main is frequent.** 12 of the last 200 runs failed (6 %), about
   four for each day. Each one stops every merge until a fix merges and a
   later run is green: at least one more gate (median 23 min, p90 35 min)
   plus the time to write and review the fix.
3. **A red run is slower.** The median failed run took 28 min, and the
   p90 took 76 min, because the failing step often runs to its timeout.
4. **Runner count is not known here.** The runner list needs a permission
   that this session does not have (HTTP 403). The post-merge hold lets
   runs go in parallel when runners are free, so the wall time between
   merges can be shorter than the gate time. The runner time is not.

A train tests a set of PRs together before any of them lands. It cuts the
runner time for each PR, and a red result stays off `main`.

Estimate (not measured; it assumes that each PR fails on its own with
6 % probability). For a train of four, all four are green with probability
0.94^4 = 0.78. A red train needs about two more runs to find the failing
PR (section 7). Thus the expected cost is about 1 + 0.22 x 2 = 1.44 runs
for four PRs, against four runs now: about 2.8 times less runner time. A
failing PR leaves the train and `main` stays green. The cost: a PR lands
only after its gate (about 23 min), not at once.

## 2. Facts about GitHub's merge queue

"Live" means that this session read it from the GitHub GraphQL API on
2026-12-06 (read-only schema introspection and one read of a repository).
"Docs" means the GitHub documentation. An independent review (PR #350,
comment 7458697114) read the source text of each docs page in the public
`github/docs` repository with `gh api`. It did not read the rendered pages
on docs.github.com. "Verified" means that the page states the fact. "Not
stated" means that the pages do not state it: treat it as a belief, and let
stage 2 or 3 prove it before code depends on it.

| Fact | Source | Status |
| --- | --- | --- |
| The queue has a merge method: `MERGE`, `SQUASH` or `REBASE`. | Live: enum `MergeQueueMergeMethod` | Verified |
| The queue settings are `checkResponseTimeout` (minutes before a missing check counts as a failure), `maximumEntriesToBuild`, `maximumEntriesToMerge`, `minimumEntriesToMerge`, `minimumEntriesToMergeWaitTime` and `mergingStrategy`. | Live: object `MergeQueueConfiguration` | Verified |
| `mergingStrategy` is `ALLGREEN` ("Entries only allowed to merge if they are passing") or `HEADGREEN` ("Failing Entires are allowed to merge if they are with a passing entry"). | Live: enum `MergeQueueMergingStrategy` | Verified |
| A queue entry has the states `QUEUED`, `AWAITING_CHECKS`, `MERGEABLE`, `UNMERGEABLE` and `LOCKED`, and the fields `baseCommit`, `headCommit`, `position`, `jump` and `solo`. | Live: `MergeQueueEntryState`, `MergeQueueEntry` | Verified |
| `enqueuePullRequest` takes `pullRequestId`, `jump` ("Add the pull request to the front of the queue") and `expectedHeadOid`. `dequeuePullRequest` removes a PR. | Live: `Mutation`, `EnqueuePullRequestInput` | Verified |
| NeoTech/Camcraft has no merge queue on `main` (`mergeQueue(branch: "main")` is `null`). The repository is public and is owned by a user account. It permits only merge commits. `main` is protected and has no required status check. | Live: GraphQL and REST reads | Verified |
| The merge queue is available for public repositories owned by an organization, and for private repositories of organizations on GitHub Enterprise Cloud. A repository owned by a user account cannot turn it on. | Docs: "Managing a merge queue", [page](https://docs.github.com/en/repositories/configuring-branches-and-merges-in-your-repository/configuring-pull-request-merges/managing-a-merge-queue). The text: "available in any public repository owned by an organization, or in private repositories owned by organizations using GitHub Enterprise Cloud". It names no user-account case. | Verified. **Decisive: option A is out for both repositories that use coor now.** |
| A ruleset or a branch protection rule turns the queue on ("Require merge queue"). A ruleset is on one repository, not on an organization. | Docs: the page above, and [Available rules for rulesets](https://docs.github.com/en/repositories/configuring-branches-and-merges-in-your-repository/managing-rulesets/available-rules-for-rulesets) | Verified |
| A workflow must have `on: merge_group` (type `checks_requested`, the only type) to report the required checks of a group. The event is separate from `pull_request` and `push`. | Docs: [Events that trigger workflows](https://docs.github.com/en/actions/reference/workflows-and-actions/events-that-trigger-workflows#merge_group) | Verified |
| The queue makes a temporary branch with the prefix `gh-readonly-queue/<base>` for each group. | Docs: "Managing a merge queue", section on third-party CI | Verified for the prefix. The suffix `pr-<N>-<sha>` is not stated. |
| A `push` workflow does not run for these branches unless its filter matches them. | Docs: the same section tells third-party CI to trigger on a push to the prefix | Not stated |
| A failed group removes its PR, and the queue builds the groups behind it again. A timeout and a branch protection failure also remove a PR. | Docs: "How merge queues work" (scenario "Failing CI") | Verified |
| A new push to a queued PR removes it from the queue. | Docs: [Merging a pull request with a merge queue](https://docs.github.com/en/pull-requests/collaborating-with-pull-requests/incorporating-changes-from-a-pull-request/merging-a-pull-request-with-a-merge-queue) | Not stated |
| A push to the base branch outside the queue makes the queue build its groups again. | Docs: the same page | Not stated |
| A `merge_group` run is on a branch of the base repository, also for a PR from a fork. | Docs: the same page | Not stated |
| The queue settings (`maximumEntriesToBuild` 1 to 100, merge limits, wait time, `ALLGREEN` or `HEADGREEN`, status check timeout) match the docs. | Docs: "Managing a merge queue" | Consistent |

What GitHub's queue does not have, and coor has (section 20 of
`docs/protocol.md`): a counted review on the exact head
(`require_clean_review`), the manual hold and the red-main hold,
dependency order (`after`), the admin `fix-hold` override, and one merge
lease for each base that agents see on the channel. GitHub's queue checks
the branch protection reviews, not the review rules of a project.

## 3. Options

### Option A: coor feeds GitHub's merge queue

The merger takes the next entry from coor, checks the merge loop
conditions at GitHub, and adds the PR to GitHub's queue
(`enqueuePullRequest` with `expectedHeadOid`, or `gh pr merge --merge
--auto`). GitHub builds the groups, runs the `merge_group` checks and
lands the PRs. coor only gates the entry.

- For: GitHub owns the candidate branches, the split on red and the
  landing. Less code in coor. The landed commit is the tested commit.
- Against: probably not available on a repository of a user account (both
  repositories that use coor now; verified in section 2). It needs a new trigger `merge_group` on
  the gate workflow, and a self-hosted runner with a protected label then
  runs on a new event (decision 304, D2, `label_events`). After the
  enqueue, coor cannot see or stop the PR, so a hold or a `HOLD` order
  does not stop a group that GitHub already builds. It needs required
  status checks on `main`, which Camcraft does not have now. The split
  strategy is GitHub's.

### Option B: coor builds the candidates

The broker forms a train from the head of the queue and keeps its state.
The merger agent builds the candidate branch with its own git credential,
starts the gate workflow on it, and lands the PRs through `gh pr merge`
after a green result. The gate workflow reports the result to the broker
with the `ci-reporter` token.

- For: works on each repository, also of a user account. No new GitHub
  event trigger: the gate uses `workflow_dispatch`, which Camcraft already
  permits on its self-hosted runners. Each coor rule stays in force at
  each step (hold, review, `fix-hold`, `after`). The broker still holds no
  GitHub credential (decision 96).
- Against: more coor code (train state, results, split). The landing is a
  set of new merge commits, not the tested commit: section 8 closes that
  gap with a tree check.

### Option C: hybrid

coor forms the train and gates the entry (as in B). The landing goes to
GitHub's queue where the repository has one, and to B elsewhere.

- For: the best of each on an organization repository.
- Against: two landing paths to test and to explain. It has no use before
  a coor repository moves to an organization.

## 4. Recommendation: option B, with the protocol open for C later

1. **It works where coor runs now.** Both repositories are owned by a user
   account. The docs state that a merge queue is for organization
   repositories (section 2, verified). Thus A cannot start on either
   repository.
2. **The rules stay in one place.** The hold, the red-main hold, the clean
   review, `fix-hold` and `after` act at train formation and again before
   the landing. With A, a PR leaves coor at the enqueue.
3. **No new trigger and no new secret.** The gate is a `workflow_dispatch`
   run, as `post-merge.yml` already permits with its input `ref`. The
   report uses the existing `ci-reporter` token.
4. **No GitHub credential in the Worker.** The merger already has its git
   and `gh` credential. Decision 96 stays true without an exception.

C stays possible: the train states of section 6 do not name the landing
method. A later issue can add a GitHub landing for an organization
repository when one uses coor.

## 5. The switch

- New queue rules (admin only, as each rule; a reason is required; audit
  line `queue_rules`):

| Rule | Values | Default | Meaning |
| --- | --- | --- | --- |
| `train` | `true`, `false` | absent (off) | Train mode for the merge kind of this channel. |
| `train_max` | 2 to 8 | 4 | The most PRs in one train. 4 is the Camcraft batch cap. |
| `train_split` | `bisect`, `prefixes` | `bisect` | How a train runs its gate (section 7). |
| `train_start_min` | 10 to 240 | 60 | The most time from `train_built` to `train_started`: the wait for a free runner. The broker clock decides. |
| `train_timeout_min` | 10 to 240 | 120 | The most time from `train_started` to a result: the time that the run needs. The broker clock decides. It must be at least `train_job_min` + 15. |
| `train_job_min` | 5 to 225 | 90 | The `timeout-minutes` of the gate job, as the admin states it. 90 is the Camcraft value. Neither the broker nor the CLI reads the workflow file. The broker refuses a rules change that makes `train_timeout_min` less than `train_job_min` + 15, with 409 `train_timeout_short`. The admin changes this value when the gate job timeout changes. |
| `train_solo_paths` | 1 to 20 path prefixes | `.github/` | "The gate scripts": the paths that make a member `solo` (section 10, rule 8). The admin adds the script paths of the gate, for example `scripts/ci/`. |

- **Off by default.** The rules are stored only when an admin sets them,
  as in #334. A channel that never sets `train` has the same stored state,
  the same answers and the same events as now. A test pins this.
- **`train: true` needs `require_clean_review: true`.** The broker refuses
  the rule change with 409 `train_needs_review` otherwise, and refuses
  `require_clean_review: false` while `train` is on. Why: in a train, the
  merger does not merge one reviewed PR by hand. The broker must refuse
  each member without a clean result of its exact head.
- **Off while a train runs.** The running train ends normally (it lands or
  splits). The broker forms no new train. The `list` answer shows the
  train until it ends. Why: a stop in the middle can leave a landed prefix
  without its result (section 9, case 6).
- `list` and `rules` show the train rules in force, also the defaults,
  while `train` is on.

## 6. States and protocol changes

### 6.1 The train

One live train at most for each base. It is stored in the queue state
(`workflow_state`, one JSON row; no migration).

| Field | Meaning |
| --- | --- |
| `id` | A broker serial. |
| `base` | The base branch. |
| `members` | The PR, head and entry id of each member, in queue order. |
| `base_head` | The train base: the commit of the base that the next candidate starts from. The first `train_built` of the train sets it (the merger sends `origin/<base>`). Each later `train_built` must send the stored value, else 409 `stale_base`. It advances with each PR that the train itself lands: each `train_land` carries the merge commit of that PR (`main_head`), and the broker stores it as `base_head`. A `train_land` with `base_moved: true` does not change `base_head` (section 8, step 5.6). A change of the base that is not a `train_land` of this train is "base moved" (section 9, case 3). |
| `candidates` | For each tested set: the PR list, the candidate commit, the train base, `open` or `closed`, `start_deadline`, `deadline`, the run and the result. |
| `state` | See below. |
| `lease_id`, `agent`, `expires_at` | The train lease: key `train:<base>`. |
| `start_deadline` (of a candidate) | Its `train_built` + `train_start_min`, broker clock. |
| `deadline` (of a candidate) | Its `train_started` + `train_timeout_min`, broker clock. Empty until `train_started`. |

Candidates and deadlines:

- Each `train_built` adds a new open candidate with its own
  `start_deadline` and an empty `deadline`. Thus the next candidate of a
  split, and the first candidate after a partial landing, start their
  times again. The times of an earlier candidate do not carry over.
- A candidate closes when it gets its result. It also closes, without a
  result, when a later `train_built` replaces it: with `bisect` each
  `train_built` closes each open candidate (one run at a time); with
  `prefixes` it closes each open candidate on an older train base. A
  `train_started` or `train_result` for a candidate that closed without a
  result gets 409 `stale_result`. For a candidate that closed with its
  result, the same report again changes nothing, and a different run or
  result gets 409 `stale_result` (section 9, case 11).
- When the state leaves `testing`, each other open candidate closes
  without a result, as with a later `train_built`. With `bisect` one
  candidate is open, so its result moves the state. With `prefixes` the
  state stays in `testing` until the results decide: each prefix is
  green, or the shortest red prefix and each shorter prefix have a
  result. A result that does not decide changes only its candidate. Thus
  no candidate is open outside `testing`.
- The alarm looks only at open candidates.

States:

```text
forming -> building -> testing -> green -> landing -> landed
              ^            |                  |  |
              |            v                  |  v
              |           red -> split        | stopped
              |                    |          |
              |                    +-> landing (tested prefix: partial landing)
              |                              |
              +------------------------------+ (members that are left)

split -> testing: train_built of the next candidate of the split
testing -> green or red: when the results decide (section 6.1); each other open candidate closes
landing -> stopped: train_stop after one or more members landed, or train_land with base_moved
void: from any live state (timeout, head moved, base moved, conflict, admin)
```

- `forming`: `next` in train mode picks the members and takes the lease.
- `building`: the merger builds the candidate branch. The first
  `train_built` of the train comes in this state.
- `testing`: the candidate is on GitHub. The gate waits for a runner, then
  runs (`train_started`, section 6.3). `train_started` is valid only in
  this state. The state leaves `testing` when the results decide (section
  6.1), and each other open candidate closes then.
- `green`: each member is in a green candidate. The merger may land.
- `landing`: the merger merges the members in order.
- `landed`: each member merged; the train ends.
- `red`: a candidate is red. `split` follows (section 7). When a tested
  prefix is green, the train goes to `landing` for that prefix (partial
  landing). After it, the train goes back to `building` with the members
  that are left, on the advanced train base (below).
- `stopped`: the landing stopped after some members merged (section 9).
- `void`: the train ends without a landing. Its members go back to
  `waiting` at their old place, except a member that caused the void and
  leaves the queue. A member with a base conflict stays in the queue while
  `refresh_order` is on (section 9, case 4).

A merge entry gets one new state, `train`, and the field `train` (the
train id). The invariants (`worker/src/queue_invariants.ts`) get these
rules, and a restore checks them with the same functions:

1. At most one live train for each base.
2. A train and a classic active merge entry of the same base exclude each
   other (the one merge slot of each base stays one slot).
3. Each member is a merge entry of the train base in the state `train`,
   and each entry in the state `train` is a member of a live train.
4. A train has 1 to `train_max` members, in queue order.
5. A `solo` entry is the only member of its train (section 10).
6. No member waits for a PR of `after` that is not an earlier member or
   out of the queue.

### 6.2 Formation

`next` (kind `merge`) in train mode, while no train of the base is live,
forms a train in one transaction. It walks the eligible entries of the
base in the order of today's `next` (priority, then FIFO, skip a blocked
entry) and adds an entry while:

- the train has fewer than `train_max` members;
- the entry has a clean review result of its head (`require_clean_review`);
- the entry is not `solo`, and the train has no `solo` member; a `solo`
  entry at the head of the order forms a train of one;
- the entry has no `after` PR in the queue that is not already a member.

While the rule `refresh_order` is on, an entry with the `conflict` flag
([decision 352](352-queue-refresh-order.md)) is not eligible. It does not
join a train. The formation skips it, as `next` does, and does not end
there. The entry keeps its place. It can join a train after a new head
replaces it in place, or after a `conflict` report clears the flag. An
open refresh order has an effect only through this flag. While
`refresh_order` is off, no entry is skipped for a flag.

The first entry that fails a rule ends the formation (the order is kept;
no later entry passes an earlier one). The answer is the train with its
lease. A retry by the holder returns the same train.

The holds apply as now: a manual hold or a red-main hold stops formation
with 409 `merge_hold`. A `fix-hold` entry passes the hold and forms a
train of one (section 10).

### 6.3 New operations

All on `POST /v1/channels/<owner>/<repo>/queue`, kind `merge`. Each one
refuses with 409 `train_off` while `train` is off and no train is live.

| Operation | Fields | Permission | Effect |
| --- | --- | --- | --- |
| `train_built` | `base`, `train`, `lease_id`, `base_head`, `candidate`, `prs` | train lease holder | Records one open candidate (the full PR set, or a prefix or half for a split) with its own `start_deadline` (section 6.1). Valid in `building` and `split`, and in `testing` for one more prefix with `prefixes`; the state goes to `testing`. The first `train_built` of the train stores `base_head` as the train base. A later one must send the stored train base, else 409 `stale_base`. |
| `train_started` | `base`, `train`, `candidate`, `run` | `ci-reporter` or admin | The first step of the gate run: the run has a runner now. Sets the `deadline` of the candidate on the broker clock. Valid only in `testing` and for an open candidate. The broker checks the candidate first: a closed candidate gets 409 `stale_result`. Then it checks the state: a state other than `testing` gets 409 `train_state`. The same report again changes nothing. |
| `train_result` | `base`, `train`, `candidate`, `run`, `result` | `ci-reporter` or admin | Records the result of one candidate. A result for an unknown candidate, a void train or an older run gets 409 `stale_result`. The same report again changes nothing. |
| `train_land` | `base`, `train`, `lease_id`, `pr`, `head`, `main_head`, optional `base_moved` | train lease holder | The member merged on GitHub. `main_head` is the merge commit of this PR. Before it sends `train_land`, the merger checks that the first parent of `main_head` is the train base (section 8, step 5.5). The broker removes the entry, as a merge `release` does, and sets `base_head` to `main_head`. With `base_moved: true` (the check failed), the broker removes the entry, keeps `base_head` unchanged, stores `main_head` in the event only (it does not use it), and sets the state to `stopped` with the reason `base moved` (section 9, cases 3 and 6). Only in `green` or `landing`, and only for the next member of the landing set (the full set, or the tested prefix), in order. |
| `train_done` | `base`, `train`, `lease_id`, `main_head`, `tree_match` | train lease holder | Ends the landing of a set after its last `train_land`. After the full set, the train ends (`landed`). After a tested prefix, the train goes to `building` with the members that are left. `main_head` is the `main_head` of the last `train_land`. `tree_match` is the result of the tree check of section 8. `false` writes the event `train_untested` and sets no hold by itself. |
| `train_stop` | `base`, `train`, `reason`; holder also `lease_id` | train lease holder, coordinator or admin | Voids the train. In `landing` after one or more `train_land`, the state is `stopped` instead (section 9, case 6). The reason names a case of section 9 (`head moved: #N`, `solo path: #N`, `base conflict: #N`, `merge commit unknown: #N`), or is the free text of a coordinator or admin. |

`check` gets a train form: the holder sends `train` and `lease_id`
immediately before each `gh pr merge`. It refuses with 409 `merge_hold`,
`review_required`, `train_state` (not `green` or `landing`) or
`not_holder`.

The `ci-reporter` role gets `train_started` and `train_result`, and nothing else new. The
broker does not read GitHub: it trusts the token, as for `main_result`.
The merger checks the run on GitHub before it lands, and before it removes
a member for a red result (section 8, step 4). This limits a forged result
from a leaked `ci-reporter` token: a forged green does not land a PR, and
a forged red does not remove a PR, because the merger reads the run. Without
that read, a forged red would remove a reviewed PR from the queue, which a
forged `main_result` cannot do (it only sets a visible hold). The token can
still send a forged `train_started` or a wrong result for a stale
candidate, so it can delay or void a train: both are visible events. The
threat model gets this entry in stage 2.

### 6.4 Events and audit

New events to `all`: `train_formed`, `train_testing`, `train_result`,
`train_split`, `train_landed`, `train_stopped`, `train_void` and
`train_untested`. A member that leaves a train for a red result or a
conflict also gets the directed event `train_removed` to the agent of its
entry, with the reason. A member with a base conflict while `refresh_order`
is on is the exception: it stays in the queue and gets the refresh order of
decision 352 (section 9, case 4). The body has the train id, the base, the member
PRs and heads, the candidate commit and the run; never a token.

New audit operations (activity table): `train_stop` (who, train, reason)
and `train_result` from an admin token. A `rules` change keeps
`queue_rules`.

### 6.5 Leases and times

- The train lease `train:<base>` has the 15-minute heartbeat of a queue
  lease. Its hard limit is `train_start_min` + `train_timeout_min` + 30
  minutes (landing time). The limit restarts at each `train_built` and at
  each `train_land`. A split has two or three gate runs in sequence: each
  restart covers one run and its landing, so case 9 does not move the train
  to a new holder in the middle of a split. The 10-minute hard limit of a
  classic merge lease does not apply.
- The holder can change: when the lease expires, the train stays and the
  next `next` of a different agent returns the same train with a new
  `lease_id`. The new holder reads the state and continues. No member
  is lost and none merges two times: `train_land` takes only the next
  member, and `gh pr merge --match-head-commit` refuses a merged PR.
- The alarm voids a train in `testing` when an open candidate passes its
  `start_deadline` with no `train_started`, or passes its `deadline` with
  no result (section 9, case 2). A closed candidate has no alarm. No
  candidate is open outside `testing` (section 6.1), so no candidate
  waits without an alarm.

## 7. The gate and the split

**`bisect` (default).** One gate run on the full candidate: base + A + B +
C + D, as merge commits in queue order. Green: land all. Red: the merger
builds the first half (base + A + B) and starts one run.

- Half green: A and B are good. Land A and B (they are a tested prefix:
  partial landing, section 8 step 5). The train base advances with each
  landing. Then test the new base + C (one run; it has the tree of the old
  base + A + B + C when the tree check of the prefix is equal). Green: C is
  good, and C lands at once (it is a tested prefix too), and D is the one
  left. Red: C is the failing PR. Remove only that PR. The good PRs after it
  form a new train at the head of the queue.
- Half red: test base + A. Green means B fails; red means A fails.

For four PRs, a red train needs two more runs in most cases. Each landed
set is a tested prefix, so `main` never gets an untested commit from a
train (except the case 6 of section 9).

A PR leaves the queue only when a candidate in which it is the last new
PR is red and the candidate before it is green. Thus one flaky run cannot
remove the wrong PR without a second red run that names it.

**`prefixes`.** The merger builds each prefix (base + A, base + A + B,
...) and starts one run for each, in parallel. The first red prefix after
a green prefix names the failing PR at once. The train stays in
`testing` until the results decide; then each longer prefix that is still
open closes without a result (section 6.1). It uses `train_max` runs for
each train, so it is only good for a repository with that many free
runners. It is an option, not the default.

## 8. Building and landing (the merger)

1. **Read.** `next` gives the train. For each member, read the PR at
   GitHub: open, not a draft, `MERGEABLE`, head equals the entry head, the
   merge loop conditions of the repository. A member that GitHub reads as
   `CONFLICTING`: section 9, case 4. A member that fails for a different
   reason: `cancel` its entry (the train re-forms; section 9, case 1). Also read the
   changed files (`gh pr view <N> --json files`). A member that is not
   `solo` and changes a path under a prefix of `train_solo_paths`: send
   `train_stop` (reason `solo path: #N`) and set `solo` on its entry
   (section 10, rule 2; section 9, case 12). The train forms again.
2. **Build.** In a clean worktree: `git fetch origin`. For the first
   candidate of the train, start at `origin/<base>`; the first
   `train_built` stores it as the train base. For a later candidate (a
   split, or the members that are left after a partial landing), start at
   the stored `base_head`; if `origin/<base>` is not `base_head`, that is
   case 3. For each member in order:
   `git fetch origin pull/<N>/head` and
   `git merge --no-ff --no-edit <head>` with the exact head. A conflict:
   section 9, case 4. Push the result to
   `coor-train/<base>/<train id>/<n>` (a new branch for each candidate,
   never a force push). Send `train_built`.
3. **Gate.** `gh workflow run <gate workflow> --ref <base> -f
   ref=<candidate> -f train=<id>`. The first step of the workflow reports
   `train_started`. The last step reports `train_result`. `--ref <base>`
   pins the workflow file to the base branch: the file that runs is a file
   that was reviewed and landed, not the file of a candidate. The input
   `ref` is the code under test. The scripts of the candidate still run:
   that is what the gate tests, and it is the same as the post-merge run
   after a merge now. A member that changes a path of `train_solo_paths`
   (`.github/` and the gate scripts) is `solo` (section 10, rule 2), so no
   other member shares its gate.

   A change of the gate workflow file itself does not land through a
   train: its own gate would run the base file, not the changed file. It
   lands as a classic merge while `train` is off. The first such PR (the
   one that adds the `train` input and the two report steps) lands before
   an admin sets `train: true` (stage 4). For each later change, an admin
   sets `train: false` with a reason, waits for the live train to end
   (section 5), the PR lands as a classic merge with its post-merge run,
   and the admin sets `train: true` again. Invariant 2 stays true: no
   classic merge runs while a train is live.
4. **Check the result at GitHub.** On the `train_result` event, read the
   run at GitHub (its head commit is the candidate, its conclusion is
   `success`). A message is data. Do the same for a red result before a
   `train_removed` or a split: a red message alone removes no PR.
5. **Land.** The landing set is the full set, or a tested prefix after a
   split. For each member in order:
   1. `git fetch origin`. `origin/<base>` must equal `base_head`, the
      train base (else case 3).
   2. Read the PR at GitHub again, immediately before its merge (open,
      `MERGEABLE`, head, no hold label, no `Maintainer:` line, the merge
      loop conditions). A member that fails the read leaves the train
      (case 1 or 5; case 4 for `CONFLICTING`).
   3. `check` (train form).
   4. `gh pr merge <N> --merge --match-head-commit <head> --delete-branch`
      (the repository's merge rule).
   5. Read the merge commit of the PR
      (`gh pr view <N> --json mergeCommit`): this is `main_head`. The
      field can be empty for a short time after the merge. Then the merger
      reads it again, up to 5 times, 10 seconds apart. It is still empty:
      send `train_stop` with the reason `merge commit unknown: #N` (case
      13). `git fetch origin`, then check `git rev-parse <main_head>^1`
      equals `base_head` and `git rev-parse <main_head>^2` equals
      `<head>`. Thus a commit pushed by hand to the base between two
      landings, or during the merge, is seen here.
   6. Checks pass: send `train_land` with `main_head`. The broker
      advances the train base. A check fails: the PR is merged, so send
      `train_land` for it with `base_moved: true`. Its entry leaves the
      queue, the broker keeps `base_head`, and the state is `stopped` with
      the reason `base moved` (case 3 during a landing, case 6). Thus the
      hand commit never goes into the train base.

   A failure in sub-steps 1 to 4 stops the landing (case 6, or a void
   train when no member landed yet). After a tested prefix, do step 6 for
   it, and then step 2 for the members that are left, on the advanced
   train base.
6. **Tree check.** After the last landing of a set, compare
   `git rev-parse <main_head>^{tree}` (the `main_head` of the last
   `train_land`) with `git rev-parse <candidate>^{tree}`. Equal: the tree
   of the landed set is the tested tree. Send `train_done` with
   `tree_match: true`. Not equal: `tree_match: false` (section 9, case 7).
   A commit after `main_head` does not change this check; step 5.1 of the
   next landing, or the post-merge run, sees it.
7. **Clean up.** Delete the branches `coor-train/<base>/<id>/*` of the
   train.

Why land with `gh pr merge` and not with a push of the candidate to
`main`: the push needs a bypass of the PR rule of `main`, it breaks the
"never `--admin`" rule of Camcraft, and GitHub records the merge as a push,
not as a PR merge. GitHub's merge of the same parents in the same order
gives the same tree in the normal case; step 6 proves it for each train.

## 9. Failure cases

| Case | Detection | Result |
| --- | --- | --- |
| 1. A member head moves while it is in a train | Step 1 or 5 reads a new head; `gh pr merge --match-head-commit` refuses. | Before the landing: `train_stop` (reason `head moved: #N`), the train is void, the member leaves the queue (its review is for the old head), the others go back to `waiting`. During the landing: case 6. |
| 2. The gate times out | The broker alarm at the `start_deadline` of an open candidate (no runner) or at its `deadline` (the run started and did not end). `train_timeout_min` is at least `train_job_min` + 15 (section 5), so a slow red run ends as a red result before the alarm. | The train is void. Its members go back to `waiting` at their old place. Event `train_void` (reason `gate timeout`). A late `train_result` gets 409 `stale_result`. Two timeouts in a row on one base set the manual hold with the reason `train gate timeout` (a runner fault is likely). |
| 3. The base moves by hand (outside the train) | Step 2 or step 5.1: `origin/<base>` is not `base_head`, the train base. Step 5.5: the first parent of the merge commit of a member is not `base_head`. The train base advances only with each `train_land` of this train without `base_moved`, and only to a merge commit whose first parent is the train base, so a landing of the train itself is not a move and a hand commit never goes into the train base. | Before a landing: no landing; the train is void with the reason `base moved`, and it forms again on the new base. During a landing: the merger sends `train_land` with `base_moved: true` (section 8, step 5.6); the broker keeps `base_head`, the members that merged stay merged, and the state is `stopped` (case 6). The commit outside the train is reported, as `coor queue merge audit` does now. |
| 4. A member does not merge into the candidate, or into the base | Step 2: git conflict. The merger aborts the merge and tries the head alone on `base_head`: a conflict there is a base conflict, and a clean merge is a conflict between members. Step 1 or 5.2: GitHub reads the PR as `CONFLICTING` (a base conflict). | The result depends on the kind of conflict and on `refresh_order` (table below). |
| 5. A hold starts (manual, red-main, `HOLD`, `FREEZE`) | `check` answers `merge_hold`; the merger reads the channel. | No landing. The gate can finish. At the end of the hold, the merger lands if the base did not move; else case 3. |
| 6. The landing stops after some members merged | `gh pr merge` refuses, step 5.5 finds a moved base, or the lease holder stops. | `train_stop`, or `train_land` with `base_moved: true`: state `stopped`. The landed members stay landed. With `bisect`, the landed part is not always a tested prefix: the post-merge run of `main` (kept as a backstop, section 11) covers it. The others go back to `waiting`. |
| 7. The tree on `main` differs from the tested tree | Step 6. | `train_done` with `tree_match: false`, event `train_untested`. The post-merge run of `main` decides. The merger opens an issue with both commits. |
| 8. A red result | `train_result` red. | Split (section 7). The failing PR leaves the queue with `train_removed` to its agent, and the merger comments on the PR with the run link. |
| 9. The holder stops | The train lease expires. | The train stays. The next `next` returns it with a new lease (section 6.5). |
| 10. The broker is down | No answer. | No train work. The repository's fallback rules apply (classic merges, its own hold rules). |
| 11. A duplicated or late result | Same candidate and run again, or an older run. | Same result: no change, no event. Older run, unknown candidate, or a candidate that closed without a result (section 6.1): 409 `stale_result`. This applies to `train_started` too. |
| 12. A member changes a gate script path | Step 1: a member that is not `solo` changes a path under a prefix of `train_solo_paths`. | `train_stop` (reason `solo path: #N`): the train is void. The merger sets `solo` on the entry (section 10, rule 2). The members go back to `waiting`, and the `solo` entry forms a train of one when it is at the head of the order. |
| 13. The merge commit is not known | Step 5.5: `mergeCommit` stays empty after the retries. | `train_stop` (reason `merge commit unknown: #N`). After an earlier `train_land`: state `stopped` (case 6). Before it: the train is void. The PR is merged on GitHub, so the next step 1 reads it as not open and cancels its entry (case 1). The post-merge run of `main` covers the landed commit. |

Case 4 by kind and setting. In each row the merger sets the repository's
conflict label.

| Conflict | `refresh_order` | Result |
| --- | --- | --- |
| Base | on | No cancel. The merger sends `train_stop` (reason `base conflict: #N`): the train is void, or `stopped` after a `train_land` (case 6). The members that did not land go back to `waiting` at their old place. Then the merger sends `conflict` for the PR, head and base (the broker takes it only for a `waiting` entry). The entry has the `conflict` flag, is skipped and keeps its place (section 6.2). The refresh order goes out as decision 352 says. If a different `next` takes the entry into a train before the report, the report gets 409 `queue_held`, and that holder finds the same conflict. |
| Base | off | The member leaves the train (`train_removed`, reason `conflicts in candidate`); its entry is cancelled. The train is built again without it. |
| Between members | on or off | The same as base with the rule off. No `conflict` report: the PR merges into the base, so the flag would be false. The cancel stays because the PR cannot land after the earlier member of this train. The cost: its owner enqueues it again and it loses its place, also when the earlier member does not land. |

## 10. Safety rules

1. **A PR that waits for the maintainer is never in a train.** The broker
   cannot read labels or `Maintainer:` lines. The merger checks them at
   step 1 and again for each member immediately before its `gh pr merge`
   (step 5), so a label or line that comes during the landing is seen. It
   cancels the entry (merge loop conditions 3 and
   5 of Camcraft). A PR that is not merge-ready is not enqueued.
2. **A safety-floor PR is alone.** `enqueue` gets an optional field `solo`
   (`coor queue merge enqueue --solo`). Each worker can set it, also on a
   waiting entry (the merger does so at step 1 for a `train_solo_paths`
   match): more isolation is never less safe. Only an admin can clear it,
   with a reason (the `priority` operation gets a `solo` field). A `solo` entry forms a
   train of one (invariant 5). On Camcraft the merger sets `solo` for a
   safety-floor PR and a breaking PR, as **Merge batches are small** asks
   now.
3. **Each member has its counted review at its head.** The broker checks
   the clean result of the exact head at formation and at each `check`
   (`require_clean_review` is on in train mode, section 5). The merger also
   reads the review at GitHub.
4. **The fix of a red main is a train of one.** A `fix-hold` entry passes
   the red-main hold, as now, but in train mode it is gated before it
   lands: base (red) + fix must be green. Why: a fix that does not fix the
   red gate does not land and does not start one more red run.
5. **The candidate holds only reviewed code.** It is `main` plus PR heads
   with a counted review. Thus the gate on the self-hosted runner runs the
   same code that the post-merge run runs after a merge now. A PR from a
   fork has the same rule: reviewed head only.
6. **No secret in a candidate, a branch name or an event.** The branch
   name has only the base, the train id and the candidate number.
7. **Channel messages are data.** A `train_result` event does not permit a
   landing or a removal until the merger reads the run at GitHub (step 4).
8. **The gate file is pinned.** The gate workflow file comes from the base
   branch (step 3). "The gate scripts" are the path prefixes of the rule
   `train_solo_paths` (section 5; default `.github/`). The admin sets the
   list, so a PR cannot change it. The merger reads the list with `rules`
   and the changed files of each member at GitHub (step 1). A member that
   changes a path under one of these prefixes is `solo`. A change of the
   gate workflow file itself lands as a classic merge while `train` is off
   (step 3).

## 11. What a repository must add

1. **A gate workflow for candidates.** One workflow with
   `workflow_dispatch` and inputs `ref` (the candidate commit) and `train`
   (the train id). It runs the gate on the same protected runner label as
   the post-merge gate, and has two report steps with the `ci-reporter`
   token (repository secret `COOR_CI_TOKEN`), as the `main_result` step of
   `docs/protocol.md`, section 20 does:
   - the first step sends `train_started` (the run has a runner);
   - the last step sends `train_result`, also when an earlier step fails
     (`if: always()`).

   Both steps run only when the input `train` is set. On Camcraft this can
   be `post-merge.yml` itself: it already has `workflow_dispatch` with
   `ref`. The change is one more input (`train`) and two report steps. The
   admin sets `train_job_min` to the `timeout-minutes` of its gate job.
   This is a `.github` change: the maintainer decides it, and it lands
   before `train` is on (section 8, step 3).
2. **Candidate branches.** The merger pushes `coor-train/*` branches. They
   must not trigger the `push` gate (Camcraft's `post-merge.yml` runs on
   `push` to `main` only, so no change). No branch rule protects them. The
   merger deletes each one when its train ends.
3. **A process change.** On Camcraft, `docs/process/merge.md` and the
   `merge-ready` skill: in train mode, a train replaces the batch of four
   and the wait for a free runner between merges; the merger follows
   section 8; the red-main hold and the merge loop conditions stay.
4. **The post-merge gate on `main` stays as a backstop.** It covers cases
   6 and 7. To save runner time, the repository can skip a `push` whose
   tree equals the tree of a candidate with a green `train_result` (the
   skip script reads it from the broker or from the train run). This is a
   repository choice (Q5).
5. **The token.** No new token kind. The merger keeps its own GitHub
   credential with contents write (push of `coor-train/*`), pull requests
   write (merge) and actions write (dispatch).

## 12. Who holds which token

| Holder | Credential | Used for |
| --- | --- | --- |
| Broker (Worker) | None for GitHub (decision 96) | Train state, rules, events, alarm. |
| Merger agent | Its coor token (`worker` or higher) and its own GitHub credential | `next`, `rules`, `train_built`, `check`, `train_land` (with `main_head`, and `base_moved` when the parent check fails), `train_done`, `train_stop`, `solo` set, `conflict`; git push of `coor-train/*`; `gh workflow run`; `gh pr view` (files, merge commit); `gh pr merge`. |
| Gate workflow | `COOR_CI_TOKEN` (`ci-reporter`), a repository secret; the `GITHUB_TOKEN` of the run, read-only | `train_started` and `train_result` only. |
| Admin | Admin token or the admin secret | The train rules, `solo` clear, `train_stop`, `train_result` correction. |
| Coordinator | `coordinator` token or the `coordinator:main` lease | `train_stop` and the manual hold. |

## 13. Stages

Each stage is one draft PR with its tests. No source file passes 400
lines (`workflow_desk.ts` has 399 lines now, so the train code goes into
new modules: `train_state.ts`, `train_desk.ts`, `train_split.ts`).

1. **Design** (this record). The review checked the "Docs" rows of section
   2 and section 2 shows the result. Stage 2 or 3 proves a row that the
   docs do not state, if code depends on it (option B depends on none).
2. **coor code behind the switch.** Worker: rules (also `train_job_min`
   and `train_solo_paths`), state, invariants, formation, the six
   operations (`train_built`, `train_started`, `train_result`,
   `train_land`, `train_done`, `train_stop`), the alarm, events, snapshot
   and restore, and the forged-result entry of the threat model (section
   6.3). CLI: `coor queue merge train` with `show`, `built`, `started`,
   `result`, `land`, `done` and `stop`, and `--solo` on `enqueue`. `land`
   reads the merge commit with retries and does the parent check of
   section 8, step 5.5, with local git before it sends `train_land`.
   Tests (Miniflare and Rust):
   - the green path of a train of three;
   - the split on red with `bisect` (each position of the failing PR) and
     with `prefixes`;
   - the partial landing path: a red train of four, A and B land as a
     tested prefix, the train base advances, C is tested on the new base
     and lands, D is left;
   - the first `train_built` stores the train base; a later one with a
     different `base_head` gets 409 `stale_base`;
   - the alarm: no `train_started` before `start_deadline` voids the
     train; `train_started` and no result before `deadline` voids it; the
     next candidate of a split starts its times again; a closed candidate
     has no alarm;
   - `train_started` for a closed candidate gets 409 `stale_result` (the
     candidate check comes first); for an open candidate outside `testing`
     it gets 409 `train_state`;
   - `prefixes`: a result that decides moves the state out of `testing`
     and closes each other open candidate; a later `train_started` or
     `train_result` for one of them gets 409 `stale_result`; a result that
     does not decide keeps the state in `testing`;
   - a rules change with `train_timeout_min` < `train_job_min` + 15 gets
     409 `train_timeout_short`;
   - the bounds of `train_job_min`: 4 and 226 get a 400 error; 5 and 225
     are stored; 225 with `train_timeout_min` 240 is accepted;
   - `train_solo_paths`: a member that changes a path under a prefix makes
     `train_stop` with the reason `solo path: #N` void the train; a worker
     sets `solo` on the waiting entry; the next `next` forms a train of
     one with that entry; a worker cannot clear `solo`;
   - base moved: a hand commit between two landings (a Rust test with a
     temporary git repository) makes `land` send `train_land` with
     `base_moved: true`; the broker keeps `base_head` and the state is
     `stopped` (a Miniflare test);
   - merge commit unknown: an empty `mergeCommit` after the retries makes
     `land` send `train_stop` with the reason `merge commit unknown: #N`;
   - the mode off changes nothing (same state, answers and events as
     before, a recorded fixture);
   - case 4 with `refresh_order` on and off: a base conflict with the rule
     on keeps the entry and its place; a flagged entry does not join a train
     and does not end the formation; a new head clears the flag;
   - each case of section 9;
   - a property test of random formation, built, started, result, land,
     stop and expiry sequences against the invariants of 6.1.
3. **Demo on a test repository.** A throwaway public repository (not
   Camcraft), a gate workflow with `workflow_dispatch` on a GitHub-hosted
   runner (no billed minutes for a public repository), three PRs, one train,
   one gate run, three landings, `tree_match: true`. Then one red PR, to
   show the split. The test is `integration`-tagged and runs on request.
4. **Offer to Camcraft.** One issue on NeoTech/Camcraft with the workflow
   diff, the process diff and the demo result, as an `ASK:` to the
   maintainer. Camcraft uses train mode only after his word.

## 14. Questions for the maintainer

1. **Q1. Option A, B or C?** Recommended: **B** now, C later only when a
   coor repository moves to an organization. Why: A is not
   available for a repository of a user account (verified in section 2), it adds the
   `merge_group` trigger on a protected runner, and coor loses control of
   a PR after the enqueue.
2. **Q2. Landing method.** Recommended: `gh pr merge` for each member plus
   the tree check. Dropped: a push of the candidate to `main` (a bypass of
   the PR rule and of "never `--admin`").
3. **Q3. Split default.** Recommended: `bisect`, with `prefixes` as an
   admin option. Why: it needs one runner for each train; the runner count
   of Camcraft is small.
4. **Q4. `train_max` default.** Recommended: 4 (range 2 to 8). Why: it is
   the Camcraft batch cap, and the estimate of section 1 drops fast for
   larger trains (0.94^8 = 0.61).
5. **Q5. The post-merge gate on `main` in train mode.** Recommended: keep
   it as a backstop, and skip a push whose tree equals a green candidate
   tree. Why: it covers cases 6 and 7 at no cost in the normal case.
6. **Q6. The fix of a red main.** Recommended: a gated train of one.
   Dropped: a direct merge as now. Why: it costs one gate run, and a fix
   that does not fix does not land.
7. **Q7. Gate trigger.** Recommended: `workflow_dispatch` on the existing
   post-merge workflow. Dropped: `push` on `coor-train/**` (a new push
   trigger on a protected runner) and `merge_group` (option A).
8. **Q8. Name.** Recommended: "train" (`train` rule, `train:<base>` lease).
   The final tool name stays with #1.

## 15. Dropped

- **The broker builds the candidate through a GitHub App.** It needs a
  GitHub credential in the Worker; decision 96 removed it.
- **A train without `require_clean_review`.** The broker could then form a
  train from entries that have no counted review.
- **A train that skips a blocked entry.** A later PR would pass an earlier
  one in the order, and the dependency rule of #186 would need a second
  meaning. A flagged entry (section 6.2) is not eligible, so the skip of
  decision 352 stays.
- **An admin cancel of a running train member.** `train_stop` voids the
  whole train, so no member is half in a train.
- **Remove a PR on its first red run.** One flaky run would remove a good
  PR. The split needs a red candidate where the PR is the last new one.

## 16. Stage 2 as built

The agent `coor349-mk` built stage 2. The code differs from the design
above in these points. Each one keeps the safety rules of section 10.

1. **`train_confirm` and the state `red`.** Section 6.3 and section 8,
   step 4 say that a red message alone removes no PR, but no operation
   carried the read of the merger to the broker. A result that removes a
   PR or splits the train now moves the train to the live state `red`.
   The holder reads the run at GitHub and sends `train_confirm` (`base`,
   `train`, `lease_id`, `candidate`, `run`). Only then does the broker
   remove the PR or split. A removal also rests on the green prefix below
   the red candidate, so the holder confirms that run too (review of PR
   371: else a forged green would name the next PR as failing). A green
   result and a partial landing need no confirm: the merger reads the run
   before each land.
2. **The `solo` operation.** A worker sets `solo` with the operation
   `solo` (`solo: true`), on a waiting entry. An admin clears it with
   `solo: false` and a reason (audit line `queue_solo`). The design put
   the clear on `priority`. `enqueue --solo` is as designed.
3. **The broker reads the holder reasons of `train_stop`.** The merger
   cannot cancel the entry of a different agent (`cancel` takes only an
   own entry). So a holder reason `head moved: #N`,
   `conflicts in candidate: #N`, `not mergeable: #N` or
   `merge commit unknown: #N` removes the entry of member N, and
   `solo path: #N` sets `solo` on it. `base conflict: #N` keeps the entry
   (section 9, case 4). A coordinator or admin reason is free text.
4. **A conflict between members voids the train.** Case 4 with the rule
   off: the holder stops the train with `conflicts in candidate: #N`. The
   member leaves the queue, the train is void, and the next `next` forms a
   train without it. The design rebuilt the same train; the result is the
   same.
5. **The first member.** Formation takes as its first member the entry
   that a classic `next` serves (it passes a blocked or unreviewed entry,
   as `next` does now). After the first member, the first entry that fails
   a rule ends the formation. A flagged entry (`refresh_order`) is skipped
   at each place. A `fix-hold` entry always forms a train of one.
6. **The failing PR.** When the results name a failing PR, it leaves the
   queue (`train_removed`), the members after it go back to `waiting`
   (they form the next train), and the tested prefix before it lands. With
   no prefix, the train ends as `void` with the reason `red: #N`.
7. **Candidates.** The candidate commit names a candidate. Each candidate
   must be a prefix of the members that are left (else 400). With
   `prefixes` the broker decides on the prefixes that the merger built.
8. **More events.** `train_taken` (a new holder after the train lease
   expired), `train_testing` also on `train_started`, and
   `queue_released` for each landed member.
9. **Invariant 6 is a formation rule.** A dependency that is enqueued
   after formation, or a `fix-hold` entry that passes a dependency that
   the hold stops (#186), does not make the stored state invalid. The
   restore check does not test it. An admin `priority` on a member gets
   409 `train_state`, so invariant 5 stays true.
10. **The CLI tree check.** `coor queue merge train done` takes
   `--candidate` and computes `tree_match` with local git.

Not built in stage 2: stage 3 (the demo on a throwaway repository: a train
of three PRs that lands on one gate run) and stage 4 (the offer to
NeoTech/Camcraft).

## 17. Stage 3 as built

The agent `finwork349-1` built stage 3. How to run it:
`docs/merge-train-demo.md`.

- **The merger driver.** `worker/scripts/train_demo/` follows section 8
  with the real `coor` CLI, git and the GitHub CLI: `next`, build of each
  candidate on the train base (`coor-train/<base>/<id>/<n>`), one gate run
  for each candidate, the read of each run at GitHub before `confirm` and
  before the landing (step 4), `check`, `gh pr merge --match-head-commit`,
  `train land`, `train done` and the delete of the candidate branches.
- **The gate workflow.** `demo/merge-train/gate.yml` is the workflow of
  section 11, item 1 (`workflow_dispatch` with `ref` and `train`, the two
  report steps). Its gate is `demo/merge-train/gate.sh`: red when a file
  under `src/` has the line `RED`. It is a file for the demo repository,
  not a workflow of this repository.
- **Scenario.** Phase 1: three PRs, one train, one gate run, three
  landings, `tree_match: true`. Phase 2: three PRs with the red PR in the
  middle. With `bisect` the runs are: the full set (red), the first two
  (red), the first one (green). The broker names the red PR, it leaves the
  queue, the first PR lands, and the last PR forms a new train of one.

Decisions taken in stage 3 (Autonomous Work Law):

1. **The broker of the demo is local.** The demo starts the Worker in
   Miniflare on the host of the merger, with the local test identities.
   Why: AGENTS.md permits no test against a real Cloudflare account unless
   the issue says so, and #349 does not. Dropped: a deployed broker.
2. **The merger relays the gate result.** A GitHub-hosted runner cannot
   reach a local broker. So the report steps of `gate.yml` run only when
   the repository has the variable `COOR_URL` and the secret
   `COOR_CI_TOKEN`. Without them, the driver reads the run at GitHub and
   sends `train_started` and `train_result` with a `ci-reporter` identity.
   The read at GitHub happens in both cases, so the relay adds no trust.
   With a reachable broker, the steps report the same run first. Then the
   relay gets 409 `stale_result` or `train_state` (the candidate is
   closed), and the merger reads the train again with `train show`.
3. **`run` is the run id** (`github.run_id`, `databaseId` in
   `gh run list`). Why: `gh run view` takes it, and it is unique in the
   repository. The merger finds the run of a candidate by its run name
   `train <id> candidate <commit>`.
4. **The next candidate of a split** is the middle of the open range:
   the longest green prefix `g` and the shortest red prefix `r` of the
   train base give `g + ceil((r - g) / 2)` members.
5. **A guard on the repository.** The demo pushes only to a repository
   whose name starts with `coor-train-demo` or `coor-bisect-demo` (the
   repository of #367, section 18), so it cannot push to NeoTech/Camcraft
   or to this repository by mistake.
6. **Commits of the demo** have the generic author `coor train demo`
   (AGENTS.md, Privacy).
7. **The read of a run** (section 8, step 4) checks the run name, the
   workflow name `coor train gate`, the event `workflow_dispatch` and the
   base branch. The run name alone is an input that each caller of the
   dispatch sets.
8. **Step 1 of section 8, in part.** Before each build and each merge
   the merger reads each member: open, same head, not a draft, not
   `CONFLICTING`, and no changed path under `train_solo_paths` (default
   `.github/`) when the train has more than one member. GitHub can show
   `mergeable: UNKNOWN` just after a merge; that is not a conflict.
   The merge conditions of a repository (labels, hold lines) are not
   part of the demo. A repository that uses trains adds them.
9. **A failed merge.** `gh pr merge` is tried three times (GitHub can
   refuse a merge just after the merge before it). Then the merger sends
   `train_stop` with `not mergeable: #N`; it does not wait for the lease
   to expire. The candidate branches are deleted also after an error.
10. **A GitHub rate limit is not a fault of a PR.** The limit belongs to
   the GitHub account, which other work can use at the same time.
   `gh pr merge` uses the GraphQL API and stays the first try. After each
   failed try the merger reads the PR with the REST API, which has a limit
   of its own: the call can have merged the PR. When a rate limit refused
   only `gh pr merge`, the merger sends the same merge to the REST API: a
   merge commit, with `sha` as the guard of the head. The report names
   these PRs in `rest_merges`. When the REST merge or a different read
   (`gh pr view`, `gh run view`) meets a limit, the merger sends
   `train_stop` with the reason `GitHub rate limit`. The reason names no
   member, so each member goes back to the queue. Then the run ends with
   an error: a new train would meet the same limit. The merger sends no
   such stop while a PR can be merged and the broker does not know it:
   the train stays live until its lease expires. The stop of `train land`
   with `merge commit unknown: #N` (section 9, case 13) does not change.
   Dropped: a wait for the reset. The limit refused the merges for more
   than one hour (section 18).
11. **The command checks its report** (`worker/scripts/train_demo/check.mjs`).
   Before, the command ended with exit 0 also when no PR landed.

Tests: `worker/test/train_demo.test.mjs` runs the full scenario offline
(the real CLI and Worker, a local bare git repository as origin and a
stand-in for the GitHub CLI, `worker/test/support/fake_gh.mjs`, that runs
`gate.sh`). `worker/test/train_demo_unit.test.mjs` pins the split size,
the tested candidate and the read of a run. `worker/test/train_demo_live.test.mjs`
is the `integration` test on a real throwaway repository; it runs only
with `COOR_TRAIN_DEMO_REPO` set.

## 18. The run on GitHub

The [comment of 2026-12-12 on #349](https://github.com/NeoTech/agent-swarm/issues/349#issuecomment-7644566743)
permits the live run on `mkinney/coor-bisect-demo`, the throwaway public
repository of #367. The PR numbers below are numbers of that repository.
The run was on 2026-12-12, from 06:52 to 06:55 UTC. Each check of the
report passed.

| Train | Members | Gate runs | Landed | `tree_match` |
| --- | --- | --- | --- | --- |
| 1 | 34, 35, 36 | [48943925334](https://github.com/mkinney/coor-bisect-demo/actions/runs/48943925334) green | 34, 35, 36 | true |
| 2 | 37, 38 (red), 39 | 37 + 38 + 39 [48943995840](https://github.com/mkinney/coor-bisect-demo/actions/runs/48943995840) red; 37 + 38 [48944022254](https://github.com/mkinney/coor-bisect-demo/actions/runs/48944022254) red; 37 [48944048204](https://github.com/mkinney/coor-bisect-demo/actions/runs/48944048204) green | 37 | true |
| 3 | 39 | [48944086915](https://github.com/mkinney/coor-bisect-demo/actions/runs/48944086915) green | 39 | true |

Read at GitHub after the run, without the report: the candidate
`8e598f7` of train 1 and the merge commit `92cd472` of PR 36 have the same
tree, `1ff0cff`. PR 38 is closed and not merged.

What the runs also showed:

- **The rate limit.** Five runs from 05:36 to 06:44 UTC landed no PR.
  GitHub refused each `gh pr merge` with the GraphQL rate limit of the
  account, while the reads still worked and `gh api rate_limit` showed
  calls that were left. The first of these runs reported good PRs as
  `not mergeable` and ended with exit 0. Decisions 10 and 11 of section 17
  come from it. With them, a run at 06:45 UTC passed (PRs 28 to 33), and
  then the run above (code of commit `d87e831`). After it, the merger got
  one more read of the PR after a third failed try; no live run used that
  path. The limit was still there:
  each of the five landings used the REST merge (`rest_merges`). So the
  landing with `gh pr merge` itself is shown only offline.
- **The post-merge gate.** The repository also has the post-merge workflow
  of #367, which runs on each push to `main`. It ran five times, one time
  for each landing. The train does not remove these runs. That is the
  skip of section 14, Q5, which the repository must add to its own
  workflow.
- **Not shown:** the report steps of `gate.yml` with a broker that GitHub
  can reach. The demo broker is local (section 17, decision 2).
