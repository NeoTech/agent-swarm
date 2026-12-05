# Console allow-list for write collaborators

Status: proposed - the broker owner asked to do the work on 2026-12-02
(decision comment on #121). The maintainer can still refuse it on the PR.
The issue gave the commands and the rule. The agent chose the means below.

[Decision 303](303-suspend-not-revoke.md) changes one part of this record:
where it says that a session "ends" after a check, the session is now
suspended, not revoked.

## Problem

The console role needs GitHub `admin` or `maintain`. A repository of a
personal account has no `maintain` role. So only the owner can open the
console there.

## Chosen

- **Storage.** A new table `console_allow` in the channel object:
  `login` (key, `COLLATE NOCASE`), `added_ms`, `added_by`, `account`. A new table
  changes no old row. A channel with no table rows behaves as before.
- **Rule.** `consolePermits` (`worker/src/console_allow.ts`) admits
  `admin` and `maintain` always, `push` only for a login on the list, and
  nothing else. The console issue, the console refresh (both in
  `login_desk.ts`) and the 15-minute check (`console_sessions.ts`) use the
  same function. GitHub permission comes from the same check as before, so
  the list can never admit an account without write access.
- **Fail closed.** A read error of the list gives `false`.
- **Account binding.** The issue names logins, and the admin knows logins.
  But GitHub can give a freed login to a new account. So the first admitted
  `push` sign-in writes its account id into the entry, and later checks
  need the same id. A new `allow` after `deny` clears it.
- **Removal.** `deny` sets the last check time of each session of the
  login to 0. The next request of the session checks GitHub at once. Thus
  a writer loses the session before that request is answered. An admin or
  maintain session of the login stays only if GitHub answers and reports
  `admin` or `maintain`. The issue asked for "at the next refresh"; this
  is earlier. If GitHub does not answer this forced check, the session
  ends, also an admin or maintain session (fail closed): a normal check
  keeps such a session through an outage for up to 24 hours, but a removal
  must not wait that long. The check time stays 0 until a good answer, and
  an exception in the forced check ends the session.
- **Parallel requests.** A request of a session that comes while a check of
  that session runs waits for that check (one promise for each session in
  the channel object). Thus no request of the session is admitted before
  the check ends.
- **One admission point.** The channel object runs the check once, before
  each route, also `health` and `queue`. `Gate.admit` is the one place that
  admits a console session. It refuses a session whose check is due (check
  time 0, or older than 15 minutes and a one-minute margin) with HTTP 401.
  Thus a route that does not run the check cannot serve the session. A
  per-route check was dropped: a new route could forget it. A test walks
  each route that a console session can reach, and a second test fails when
  the action table gets a console route that the walk does not cover. A
  check is shared only after the token hash is correct, so a request with
  a wrong hash cannot start a check that a correct request then skips.
- **No grace for list sessions.** A table `console_list_sessions` marks
  each session whose last good check (or issue) reported `push`. If GitHub
  gives no answer to the 15-minute check of such a session (an error, a
  timeout or a rate limit), the session ends at once. A person can use up
  the rate limit of their own GitHub account, so a 24-hour grace would let
  a writer that lost access keep the session. `admin` and `maintain`
  sessions keep the 24-hour rule of #154. A check that reports `admin` or
  `maintain` removes the mark; one that reports `push` sets it.
- **Who changes the list.** The broker admin secret or an `admin` token.
  A `channel-admin` can list it but gets HTTP 403 for a change: a
  channel-admin cannot issue the `console` role, so it must not grant it
  through the list.
- **Route.** `GET` and `POST /v1/channels/<owner>/<repo>/login/console`,
  next to `login/config`. The body is `{"login": "...", "allow": bool}`.
- **Audit.** Two new security operations, `console_allow` and
  `console_deny`, in the same transaction as the change. A request that
  changes nothing writes no entry.
- **Limit.** 256 logins for each channel (HTTP 409 `allow_limit`).
- **Refusal text.** A `push` session that the check ends has the reason
  `GitHub permission is push and the login is not on the console
  allow-list`. The old text stays for other permissions.

## Dropped

- **Key by GitHub account id only.** The admin would need the id first.
  The binding at first use gives the same protection after that use.
- **Revoke sessions at once on `deny`.** The broker does not know the
  GitHub permission at that time. A revoke would also end the session of an
  admin. The immediate recheck gives the same result for a writer.
- **The 24-hour grace for list sessions.** It lets a writer that lost
  access keep the session for up to 24 hours when GitHub does not answer.
- **A new column in `console_session_state`.** A new table changes no old
  row and needs no migration.
- **A `reason` field.** The issue did not ask for it. The audit entry has
  the actor and the time.
