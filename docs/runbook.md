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
3. Keep the monitor running for replay. For an unconfirmed send, keep the
   reported nonce and retry the same recipient and body with that nonce
   after recovery. Preserve urgent decisions on the issue.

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
fresh message. An export and restore command is pending.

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
lock if the difference affects a review. Automatic outage reconciliation
depends on #8 and the rule in
[the decision record](decisions/20-health-scope.md).
