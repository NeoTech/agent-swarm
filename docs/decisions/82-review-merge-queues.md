# 82: review reservations and merge order

The maintainer accepted the recommended defaults in issue #82 on
2026-11-30. This decision replaces decision 7.6 for the queue commands.

## Accepted defaults

- Allow two live review slots in each channel and one in each host.
  Only an admin changes the limits. The optional agent limit is 32.
- Use `normal` and `fix-hold` priority. Read open hold issues and PR bodies
  from GitHub. A PR that says `Fixes #N` for each open hold issue gets
  `fix-hold`. An admin can override the class with a recorded reason.
- An open issue with the exact title `main is red` sets an automatic hold.
  A manual hold or clear from a coordinator or admin takes precedence.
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

## GitHub checks and limits

Status: proposed - waits for the maintainer.

Issue #94 makes the GitHub App optional. Without App settings, trust the
authenticated agent's PR, head and base. Use manual holds only. Queue list
shows `mode: "agent"`. The agent checks GitHub before each review or merge.
With the App configured, queue list shows `mode: "github"`.
Read GitHub directly through the configured App for enqueue, next, check
and queue list in that mode. Request Pull requests read permission only for
the queue client. Preserve the claim mirror's existing permissions. Bind the source
to its configured repository channel. Do not accept client hold facts,
priority claims, review states or clocks.

Read all pages of open issues and reviews. Limit each facts read to
20 seconds, with at most ten more seconds for its current operation if
the installation token needs renewal.
A long paginated history can get a clean refusal. Do not fall back to old
facts. Use the last non-comment review of each reviewer to detect a change request. A moved head, changed base,
closed PR or current change request makes a merge entry void. A moved head,
changed base or closed PR also makes a review entry void. Refuse admission
and checks when GitHub cannot be read. Release, cancellation and manual
controls remain available. Recheck the token after each set of GitHub reads.

Use a queue limit of 10 entries across both kinds and admin limits from
1 to 32. The caller supplies an opaque host ID. Agents on the same build host must use the same
ID. This is a capacity declaration, not a verified machine identity. Do not
send hostnames or machine details. Count queue leases and existing leases
against the caller's token limit.

A GitHub read and a merge cannot be atomic. Immediately before a review post
or merge, the agent must check its exact lease and then check GitHub. It
must verify head, reviews, checks, repository rules and any human approval.
A queue entry or event grants no approval. The broker does not set labels,
approve, merge or alter repository rules. A coordinator can set a manual
hold for a pending post-merge run. Clear it only after the required result.
A clear restores automatic holds; it cannot bypass an open `main is red` issue. Treat an older stored manual
clear as automatic state when the broker reads it.

Dropped: trust a client-supplied `fix-hold`, trust a possibly old webhook
cache for merge admission, or make a merge from inside the broker.

## PR review corrections

Status: proposed - waits for the maintainer. The clear rule below differs
from the accepted default "the manual setting wins" in issue #82.

Choose a clear that restores automatic holds. A permanent manual clear can
hide a later failure on main. Drop the permanent bypass.

Choose a queue limit of 10 entries. An enqueue into a full queue reads at
most 11 distinct PRs. With one issue page, one review page per PR and token
renewal, this uses at most 24 GitHub requests. This leaves room for more
pages. Keep the read deadline and visible refusal for long histories.
Drop the 100 entry limit because queue-wide reads can stop a small broker.
Keep full fresh facts so a stale entry cannot hold a queue position.

## Process follow-up

The current task permits no GitHub writes. The wrapper must file the
follow-up in `docs/follow-ups/82-camcraft-process.md`. It describes the
review, merge, hold and fallback rules for NeoTech/Camcraft. That repository
must approve its own process change. The broker change alone does not
change those rules.
