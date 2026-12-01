# 155: Audit history for channel admins

- **Status**: proposed (read access and the TUI scope decided by the owner
  side in the review of PR #160)

## Chosen

1. **Storage.** Each entry is written in the transaction of its operation,
   as before. A read never shows an entry older than 30 days. Each write
   deletes expired entries among the 64 oldest rows of each table
   (`json_extract` on `when`).
2. **Two caps.** The security entries (`token_issue`, `token_revoke`,
   `kill_switch`, `token_login`, `console_login`, `profile_set`) go into a
   new table `audit_security` with a cap of 20,000 rows. The other entries
   (commands, console messages, forced releases, aliases) stay in
   `audit_entries` with a cap of 5,000 rows (before: 1,000 for all). Thus a
   coordinator that sends many commands cannot push a token entry out within
   the 30 days. A read merges the two tables by `when`. `CREATE TABLE IF NOT
EXISTS` makes the new table; no row moves, so no migration is needed. Old
   security rows in `audit_entries` stay readable until they expire.
3. **Read access.** `channel-admin` gets the `audit` action for its own
   channel. The readers are: `coordinator`, `admin` and `channel-admin`
   tokens of the channel, and the GitHub console session (role `console`),
   as on main. Reader, sender and worker tokens get HTTP 403. A token of a
   different channel gets HTTP 401.
4. **Filters on the broker.** `since` (an age `30m`/`12h`/`7d` on the broker
   clock, or a UTC time that exists), `agent` and `op`. A time before the 30
   days becomes the start of the 30 days. The Worker sends the object an
   absolute UTC time, so the two sides read the same filter for each age. A
   date that does not exist (`2026-02-31`, `24:00`) is HTTP 400. The agent
   filter matches a whole word of `who` or `target`, and the `token_ids` of
   each kept token of the agent.
5. **Scrubbing.** `scrubTokens` (`worker/src/token_rules.ts`) replaces each
   text of the agent token form or the GitHub token form with `<token>` in
   `who`, `target` and `why` before the entry is stored or written to the
   Worker console. The CLI also scrubs its own credential from each line.
6. **End reason of a token.** `coor token list` rows get `ended`
   (`expired` or `revoked by <actor>`) and `revoke_reason`, read from the
   audit history. The token table does not store the reason, as before.
7. **CLI.** `coor admin audit [--since] [--agent] [--op] [--json]` (and
   `--limit`, `164-audit-followups.md`) with the
   channel token of the settings folder (never the admin secret).
   Tab-separated text by default, JSON lines with `--json`.

## Why

The maintainer could not see why his tokens ended (#155, #154). The
Cloudflare log needs account access and keeps lines for 3 to 7 days only.

## Dropped

- **Read access for the broker admin secret and the web console logins.**
  These credentials apply to each channel of the broker. On a shared broker
  they would give a reach over channels that the audit route did not have
  before. The web console therefore has no Audit view.
- **A web console Audit view for the GitHub console session.** The web
  console page uses Basic-auth logins only, so no credential of the page can
  read the route.
- **A TUI Audit view** in this PR. Follow-up #163.
- **A new `at` column with `ALTER TABLE`**: needs a migration path that the
  local tests cannot prove against Durable Object storage.
- **Storing the revoke reason in the token table**: the reason stays in the
  audit history only (docs/protocol.md, section 13).
- **One cap for all entries**: a high rate of commands could remove the
  token entries inside the 30 days (review of PR #160).
