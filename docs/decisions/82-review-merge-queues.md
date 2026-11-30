# 82: review reservations and merge order

The maintainer accepted the recommended defaults in issue #82 on
2026-11-30. This decision replaces decision 7.6 for the queue commands.
Issue #96 removes the GitHub App and automatic queue facts. The rules
below include that change. See [decision 96](96-remove-github-app.md).

## Accepted defaults

- Allow two live review slots in each channel and one in each host.
  Only an admin changes the limits. The optional agent limit is 32.
- Use `normal` and `fix-hold` priority. New entries use `normal`. Only an
  admin can change priority, with a recorded reason.
- A coordinator or admin sets and clears holds by command. The broker
  does not detect hold issues on GitHub. Agents check them before a merge.
- Any worker can take the next permitted merge entry. Each take covers one
  PR and one head, for at most ten minutes. The broker never merges.

## Storage and wire operations

Status: proposed - waits for the maintainer.

Store a bounded queue in the channel Durable Object. Change the queue and
append its events in one SQLite transaction. Use a separate `queue` route
and `coor queue` command. Keep the existing issue and file lease formats.
This avoids a change to the protocol 1 lease kind enum in older monitors.
A review entry has the logical key `review:<pr>`. A merge lease has the
logical key `merge:<base>`. The queue checks these keys in one transaction.

Reserve each free review slot for 60 seconds. Send a stored `review_ready`
event to its agent. After a missed reservation, put the entry at the back.
Use FIFO order within each priority class. Skip a review whose host, agent
or PR has no free slot. Count reservations as used capacity. Do not interrupt
an active review when a higher priority entry arrives or a limit decreases.

Keep take time, heartbeat expiry, hard limit and lease generation on each
active entry. A review expires after 15 minutes without a heartbeat and
has a 90 minute hard limit. A merge has a ten minute hard limit. Check and
release require the agent, PR, full head, base and generation. A retry of
`next` returns the same active lease. A release cannot release another PR.
Expired active entries leave the queue. They do not get another lease
without a new enqueue command.

Keep the old channel review lock for older clients. A live old lock prevents
queue reservations. Queue review entries prevent an old review take.
The existing lease list includes the queue state. It also shows the take
time and hard limit of old leases. Do not combine the two review systems.

Dropped: a second Durable Object for each queue, an in-memory queue, and a
change to the protocol 1 lease kind enum. Each would add a failure mode or
an unnecessary compatibility change.

## Agent checks and limits

The broker uses its stored queue state. It does not read GitHub. It checks
the PR, full head, base and lease generation supplied by the caller against
the stored entry. A moved head, changed base, closed PR or current change
request on GitHub does not remove a queue entry automatically. The agent
must stop, cancel a waiting entry or release an active lease, and enqueue
the current reviewed head only when the repository permits it.

Use a queue limit of 10 entries across both kinds and admin limits from
1 to 32. The caller supplies an opaque host ID. Agents on the same build
host must use the same ID. This is a capacity declaration, not a verified
machine identity. Do not send hostnames or machine details. Count queue
leases and existing leases against the caller's token limit.

Immediately before a review post or merge, the agent must check its exact
lease and then check GitHub. It must verify head, reviews, checks,
repository rules and any human approval. A queue entry or event grants no
approval. The broker does not set labels, approve, merge or alter repository
rules. A coordinator can set a manual hold for a pending post-merge run.
Clear it only after the required result. During a hold, only an admin
`fix-hold` override permits a merge.

Dropped: the App client, automatic facts reads, automatic main holds,
automatic fix classification, and automatic removal of stale entries.
These controls require an integration that the maintainer removed in #96.
Keep agent GitHub checks because a broker lease cannot approve an action.

## Queue bound

Status: proposed - waits for the maintainer.

Keep the existing 10 entry queue limit. The limit bounds stored state and
queue processing. Drop the earlier 100 entry limit. The request budget
for GitHub reads no longer applies because the broker makes no such reads.

## Process follow-up

The current task permits no GitHub writes. The wrapper must file the
follow-up in `docs/follow-ups/82-camcraft-process.md`. It describes the
review, merge, hold and fallback rules for NeoTech/Camcraft. That repository
must approve its own process change. The broker change alone does not
change those rules.
