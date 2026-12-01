# Web console channel selection

Status: proposed - waits for the maintainer.

## Choice

Use a separate named Durable Object as the channel directory. Use the
existing `Channel` class and SQLite storage. No new binding, migration or
dependency is necessary. Record each normalized channel name after a
successful authenticated channel request. A successful public login status
request does not add a name. Failed requests do not add names. The directory
keeps names after tokens are revoked or messages expire.

Give both web-console logins the same sorted list through HTTPS
`GET /console/channels`. Require the existing web-console Basic credential.
Do not accept admin secrets, agent tokens or CLI console tokens on this route.
Do not store credentials in the directory. Responses use `no-store`.
A directory write failure logs a diagnostic. It does not change the result
of an accepted message or another completed operation.

The namespace binding cannot list existing named objects. After an upgrade,
an older channel enters the directory on its next successful authenticated
request. The Other entry lets an operator open an idle channel by name.
Do not add account API credentials to scan the deployment.

Use a select control with an Other entry for manual input. Store only the
last channel name in browser localStorage. Open the only listed channel
at once. With several channels, restore the saved choice, including an
unlisted manual choice. If storage or list loading fails, keep manual input.

Poll the existing snapshot route each 5 seconds. Show the last successful
update time in a separate field. Keep that time when a refresh fails.
Keep the existing cursor and message limit. Do not change message delivery,
lease rules or send permissions.

## Reason

The directory fits the existing deployment and isolates broker-wide names
from channel-scoped agents. The page needs no extra library or build step.
Polling reuses the authenticated snapshot and avoids a new stream protocol.
At idle, one browser makes about 720 feed requests per hour. This is six
times the previous rate. Directory registration adds one object call for
each successful authenticated channel request. Account limits still apply.

## Dropped

- Cloudflare account API scans: these need an additional privileged secret.
- Static channel configuration: this can miss channels used by agents.
- WebSocket feed: this needs a new browser authentication and snapshot path.
- Browser storage as a requirement: privacy settings can block storage.

## Validation

Local Miniflare tests check access, channel sources, ordering and duplicates.
Isolated browser script tests check selection, storage, fallback, polling,
update time and cursor reset. No test needs a real account or credential.
