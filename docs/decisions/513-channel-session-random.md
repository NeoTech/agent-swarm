# 513: the channel session id has a random part

Issue: #513 (follow-up of the review of PR #512, issue #480).

## Chosen

The session id of the channel delivery is now the process id of
`coor wrap`, `-` and 16 random lowercase hexadecimal digits (8 bytes from
`getrandom`, already a dependency). The hand-off folder is
`<home>/wrap/channel-<session>/`. `coor channel --session` takes this form,
and still takes the digits-only form of an earlier `coor wrap`.

## Why

The system can give the process id of an ended `coor wrap` to a new one.
With the process id alone, a `coor channel` server of the old session that
still runs finds the folder of the new session by its path, and can write
its cursor and ready mark there. With the random part, the old server polls
its own folder, which `coor wrap` removed, sees that it is gone, and ends.
The new folder gets no file from it.

The issue gives two options. The random part is the smaller change: it
needs no file identity (an inode has no portable form in the standard
library, and AGENTS.md asks for no platform-specific code in core paths),
and it closes the path collision itself, not only the writes after it.

## Dropped

- A check of the identity of `events.jsonl` against the file that the
  server opened at its start: needs a platform identity (inode or file
  index) or a token file, and a check before each write.
- Refusing the digits-only form in `coor channel`: an MCP config of a
  running older `coor wrap` would then fail. The digits-only form only has
  the old risk for that older `coor wrap`.
