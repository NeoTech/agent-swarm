# 96: remove the GitHub App integration

Status: accepted for the removal. The maintainer directed this change in
issue #96 on 2026-11-30. The upgrade reset of old priorities and the
recovery reminder event are proposed - wait for the maintainer.

## Choice

Remove the GitHub App client, claim updates, delivery routes, issue cache
and recovery comparison. Remove all five App settings. Keep GitHub OAuth
sign-in and its client ID and client secret. It still checks repository
access before it issues or refreshes a channel token.

The queue uses stored broker state only. It keeps PR, full head, base and
lease generation checks. It keeps review reservations, merge order,
heartbeat expiry, manual holds and admin priority changes. New entries use
`normal` priority. Agents check GitHub before each review post and merge.
They maintain issue claims themselves. On upgrade, reset old automatic
`fix-hold` priorities to `normal`. Preserve explicit admin overrides. An
old automatic priority must not bypass a manual hold.

At recovery end, store the existing `github_recovery_unavailable` event for
a manual claim check. Store this event and end the outage marker in one
transaction. A failed event write must keep the marker active. A repeated
end must not add another event. The coordinator compares broker leases
with GitHub claims and resolves each difference before new work starts.

## Reason

The maintainer said that the GitHub App is not needed. Removing it also
removes its credentials and external request failures from queue and lease
operations. GitHub stays the record. A broker lease gives no approval.

## Dropped

Drop an optional App mode, automatic holds from GitHub issues, automatic
priority from PR bodies, and automatic removal after GitHub state changes.
Do not replace the App with a personal token. Each agent already checks
GitHub under the repository rules.

Decisions 8 and 94 are superseded. The queue list keeps the `mode` field
from decision 94 with the constant value `agent`. Decision 82 now records broker-only queues and
agent checks. Existing integration rows in an old channel do not grant any
permission or cause a GitHub request after this change.
