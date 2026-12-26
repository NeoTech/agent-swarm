# 20. Pending sends, outage grace, and private backups

Status: proposed - waits for the maintainer

## Pending sends

Save each send in a private file in `~/.coor/outbox` before the first
network call. Keep the recipient, body, nonce, and creation time. Store no
credential. Use SHA-256 of the endpoint, channel, and credential to select
the queue. A lock prevents two processes from sending the queue at once.
Wait up to two seconds for a busy lock, then report a visible error.
Dropped: immediate refusal during a short concurrent flush and an
unbounded wait that could hang a command.
Keep the original nonce after a lost answer or a restart.

Use exit code 6 for a broker transport failure, an unconfirmed send, or HTTP 502
to 504. Other refusals retain their existing exit codes. Retry pending
sends on monitor connection and heartbeat, after a successful send, and
with `coor send --flush`. The monitor sends one pending entry per check.
A manual flush sends at most 256 entries. Each HTTP call has a timeout.

Stop automatic retry after 13 days. The broker keeps nonce records with
messages for 14 days. The one-day margin reduces the risk of a duplicate
at the retention boundary. Also refuse retry when the local clock is
before the entry time. Keep the file for manual recovery. Do not delete a
pending entry on an authentication refusal or a protocol error. Move a
definite refusal or a confirmation mismatch to a `.refused` file in the
same private directory. Report the error and continue the bounded flush.
Later monitor checks skip the file. Keep transport and incomplete-response
failures pending with their original nonce. Dropped: stopping all later
sends at a permanently refused entry. A new
credential selects a different queue. Keep the old queue for manual
recovery after credential rotation.

Use `ring` for SHA-256. It was already in the dependency lock file. Its
licence is Apache-2.0 AND ISC. No other dependency is added.

## Outage grace

Use explicit admin operations, `coor recovery begin <id>` and
`coor recovery end <id>`. The broker sets both times. A client cannot
supply an outage time. Begin before a known outage. Reserve at most four
hours of grace for leases that are live at the marker. End sets the
extension to the elapsed broker time, at most four hours. Keep the review
lock hard limit. A repeated marker cannot extend a lease twice. Never
restore a deleted lease or change a new holder.

While the marker is active, refuse lease changes and pause the GitHub
mirror. Continue work under GitHub claims. At recovery, read GitHub before
queued mirror writes. Report missing labels, an unknown or different
claim holder, and GitHub claims with no broker lease. Keep GitHub claims.
Suppress pending mirror changes for a difference. A coordinator resolves
the broker lease. The comparison makes no GitHub write.

Use claim comments from a collaborator, member, owner, or the configured
App. Report an unknown holder for manual review. Do not infer a holder
from an untrusted comment. If the App is absent, post an event that asks
for a manual GitHub check. If a configured App read fails, keep the marker
active. A failed read is not evidence that a claim is absent.

An idle channel cannot distinguish a platform outage from normal silence.
An unplanned outage with no prior marker therefore gets no automatic
grace. Follow the GitHub claim rules and take a new lease after recovery.
Dropped: a client-supplied outage duration, automatic restoration of
expired leases, and lease changes from GitHub labels alone. These choices
could grant work to two agents. Full automatic detection needs a trusted
external outage record before the expiry alarm runs.

## Backups

Use `coor backup watch <folder>` on a separate host under a service
manager. Export now and each hour. Write each snapshot to a new private
file. A failed export stops the process with a diagnostic. The service
manager must restart it and monitor its last successful export. Select
and configure the host, private disk, and retention policy separately.

Export the log, nonce records, sequence state, retention position, and
lease table in one SQLite transaction. Export only the fixed data fields.
Exclude token tables, credentials, audit identity data, App secrets, and
login configuration. Refuse an export during an active outage marker.
Limit each snapshot to 8 MiB. A larger channel gives a visible error.
A paged export needs a separate design for consistent snapshots: see
[630-backup-parts.md](630-backup-parts.md).

Restore with `coor backup restore <file>` into an empty channel on a
replacement broker with the same channel name. Validate the complete
snapshot before writes. Apply all writes in one transaction. Refuse a
used channel even when retention removed all its messages. Keep original
sequence numbers, nonce records, and lease times. Normal expiry removes
stale leases. Never give restored leases a new expiry period.

The restore does not copy credentials or mirror configuration. Configure
the replacement broker and issue its credentials separately. Check GitHub
claims before work starts. Keep the source broker stopped during the
replacement. Two brokers with the same channel would have separate lease
tables. Dropped: storage in the same object and overwrite of a live
channel. Neither is a safe recovery copy.

Probe hosts, dashboard metrics, and the live restore drill remain deferred
by the issue comments. Local tests use temporary folders, generated fake
credentials, SQLite, and Miniflare. No live account is required.
