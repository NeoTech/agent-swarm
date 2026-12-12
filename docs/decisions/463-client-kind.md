# 463: the client kind of a stream

Status: taken alone by an agent (Autonomous Work Law). Issue #463. The
issue gives a proposal that "the builder can change" and asks for this
record.

## Choice

- **Wire form.** The stream request has one header,
  `X-Coor-Client-Kind`, with exactly one of three forms: `monitor`,
  `agent-run`, or `wrap; tool=<name>; nudges=<on|off>`. `<name>` is a
  profile name of 1 to 32 characters (`a-z 0-9` first, then
  `a-z 0-9 . _ -`) or `none`. The stream route takes no query parameter
  (the Worker refuses one), so the value cannot go in the URL.
- **Edge check.** The Worker reads the header with one exact pattern and
  the token check of `holdsToken`. It forwards only the canonical form to
  the channel object. The object checks it again and keeps it in the
  WebSocket attachment, next to the connection time.
- **A bad value gives null, not a refusal.** The value is display only.
  A newer CLI with a fourth kind must not lose its stream on an older
  broker. A refusal would break the monitor for a display field.
- **Presence fields.** Each stream has `client_kind` (string or null) and
  `wrap` (`{tool, nudges}` for a wrap stream, else null). Both fields are
  always there, as `host` is.
- **Console snapshot.** Each agent has `clients`: one
  `{kind, tool, nudges}` for each live stream, in a fixed order. The
  console is per agent, and an agent can have two streams (for example a
  wrap and a plain monitor).
- **Labels.** One rule in both consoles and `coor who`: `monitor`,
  `agent-run`, `wrap (<tool or "no tool">, nudges on|off)`, `unknown`.
  The shared cases are in `schema/console-view-cases.json` (`clients`).
- **`coor who`.** A `CLIENT` column after `STREAMS`. No client value is
  bad data: a kind that the CLI does not know shows `unknown`, and a tool
  name that does not have the profile name form shows `other`. So the
  terminal never gets a raw tool name.
- **Nudges.** `coor wrap` sends `nudges=on` only when `nudge = true` and
  a tool profile is found: with no profile it types nothing.
- **A profile name with another form** (for example `Codex` from a
  `[wrap.tool.Codex]` table) is sent as `other`. The label is not the
  place to show free text of a settings file.
- **`coor send --direct`.** After the send, the CLI reads presence. With
  no `wrap` stream of the receiver that has a tool profile and is not
  stale, it prints one note on stderr. A wrap with no profile types
  nothing, and a stale stream can be dead. A failed
  presence read is also a note. The exit code does not change.
- **Feature name** `client-kind` in `/health`, with the presence route as
  its probe.

## Why

- A header is the one place in the stream request for a value that is not
  a credential. `User-Agent` already carries the version.
- The issue says that the value grants no authority. No rule of the
  broker reads `client` of the stream state.

## Dropped

- A field in the `subscribe` frame. The kind would be unknown between the
  upgrade and the subscribe, and a presence read in that time would show
  `unknown` for a new stream.
- A refusal (HTTP 400) for a bad value. See above.
- The `direct_from` list in the header. The issue says that it stays in
  the folder of the receiver.
- A kind per agent in a table, as `client_versions`. One agent can run a
  wrap and a monitor at the same time, so the kind belongs to the stream.

## Deploy

The broker changes. As issue #463 says, mkinney deploys it before the
clients. An older broker ignores the header, and an older client sends
none; both show `unknown`.
