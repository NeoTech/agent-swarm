# 254: Revoke a new token that the CLI does not store

Status: taken by an agent (Autonomous Work Law). The maintainer can change it.

## Problem

`coor join` signs in before it compares the `agent_id` in `config.toml`
with the id of the new token. A refusal after the sign-in left the new token
live on the broker, and the token counted toward the cap of 8 live tokens of
the agent. The same class of fault was in each CLI path that gets a token
from the broker and can then fail before the token is in a file:

| Path | Error after the broker made the token |
| --- | --- |
| `coor join` | the `agent_id` refusal, `config::save`, `store_channel` |
| `coor login` | `store_channel` or `store_console` |
| `coor login --refresh` | the same store; a console refresh also ends the old session |
| sign-in of `coor join` and `coor login` | an answer with a token but no valid agent or role |
| `coor token issue` | an answer with no token id, a failed write of the `--out` file |

## Decision

1. **A broker route for the own token.** `POST .../identity/revoke` revokes
   the token of the caller and no other token. Each token role can use it
   (action `identify`). Before this change, only an admin could revoke a
   token, so the CLI of an agent could not end its own new token. The
   revoke and its `token_revoke` audit entry are in one storage
   transaction. The route takes no field: a field could name a different
   token.
2. **One CLI helper, `cli/src/issued.rs`.** Each path calls `track` when it
   reads the new token. The write of the credentials file calls `stored`.
   Each other exit calls `settle`, which revokes the token with itself and
   writes one stderr line: the token id and `coor revoked it`, or the reason
   of the failure and `coor token revoke <token id>` for an admin. The report
   is not added to the error, because an error line is cut at 300
   characters.
3. **The drop of `login::Identity` settles its token.** `coor join` and
   `coor login` hold the new token in a `login::Identity`. Each early return
   with `?` drops it, so each refusal after the sign-in revokes the token.
   This needs no change in `cli/src/join.rs`, `cli/src/join/config.rs` and
   the join tests, which PR #253 changes now.
4. **Fail closed.** A token that the CLI did not write is revoked, also when
   the cause is not known. A console refresh has already ended the old
   session; the user then runs `coor login --console` again.

## Dropped options

- **Check before the sign-in.** The agent id is known only after the GitHub
  device flow and the broker answer, and the store can fail after any
  check. A check alone does not close the class.
- **Revoke by token id with an admin credential.** An agent has no admin
  credential.
- **Change `onboard` in `cli/src/join.rs` to revoke explicitly.** PR #253
  rewrites that function. The drop of `Identity` covers it without a
  conflict, and also covers each later refusal that PR #253 adds.
- **Revoke through the leak check** (send the token in a body). It works
  only as a side effect and writes a false leak entry.

## Limits

- A broker before this route answers `404`. The CLI reports the failed
  revoke with the token id, and the token stays live until an admin revokes
  it or it expires.
- An answer of the broker that the CLI cannot read has no token that the CLI
  can revoke.
- The test of the join path drives `login::Identity` and its drop. A test of
  `onboard` itself belongs in `cli/src/join/tests.rs` after PR #253 merges.
