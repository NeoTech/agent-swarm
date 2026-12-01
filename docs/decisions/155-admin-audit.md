# 155: Audit history for channel admins

- **Status**: proposed

## Chosen

1. **Storage.** Keep the existing `audit_entries` table of the channel
   object. Each entry is written in the transaction of its operation, as
   before. The row cap goes from 1,000 to 5,000, because console messages
   also make entries and can push token entries out. A read never shows an
   entry older than 30 days. Each write deletes expired entries among the
   64 oldest rows (`json_extract` on `when`), so no schema change and no
   migration is needed. Old rows stay and follow the same rules.
2. **Read access.** `channel-admin` gets the `audit` action. The broker
   admin secret can read the audit route too (before, only the token
   routes). A full-details web console login can read it; a view-only login
   cannot. Reader, sender and worker tokens stay refused (HTTP 403). A token
   of another channel gets HTTP 401, as on each route.
3. **Filters on the broker.** `since` (an age `30m`/`12h`/`7d` on the broker
   clock, or a UTC time), `agent` and `op`. A different or repeated
   parameter is HTTP 400. The agent filter matches a whole word of `who` or
   `target`, and also the `token_ids` of each kept token of the agent, so a
   revoke by token id is found by agent name.
4. **Scrubbing.** `scrubTokens` (`worker/src/token_rules.ts`) replaces each
   text of the agent token form or the GitHub token form with `<token>` in
   `who`, `target` and `why` before the entry is stored or written to the
   Worker console. The existing input checks that refuse a reason with a
   token stay. The CLI also scrubs its own credential from each line.
5. **End reason of a token.** `coor token list` rows get `ended`
   (`expired` or `revoked by <actor>`) and `revoke_reason`, read from the
   audit history. The token table does not store the reason, as before.
6. **CLI.** `coor admin audit [--since] [--agent] [--op] [--json]` with the
   credential of `coor token` (admin secret or channel token). Tab-separated
   text by default, JSON lines with `--json`.
7. **Web console.** A new Audit section in its own file
   (`worker/src/web_console_audit.ts`), for full-details sessions only.

## Why

The maintainer could not see why his tokens ended (#155, #154). The
Cloudflare log needs account access and keeps lines for 3 to 7 days only.

## Dropped

- A new `at` column with `ALTER TABLE`: needs a migration path that the
  local tests cannot prove against Durable Object storage.
- Storing the revoke reason in the token table: the reason stays in the
  audit history only (docs/protocol.md, section 13).
- A TUI Audit view: the TUI model and view files are near the 400-line
  limit and need a new mode, keys and fetch loop. `coor admin audit` covers
  the need. A follow-up can add it.
