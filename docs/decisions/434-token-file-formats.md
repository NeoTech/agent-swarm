# The two formats of `--token-file`

Status: proposed. Decided by the worker of #434. The maintainer can change it.

## Problem

`coor login` writes its token into the `[tokens]` table of `credentials`, with
the channel as the key. `coor agent init --token-file` (#378) read only the
`token = "..."` line of `coor token issue --out`. It refused a login file.

## Chosen

- **Read both formats.** The issue permits this or a better error. The order
  is the same as for the `credentials` file of each coor command: the entry of
  the channel, else the `token` line. The same function selects the token
  (`credentials::agent_token`), so the two cannot become different.
- **The channel** of `coor agent init` is the channel of the agent
  (`--channel`, or the settings). `coor job run` uses the same reader, with
  the channel of its starter.
- **The error is better too.** A file with no token for the channel gives an
  error that names the channel and the commands that write each format. It
  shows no part of the file.
- The checks of #378 stay: a regular file, mode 600, at most 16 KiB, and the
  broker check before `init` writes a file.

## Dropped

- **Use the one entry of a table that has a different channel.** The token is
  for a different channel. The broker refuses it, and the error is less clear.
- **Read `[console_tokens]` or `admin_secret`.** They are not agent tokens.
- **Remove the token from the old file.** `--token-file` only reads. The docs
  tell the person to stop the old session first.
