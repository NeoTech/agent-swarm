# Console allow-list for write collaborators

Status: proposed - the broker owner asked to do the work on 2026-12-02
(decision comment on #121). The maintainer can still refuse it on the PR.
The issue gave the commands and the rule. The agent chose the means below.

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
  an admin keeps the session and a writer loses it before that request is
  answered. The issue asked for "at the next refresh"; this is earlier.
  If GitHub does not answer this forced check, the session ends: a normal
  check keeps a session through an outage for up to 24 hours, but a
  removal must not wait that long.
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
- **A `reason` field.** The issue did not ask for it. The audit entry has
  the actor and the time.
