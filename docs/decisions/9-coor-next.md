# 9: the deterministic dispatcher `coor next`

Issue: #9. Research: NeoTech/agent-swarm#11, comment "Research 7/7". The
protocol is in `docs/protocol.md`, section 13. The Pick order is that of
NeoTech/Camcraft `AGENTS.md`, "Issue Law".

Issue #9 depends on #7 (leases) and #8 (GitHub mirror). The branch is made
on the branch of #7 (PR #21). Issue #8 is not done, and this work does not
need it (9.1). The agent took each choice below alone, except 9.3. The
maintainer can overrule each entry.

## 9.1 The issue list comes from the CLI; the broker has no GitHub token

- **Status**: proposed.
- **Chosen**: the CLI reads the open issues. It runs `gh issue list` as a
  child process, or it reads the same JSON from `--issues <file>`. It makes
  the Pick and sends the broker an ordered list of issue numbers with lane
  names. The broker makes no GitHub call and holds no GitHub secret.
- **Why**: the Prime Directive ("No secret in the log") and #19, items 2 and
  6: a broker with a GitHub token is one more place that can leak it. The
  GitHub App and its secrets (#8) wait for the maintainer. With this choice
  `coor next` works before #8.
- **Note**: Research 7/7 says "the issues from the webhook cache". When #8
  gives a mirror, the mirror can give the list: `COOR_GH` names the program
  that prints it, and `--issues` reads a file. The broker route does not
  change.
- **Dropped**: a GitHub token as a Worker secret (needs #8 and a maintainer
  decision); a list that an agent writes by hand.

## 9.2 The broker picks and takes in one step

- **Status**: proposed.
- **Chosen**: a new route `POST .../next`. In one `transactionSync` the
  broker deletes the expired leases, reads the live leases, skips each
  candidate that has a lease or a full lane, and inserts the lease of the
  first free candidate with its `take` message. The lease key is the primary
  key of the table (7.1), so a second row for one issue is not possible.
- **Why**: the Prime Directive ("No double lease") and issue #9. A loop of
  `POST .../leases` calls in the CLI also gives one holder for each issue.
  But it cannot hold a lane limit: two agents can each see one free slot and
  each take an issue. The limit needs the count and the insert in one step.
- **Chosen**: the broker trusts the order of the candidates. A wrong order
  from one client changes only which free issue that client gets. It cannot
  take an issue that has a lease, and it cannot pass a lane limit that the
  request names.
- **Limit**: the limit of a lane is the number in the request. It holds
  only among the clients that use the same rules file. A client with a
  different `--rules` file, or with no limit for a lane, is not held by the
  limit of the other clients (9.3).
- **Chosen**: a lease that the dispatcher gave has the new field `lane`. The
  lease table gets the columns `lane` and `pick` (the retry key). There is
  no migration: no broker is deployed (the same note as 7.8).
- **Dropped**: a loop of takes in the CLI; an LLM in the broker (Research
  7/7); a lock on the whole channel during the GitHub call.

## 9.3 The lane limits

- **Status**: proposed - waits for the maintainer. The rule "Two lanes, two
  issues each" was written for one agent team. A channel can have more than
  one team.
- **Question for the maintainer**: is the limit of two issues for each lane
  a limit of the channel (all agents of the repository), or of each team?
- **Recommended**: the channel. The code stays on this option until the
  maintainer answers. The numbers are in `schema/pick-order.toml`: a team
  that needs a different number changes the file or uses `--rules`.
- **Chosen**: a slot of a lane is in use for (1) each live lease with that
  lane, counted by the broker in the transaction, and (2) each open issue of
  that lane that the CLI finds in use with no lane lease: the `claimed`
  label, a live claim comment, or a `work` lease with no lane. The CLI sends
  count 2 as `used`. An issue with `in-review` holds no slot ("from the
  claim until its PR is open").
- **Why**: the leases alone do not show the claims that agents make on
  GitHub without `coor`. With `used`, `coor next` gives the same answer as a
  hand Pick during the time when only some agents use the broker.
- **Limit**: count 1 is exact. Count 2 comes from a GitHub read that is
  some seconds old. Two agents can read GitHub before a hand claim shows.
  This is the same gap as with a hand Pick today.
- **Limit**: the lane count can be one too low in a short race. The CLI
  leaves an issue out of `used` when its lease has a lane in the lease list
  that the CLI read: the broker counts that lease. If the lease is released
  or expires before the broker step, and the `claimed` label stays on
  GitHub, neither side counts the slot. The lane can then hold one issue
  more than its limit. The time between the two steps is short, and the
  GitHub claim stays the record.
- **Limit**: a lease keeps its slot until its release or expiry. An agent
  releases the lease when its PR is open, or the slot stays in use.
- **Dropped**: a limit for each agent id (each agent holds one issue, so the
  limit would do nothing); a team name in the token (waits for #6).

## 9.4 The Pick order is data in one file

- **Status**: proposed.
- **Chosen**: `schema/pick-order.toml` holds the skip labels, the priority
  labels, the lanes with their label rules, limits and order keys, and the
  claim comment rules. The binary holds a copy (`include_str!`).
  `coor next --rules <file>` reads a different file. A test changes the
  file text and gets a different Pick with no code change.
- **Why**: issue #9 ("The Pick order is data in one file, so that a process
  change edits one place").
- **Chosen**: these readings of `AGENTS.md`, each one line in the file:
  - Bug lane: priority, then "a bug that a user reported" (the `bug` label
    and no `source:agent`), then the oldest.
  - Enhancement lane: no `source:agent` first, "then the lower number", then
    the oldest. "The lower number" is read as the priority number.
  - With no `--lane`, the lanes are merged by priority ("the lowest
    priority number first"). Each step takes the first issue of the lane
    whose first issue has the lower priority number. At the same number,
    the lane that is first in `lane_order` (the bug lane) gives its issue.
    Thus a P4 enhancement comes before a P7 bug when the two lanes have a
    free slot. The broker skips a candidate whose lane is full, so a caller
    gets the best issue of the lanes that have a free slot.
  - The order inside a lane does not change in the merged list. In the
    enhancement lane an issue that a user filed stays before an issue that
    an agent filed, also when the second one has the lower number.
  - Changed after the review of PR #38: before, each bug-lane candidate came
    before each enhancement candidate, and a P7 bug came before a P4
    enhancement.
  - The issue number decides a tie, so that the order is total.
- **Dropped**: the order in Rust code; a rule language with conditions (the
  four order keys cover the text of `AGENTS.md`).

## 9.5 An issue that is not triaged is not given

- **Status**: proposed.
- **Chosen**: an issue with no priority label is not a candidate. The CLI
  writes one note with the count on stderr. An issue with two priority
  labels is read by the lower number, with a note.
- **Why**: `AGENTS.md`: "An issue without a priority is not triaged. It is
  not the lowest." The first agent that reads it sets the labels. A
  deterministic tool cannot select a priority. `coor next` also does not
  split issues and does not know a subscription budget (issue #9).
- **Dropped**: to read a missing priority as the lowest; to set labels from
  the CLI (the dispatcher writes nothing to GitHub: #19, item 6).

## 9.6 Claim comments

- **Status**: proposed.
- **Chosen**: the three signs of `AGENTS.md`, "A claim must be live". A
  claim comment of a person who cannot set labels holds the issue while one
  of these is true, and until the claim ends:
  1. the claimant commented on the issue in the last 48 hours;
  2. the claimant has an open pull request for the issue;
  3. the branch of the claimant for the issue has a commit in the last 48
     hours.
- **Chosen**: sign 1 comes from the issue list. The CLI reads signs 2 and 3
  only for an issue whose claim has no comment in the last 48 hours (an old
  claim) and that has no skip label. Most runs have no such issue and make
  no more calls.
  - Sign 2: one call `gh pr list --repo <channel> --state open --limit 1000
    --json author,headRefName,title,body`. A pull request is "for the
    issue" if its author is the claimant and its head branch name has the
    issue number, or its title or body has `#N` or `issues/N`.
  - Sign 3: one call `gh api graphql` for each claimant of an old claim
    with no such pull request. It reads the 20 forks of the claimant with
    the newest push, and for each fork of the channel repository the
    branches whose name has the issue number. The branch "for the issue"
    has the issue number in its name (`issue/N-<slug>`).
- **Chosen**: an old claim with sign 2 holds the issue and no lane slot
  ("from the claim until its PR is open"). With sign 3 it holds the issue
  and a slot. With a full read and no sign, the claim is stale and the issue
  is free.
- **Chosen**: if a sign cannot be read, the old claim holds the issue (the
  safe side), with a note on stderr. This is so with `--issues <file>` (no
  pull request and no branch is read), when a `gh` call fails, when the pull
  request list has 1000 items, when the answer for the branches can be cut
  (more than 100 branches with the number in the name; or no fork of the
  repository in the 20 forks, and the last of them has a push in the last
  48 hours), and after 20 branch reads in one run. Such a claim holds no lane slot: most old claims
  are stale, and a full lane with no work would stop the team.
- **Chosen**: a comment of a person who can set labels that starts with
  `claim by @<login>` (the fixed release and withdraw texts of the Camcraft
  `issue-claims` skill) ends the claim of that person. Thus the stale
  release of the maintenance step frees an issue also when the signs are
  not read. The prefix is `release_prefixes` in the rules file.
- **Chosen**: the comment of an owner, member or collaborator is not read
  as a claim: for them the `claimed` label is the record.
- **Why**: `AGENTS.md`, "A claim comment is a claim" and "A claim must be
  live". Before the review of PR #38 only sign 1 was read, and the issue of
  a contributor with an open pull request and no new comment was given to
  an agent.
- **Limit**: a number in a branch name is read as the issue number. The
  pull request of the claimant from the branch `patch-1` holds an old claim
  of that person on issue 1. A branch for the issue with no issue number in
  its name is not found.
- **Limit**: a claim with a new comment (sign 1) and an open pull request
  still holds a lane slot: the pull requests are read only for old claims.
- **Chosen**: a comment with no time, or with no association, is read as a
  live claim of a contributor (the safe side). A branch commit with no time
  is read as new.
- **Chosen**: the clock of the computer gives the age of a claim comment
  and of a branch commit. It is never used for a lease.
- **Dropped**: to hold each old claim with no read (an issue with a stale
  claim would stay held until a person releases it); `gh pr list --search`
  for each issue (one call for each old claim, and the search is not
  exact); the REST fork list (many pages for a repository with many forks).

## 9.7 Retries, the exit code 5 and the dry run

- **Status**: proposed.
- **Chosen**: each request has a retry key (`nonce`). The broker keeps it on
  the lease. A request with the key of a live lease of the caller gets that
  lease and takes no second issue. The CLI makes three attempts with one
  key. After three attempts with no answer, the stderr line shows the key,
  and `coor next --nonce <key>` gets the lease.
- **Why**: a heartbeat renews each lease of the caller. Without the key, a
  lease from a lost answer would stay live with no agent that knows it.
- **Chosen**: exit code 5 means "no issue is free". The broker and GitHub
  answered, so it is not exit code 1 ("use the GitHub claim rules") and not
  exit code 4 ("you do not hold the lease").
- **Chosen**: `coor next --dry-run` prints the order by the issue list only.
  It calls no broker, reads no token and takes no lease.
- **Why**: #20, section 2: when the broker is down, the agent must find the
  next issue by the GitHub rules. The dry run is that Pick.
- **Chosen**: the CLI reads the lease list before it calls GitHub. If the
  broker is down, no GitHub call is made.

## 9.8 The GitHub CLI as a child process

- **Status**: proposed.
- **Chosen**: `gh issue list --repo <channel> --state open --limit 1000
  --json number,labels,createdAt,comments`, with a limit of 120 seconds and
  64 MiB. `COOR_GH` names a different program. A list with 1000 issues
  gives a note: it can be cut.
- **Why**: `gh` holds the login of the user. coor does not read it. No new
  dependency: the JSON reader and the TOML reader are in the CLI from #3.
- **Limit**: the comments of each issue come in the same call. For a
  repository with many open issues the call is slow. A mirror (#8) removes
  this.
- **Limit**: `gh issue list --json comments` gives only a part of the
  comments of an issue that has many. A late claim comment on such an issue
  is not read. The agent reads the comments again before it claims (`gh
  issue view N --comments`).
- **Chosen**: the pull requests and the branches for an old claim (9.6)
  come from the same child program, with the same limits of time and size.
- **Dropped**: REST calls from the CLI with a token in `~/.coor/` (one more
  secret to keep); one call for each issue (many calls for one Pick).

## 9.9 The lease is not the GitHub claim

- **Status**: proposed.
- **Chosen**: `coor next` takes the lease only. The agent then sets the
  `claimed` label and writes the claim comment, as `AGENTS.md` says. The
  mirror of #8 does this later.
- **Why**: GitHub stays the record (`AGENTS.md` of this repository). #19,
  item 6: the dispatcher writes nothing to GitHub.
- **Limit**: between the GitHub read and the broker step, a person can claim
  the issue by hand. The agent sees that claim when it writes its own claim
  (the label is there), releases the lease and runs `coor next` again.

## 9.10 Not in this work

- **Status**: proposed.
- The GitHub mirror and the webhook cache (#8).
- The roles of #6: each caller with a valid identity can call `POST
  .../next` until #6. Issue #6 must put the route under the `lease` role
  and under the rate limit of the token.
- Modules on a lease from `coor next`: the lease has no modules, and a later
  take with modules gets `lease_differs` (7.4). The agent releases the lease
  and takes it again with modules, or works without the overlap warning.
- A `research` lease: `coor next` gives `work` leases only. Pick never takes
  a `needs-research` issue for code.
- No new dependency.

## 9.11 Issues #19 and #20

The parts of #19 (security) that this work follows:

- Item 1: the answer of `coor next` is a typed operation (a lease object).
  The CLI reads GitHub itself before it asks. No message text is read as an
  instruction.
- Item 2: no GitHub token in the broker, in coor, in argv or in the
  environment of the child (a test checks the last two for the coor token).
- Item 3: the token gives the holder. The request has no holder field and
  no time field. The retry key stops a second lease from a repeat.
- Item 4: at most 50 candidates, the 16 KiB request limit, the 1000 leases
  of a channel. Bad input gets a clean error.
- Item 6: the dispatcher reads GitHub and writes nothing to it.
- Item 8: the request has issue numbers and lane names only.
- Item 9: no new dependency. The lockfiles do not change.
- Item 10: with the broker down, `coor next` prints no issue (exit code 1).

The parts of #20 (operations): section 2. Each call has a time limit (30
seconds for the broker, 120 seconds for `gh`), the exit codes are fixed, and
the dry run is the Pick for the fallback to the GitHub claim rules.

No item of #19 or #20 is closed in full by this work.
