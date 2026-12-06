# Suspend a console session; do not revoke it on a failed check

Status: proposed - one point waits for the maintainer ("To decide" below).
Issue: #303 (maintainer report, 2026-12-05).

## Problem

The GitHub permission check of [decision 154](154-console-sessions.md)
revoked a console session when the check failed or GitHub did not answer.
The person got no notice and had to sign in again. The maintainer wrote:
the broker must not revoke an admin token unless a revoke command was given.

## Chosen

- **No check revokes.** Each former revoke path of
  `worker/src/console_sessions.ts` now suspends the session:
  - the broker cannot read the sealed GitHub sign-in;
  - GitHub no longer accepts the sign-in, reports no access, or the broker
    has no GitHub OAuth app;
  - GitHub reports a different account;
  - GitHub reports a permission that the console rule does not admit;
  - GitHub does not answer for a session that only the allow-list admits,
    or for a forced check after `deny`;
  - no good check for 24 hours;
  - an exception in a fail-closed check.
- **A suspended session is served nothing.** The Gate refuses each request
  with `403 session_suspended` and `session suspended: <reason>. <what to
  do>`, before any route runs. This keeps the protection of #121 and #154:
  a session does not outlive an unconfirmed permission. The one exception:
  a suspended session can revoke itself (`POST .../identity/revoke`). That
  only lowers access, and the holder can free its place in the token limit.
- **Resume.** A suspended session checks GitHub again at its next request,
  at most once each minute (not each 15 minutes), so it resumes soon after
  GitHub confirms the access. A good check deletes the suspension.
- **Audit.** `console_suspend` (one entry for each new reason, so a long
  outage does not fill the history) and `console_resume`, by
  `broker (GitHub permission check)`, in the same transaction as the change.
  Both are security entries with their own cap.
- **Notice.** `coor console` shows the broker text in its status line at
  once and stays open. A suspension at start prints the text and stops; the
  session stays. `coor token list --console` shows `console.suspended`.
- **Storage.** A new table `console_suspended`, not a new column: an
  existing Durable Object needs no migration.
- **Refresh.** `coor login --console --refresh` still revokes the old
  session after the new one is issued. It is an explicit action of the same
  person: the request carries the old coor token and a new GitHub grant of
  the same account. It now writes a `token_revoke` audit entry with the
  reason `replaced by a new sign-in of the same account` (before, it wrote
  none).

## To decide (maintainer)

1. **A confirmed loss of access also only suspends.** GitHub answers "no
   access", "permission too low" or "different account": the session is
   suspended, not revoked, as the report asks. The protection stays because
   nothing is served. The cost: the token stays live until the 30-day idle
   limit or a revoke command. If the maintainer wants a revoke for a
   confirmed loss, it is one line in `check`.
2. **Suspended sessions count against the limit of 8 live tokens for each
   agent.** Before, the check revoked them and freed a place. A plain
   `coor login --console` (no `--refresh`) adds a session. The hint of the
   suspension says `--refresh`, which replaces the session. The holder can
   revoke the suspended session with its token, and an admin can also revoke.
3. **Two revokes without a revoke command stay.** The leak check
   (`worker/src/gate.ts`, actor `broker (leak check)`) revokes a token that
   it sees in a request: that is a credential leak, and a suspension would
   not help. It is not a permission check and is out of the scope of #303.
   The refresh (`worker/src/login_desk.ts`) revokes the old session of the
   same account after it issues the new one: see "Refresh" above.

The maintainer answers 1 and 3 on #303 (an `ASK:` comment) before the merge.

## Costs

- **A suspended session stays live.** It is not revoked, so the token stays
  `live` until a revoke command or the 30-day idle limit. A refused request
  does not move the last-use time, so a session that stays suspended ends
  30 days after its last served request.
- **It counts against the token limit.** A suspended session is one of the
  8 live tokens of its agent (`worker/src/token_table.ts`). When the limit is
  full, the `409 token_limit` text says that a suspended console session
  counts and that a token can revoke itself or an admin can revoke it. The
  suspension hint says `coor login --console --refresh`, which replaces the
  session and does not add one.
- **Suspension rows stay until the next prune.** A row in
  `console_suspended` of a token that the token table no longer keeps is
  deleted only when a new session starts, as for `console_session_state`.
  The token check comes first and the token list filters revoked tokens, so
  this is storage only.

## Dropped

- Revoke on a confirmed loss and suspend only on "no answer": the report
  asks for no revoke without a command.
- Keep the 15-minute interval for a suspended session: the person would
  wait up to 15 minutes after the access comes back.
- A new column in `console_session_state`: it needs a schema change of a
  live table.
