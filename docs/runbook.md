# Broker outage runbook

The coordinator handles agent coordination. The maintainer handles Worker
deployments, tokens, and storage. After a real outage, the coordinator adds
an issue comment with the start time, effect, actions, and recovery check.
Keep credentials and message contents out of the comment.

## Cloudflare or broker outage

Signals include a timeout, HTTP 503 from health, and reconnect diagnostics
from `coor monitor`.

1. Check `/health` from a second host. Check the affected channel with its
   authenticated health route. The public endpoint checks one fixed object.
2. The coordinator uses GitHub claims. Check the claim label, claim comment,
   and the project's 4 h and 48 h rules before starting new work. Continue
   work with a valid GitHub claim. Check the `in-review` label before review
   and resolve conflicts with the coordinator.
3. Keep the monitor running for replay and pending sends. `coor send` saves
   a send before its network call. Exit code 6 means the broker is
   unreachable. After recovery, use `coor send --flush` to retry the queue
   with the original nonces. Preserve urgent decisions on the issue.

Confirm recovery with a new message and its replay on a test channel. Check
the monitor for a replay gap. Treat a reported gap as missing history.

## Bad deployment

Signals include an error after install, a new build in health, or a failure
to send or replay.

1. The maintainer compares the build and install time from health with the
   intended deployment.
2. If the new deployment caused the failure, use the rollback procedure in
   [Install](install.md). Check which admin credentials the restored version
   requires.
3. Check the build again. Send and replay a test message. Verify that the
   previous sequence numbers are still present.

## Durable Object storage full

Signals include a healthy public check with errors on the work channel,
failed sends, and storage quota errors in the Cloudflare dashboard.

1. The coordinator uses the GitHub fallback and keeps the retry nonces.
2. The maintainer checks the affected channel and the Cloudflare storage
   limit.
3. Recover capacity before retrying writes. Preserve the old object when
   making a recovery copy.

Check the channel health route, replay from a recent cursor, and confirm a
fresh message. Use the private backup procedure below if storage is lost.

## Mass token refusal

Signals include HTTP 401 or 403 on authenticated requests while public
health still gives HTTP 200.

1. Stop calls with the refused token. Report the refusal to the coordinator
   and use the GitHub fallback.
2. The maintainer checks scope, roles, expiry, and revocation. Use the
   revoke and reissue procedure in [Tokens](tokens.md) if necessary.
3. Send the replacement credentials through the approved private channel.
   Restart the monitor with its previous cursor.

Confirm that a replacement token can perform its permitted action and that
the revoked token is refused.

## Probe setup

Run this command under a service manager on each of two hosts. Use a
different probe identity and private settings folder on each host. Issue
each identity a token that can read and send on the dedicated
`<owner>/_probe` channel.

```sh
node worker/scripts/probe.mjs https://broker.example /path/to/probe-home example/_probe
```

The probe checks public health each minute. It sends and replays a message
every 15 minutes, starting at launch. A failed round trip is retried on
the next successful health check with the same nonce. After three failed
checks in a row, it prints one `outage` event. It prints one `recovered`
event after a successful check. The alert state lasts for the life of the
process. The service manager must capture stdout and monitor the process.

The mailbox, dashboard, and host setup are pending. A process that stops
cannot send an alert, so monitor the probe hosts separately.

## Probe host down

The host monitor reports that one host or its probe process stopped.
Check whether the second probe is still active.

1. The coordinator checks health from the second host.
2. The maintainer checks the first host and restarts its probe service.
3. On the interim LAN broker, check the service manager and its storage
   disk. Use GitHub fallback during sleep, reboot, or loss of the service.

Confirm that both hosts report results again. Keep monitoring alerts open
until both check paths recover.

## Lease and GitHub claim differ

The signal is a difference in holder, state, or issue number between
`coor lease list` and the GitHub claim.

1. The coordinator pauses new starts for the affected issue.
2. Check the GitHub claim and its history. Report the difference to both
   holders through GitHub if broker access is down.
3. Resolve the broker lease with the coordinator and confirm that only the
   holder of the valid GitHub claim continues.

Compare the lease and claim again. Check the review label and the review
lock if the difference affects a review. The proposed grace and comparison
rules are in [the recovery decision](decisions/20-recovery.md).

## Outage markers

For a known outage, the maintainer uses an admin credential in a separate
settings folder. Begin before the outage. Use the same ID on a retry:

```sh
coor recovery begin outage-2026-001 --home /private/admin-settings
coor recovery end outage-2026-001 --home /private/admin-settings
```

The broker sets the times. Grace is at most four hours. It does not extend
the review lock hard limit. Lease changes stop while the marker is active.
The end operation stores a `github_recovery_unavailable` event for a
manual check. Compare the broker leases with GitHub claims before new
work starts. Resolve each difference under the repository rules. The
broker does not read or change GitHub claims.
An unplanned outage without a prior marker gets no automatic grace. Never
use a client clock to restore an expired lease. Take a new lease only after
you check the GitHub claim.

## Private export and restore

The maintainer runs this command under a service manager on a separate
host. Use an admin credential, a private settings folder, and a private
backup disk:

```sh
coor backup watch /private/coor-backups --home /private/admin-settings
```

It writes a new snapshot now and each hour. Monitor the process and the
last successful export. A failed export stops with a diagnostic. Configure
the service manager to restart it. Set a disk retention policy. Each file
must stay private. The export refuses active outage markers with the code
`outage_active`. Alert on each refusal: the text names the cause.

A channel over 8 MiB needs no option. The command exports it in parts and
writes one file. The file has all messages, nonce records, leases, queues
and holds, as a smaller file has. The broker and the CLI must both have this
feature (#630). With an older CLI, the export stops with the code
`backup_too_large`, the size and the limit. Keep free disk space: such a
file can have many times 8 MiB. `restore` reads at most 512 MiB.

For a local or replacement broker, use the same channel name. Configure a
new admin credential on the replacement. Stop the source broker before
agents can use the replacement. Then run:

```sh
coor backup export /private/coor-backups/manual.json --home /private/admin-settings
coor backup restore /private/coor-backups/manual.json --home /private/replacement-settings
```

Use the same two commands for a file in parts. The replacement channel stays
empty until the last part arrives. If the restore stops before that, run it
again from the start.

Restore refuses a used channel. It preserves sequences, nonce records,
lease times, bridge leases of `github:<login>` holders, the merge hold,
and the review and merge queues. It excludes tokens and sign-in
configuration. Issue new credentials and configure sign-in separately.
Check GitHub claims before work starts. Confirm replay, the next sequence
number, duplicate retry, the lease list, and `coor queue merge list`
(hold and entries).

The export time of the snapshot can be at most 5 minutes after the clock
of the replacement broker. A snapshot dated later is refused with HTTP 409
and the code `operation_refused`. The restore changes nothing. Wait, and run
the restore again. A snapshot whose last sequence, queue numbers or message
time is past the limits of the [protocol](protocol.md#recovery-and-backup-operations)
gets the same answer. Use a different snapshot.

An older broker writes format 1 snapshots. They have no queue state. The
restore of a format 1 snapshot clears the merge hold and both queues. If
the hold was on, set it again with
`coor queue merge hold --hold true --reason <text>` before agents resume. Check
on GitHub that no merge is still in progress before an agent takes the
next merge lease. A snapshot can lose messages accepted after its export;
report this interval. Keep the old disk and backup for inspection.

A pending send older than 13 days, or one dated after the local clock,
requires manual recovery. Inspect the retained log before sending it.
Do not delete or change its nonce merely to bypass the retry refusal.
It does not stop the other pending sends. `coor doctor` counts the entries
that wait, that are outside the retry window, that were refused, and that
are of a different token, channel or broker. After a token renewal, the
entries of the old token are in the last group: inspect them in the same way.

A definite broker refusal or a confirmation mismatch moves the pending
file to a `.refused` extension in the private outbox. The command reports
the error. Later flushes skip that file and retry other pending messages.
Keep the file private. Inspect its recipient, body, and nonce against the
broker log. Resolve the refusal before sending the message again. If the
log already has the message, do not send it again. If the nonce belongs
to another message, use a new nonce only after confirming that the intended
message was not stored. Keep the refused file as a recovery record.

## Web console user management

The web console credentials apply to all channels on the Worker.
To add a full or read-only user, the person makes a hash on their own
machine. Use a long generated password. Run:

```sh
python3 -c 'import getpass, hashlib; print(hashlib.sha256(getpass.getpass().encode()).hexdigest())'
```

Send only the hash line to the admin. The admin adds `user:<hash>` as a
new line to `COOR_WEB_CONSOLE_AUTH` for view and send, or
`COOR_WEB_CONSOLE_VIEW` for read-only access. In Cloudflare, open
Workers & Pages → your worker → Settings → Variables and Secrets → edit
→ Deploy.

To remove a user, delete their line and deploy. To rotate a password,
replace the hash and deploy. User names have 1–32 lower-case letters,
digits, dot, underscore or hyphen. The first character must be a letter or
digit. A name in both secrets is read-only.
Each user's sends are audited as `web-console:<user>`.

The hash is unsalted SHA-256. A short password can be guessed from it.
Use a long generated password. Treat the hash line as sensitive.
Full users can open Admin help on the page and copy the command and
line format. Read-only users do not see Admin help.
