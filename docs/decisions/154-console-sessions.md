# Console sessions with no fixed expiry

Status: proposed - needs maintainer acceptance (replaces part of decision
101). The owner decisions of #154 (no fixed expiry; end on revoke, on a
loss of permission and after 30 idle days) are given. The agent chose the
means below.

This record replaces the 15-minute life and the rule "do not store the OAuth
credential" of [decision 101](101-admin-console.md).

[Decision 303](303-suspend-not-revoke.md) changes one part of this record:
the permission check suspends a session; it no longer revokes it.

## Chosen

- **No fixed expiry.** A new console session gets a token row with an
  `expires_at` of 30 days. Each admitted console request moves it to 30 days
  after that request (at most once a minute). Thus `expires_at` is the idle
  limit, and the token list shows it with no new field.
- **Permission check in the background.** At login, the Worker seals the
  GitHub OAuth token with AES-GCM. The key is SHA-256 of a fixed prefix and
  the new console token. The token id is the additional data. The channel
  object stores only the seal. On each request, the Worker sends the seal
  key with the token hash to the channel object. When the last check of a
  live session is 15 minutes old, the object opens the seal and calls the
  existing GitHub check (`verifyGitHub`) before it admits the request.
  - `admin` or `maintain`: the session stays.
  - A lower permission, no repository access, a withdrawn OAuth grant or a
    different account: the broker revokes the session with the actor
    `broker (GitHub permission check)`, records a `token_revoke` audit
    entry with the reason, and refuses the request.
  - GitHub does not answer, or answers with a rate limit (`429`, or `403`
    with `x-ratelimit-remaining: 0` or `retry-after`): the session stays,
    the broker logs a diagnostic, and the next check is 15 minutes later.
    A session with no successful check for 24 hours ends with the reason
    `no permission check for 24 h` (fail closed).
  - The broker has no GitHub OAuth app configuration: the check ends the
    session, as a refresh failed before this change.
- **Session ended text.** A refused console session gets `401` with the
  message `session ended: <reason>`. The reason is `revoked by <actor>` with
  the revoke reason, the reason of the permission check, `no request for 30
  days`, or `the 15-minute session expired` for an old session. An agent
  token keeps its old refusal text. Only a request with the correct token
  hash learns the reason.
- **Existing commands.** `coor token list --console` lists the sessions of a
  channel. The list adds a `console` field: login, GitHub id, created, last
  used and last check. `coor token revoke <token_id>` ends one session.
  `coor token revoke --console-login <login>` ends each console session of
  one GitHub login. The broker route takes `{"console_login": "<login>"}`.
- **No migration of old rows.** The new state is in a new table,
  `console_session_state`. A session from before this change has no row
  there. It keeps its 15-minute life, its refresh and its refusal. A broker
  that runs during the upgrade keeps its live sessions.
- **Console client.** On `401` or `403`, `coor console` restores the
  terminal and prints `session ended: <reason>` with the sign-in command. It
  keeps an unsent draft as a `.refused` outbox file. A send that the broker
  refused is already such a file. The console never prints the token.

## Threat model

These two facts are new risks. The maintainer must accept them.

- **The Worker sends the seal key to the channel object on each request.**
  The Worker computes the seal key from each presented token and sends it
  with the token hash. A compromised Worker deployment (changed code) can
  thus open the GitHub OAuth token of each admin whose console makes a
  request while the bad code runs, for up to 30 days of sessions. Before
  this change, such a deployment saw a GitHub token only at a login. A copy
  of the storage, alone or with the Worker secrets, still gives no GitHub
  token.
- **A console token in a log is valid longer.** Before this change, a
  leaked console token gave at most 15 minutes. Now it gives access until a
  revoke, a loss of permission, or 30 days with no request. The leak part of
  #154 (find the log path and close it) is still open. Until it is done, an
  admin who sees a console token in a log must revoke it
  (`coor token revoke <token_id>` or `--console-login`).

## Why

- The maintainer asked for a console that does not expire and that an admin
  can revoke (#154). A session in use must still lose access soon after a
  loss of repository permission, as the 15-minute refresh did.
- The seal keeps the GitHub token useless at rest. A copy of the Durable
  Object storage, alone or with the Worker secrets, does not give the
  GitHub token. At rest, only a holder of the console token can open it,
  and that holder already has the session. The running Worker can open it
  during a request (see "Threat model").
- The check runs only when the session makes a request. A session that
  makes no request gives no access. Its first request after 15 minutes is
  checked before the broker answers it.
- A new table instead of new columns needs no `ALTER TABLE` and cannot fail
  on a running broker.

## Dropped

- **Store the OAuth token readable by the broker** (plain, or sealed with a
  Worker secret) and check each session from the alarm. This gives a check
  of idle sessions too, but a storage and secret leak gives each admin's
  GitHub token, which can have the `repo` scope.
- **The CLI keeps the OAuth token and refreshes every 15 minutes.** This
  puts a GitHub token with a wider scope on the admin's disk, and a console
  that is not open cannot refresh.
- **End the session at the first failed check.** A short GitHub outage
  or a rate limit would end each admin session. The 24-hour limit fails
  closed for a long outage instead.
- **Leak detection and automatic revoke** (the second part of #154). The
  broker has no code that finds a token in a log. This part stays open on
  #154 until the maintainer names the log and the token type.
- **The web console Basic logins.** They are out of scope and do not use
  these sessions.

## Sources

GitHub REST API (OAuth app token check, repository permissions), the Web
Crypto API (AES-GCM, SHA-256), NIST SP 800-38D, Cloudflare Durable Objects
SQLite storage. Tests use node:sqlite with a test clock, a fake GitHub
check and Miniflare. They use no Cloudflare account.
