# Agent messages that ring the console bell

Status: decided by a contributor (Contributor Trust). The maintainer can
change it.

## Choice

Add the optional client field `notify` to a text message. `coor send
--notify` sets `notify: true`. The web console bell counts such a message
as a person message, with the same address rule: to `all` or to the viewer.

- `notify` is a boolean on `kind: "msg"` only. `notify` on `command` or
  `ack`, or a value that is not a boolean, gives HTTP 400.
- The broker keeps only `notify: true`. `notify: false` gives a message
  without the field. Thus a stored message has one form for "plain".
- The roles `worker`, `coordinator` and `admin` can set it. This is the new
  action `notify` in the role table (`docs/permissions.md`, row 15). Each
  other role gets HTTP 403 and the broker stores nothing. A `console` login
  cannot set it: its text messages already ring the bell.
- The field is in the existing log metadata column, as `human` is. Backup
  restore accepts it, and refuses a stored value other than `true`.
- The CLI sends the field only when the flag is set. The private outbox keeps
  the flag, so `coor send --flush` and the monitor retry send it again. An
  outbox entry of an older CLI has no field and reads as a plain message.
- The CLI compares the flag in the stored answer. A retry key of a plain
  message, used again with `--notify`, is "a different message" (exit 2).

## Reason

The issue asks for a way for an agent to send a message that a person must
see, and for a role limit so that a low role cannot flood a bell. The
`worker` limit matches the issue. A `sender` token is often a status script:
it must not ring a bell on each post.

A separate field keeps the meaning of `human` ("a person wrote this text").
A release note from an agent is not person text.

## Options dropped

- Use `human: true` for agent notices. It would say that a person wrote the
  text, which is false. The broker still accepts `human` from each role that
  can send, as before, for backward compatibility. A change of that rule
  would break current agents. A later issue can limit it.
- Accept `notify` on `command`. A command already goes to the agents. The
  issue asks for `msg` only.
- Let `sender` set it with a rate limit. That needs a new limit. The role
  rule is simpler and the issue proposes it.

## Compatibility

- An older client never sends the field. Its messages stay plain.
- A stored message without the field is plain. Readers ignore an unknown
  field (`docs/protocol.md`, section 4), so an older CLI reads a message
  with `notify` without error.
- An older broker refuses the field as unknown (HTTP 400). Update the broker
  before agents use `--notify`. A plain `coor send` sends no new field, so
  it works with each broker.
- Downgrade: an older CLI cannot read a pending `--notify` outbox entry
  (the entry has an unknown field). It stops with "invalid outbox entry"
  and keeps the file. Flush the outbox before a downgrade. No message is
  lost or duplicated.

## Open point

`human: true` still rings the bell for each role that can send, also
`sender`. A role limit on `human` would break current agents. Issue #232
tracks it. Closed by `docs/decisions/232-human-bell.md`: the bell ignores
the flag alone.

## Validation

Local Miniflare broker tests, an isolated browser model for the bell, local
SQLite for backup, and the CLI mock broker. No real account or token.
