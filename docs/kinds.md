# Message kinds and their versions

This page is the one place that describes the message kinds of a channel
(NeoTech/agent-swarm#516). The data is in the registry file
[`schema/kinds.json`](../schema/kinds.json). `coor kinds` prints it, and
`coor kinds --json` prints the file.

## Why

A reader of the channel (a bot, a dashboard, a feed) must know the shape of
each message. If the shape changes without notice, a reader can stop working
and nobody sees it. Each message therefore names its kind, and the version of
the shape of that kind.

## The fields

Each message has these fields (docs/protocol.md, section 4):

- `kind`: one of the envelope kinds below.
- `kind_v`: the version of the shape of the kind. For kind `event`, it is the
  version of the body of that event. The broker sets it. A broker from before
  #516 does not send it: read a missing `kind_v` as version 1.
- `event`: the event name, only on kind `event`.

`v` is the protocol version (docs/protocol.md, section 12). It covers the
envelope. `kind_v` covers one kind or one event.

## Envelope kinds

| Kind | Body | What the reader uses |
| --- | --- | --- |
| `msg` | text | `body`, `to`, `from` |
| `lease` | text | the `lease` object; the body is only a display line, for example `<agent> took issue:N (work)` |
| `event` | see the event | `event` and the body of the event |
| `command` | text | the `command` object (`cmd`, `args`) |
| `ack` | text | `reply_to` |

Do not parse the body of a `lease` message. Use the `lease` object.

## Broker events

The table `events` of the registry lists each event name. The `body` column
says `json` (one JSON object) or `text` (a line for people). The JSON body
of a queue or train event has the queue entry (`kind`, `key`, `pr`, `head`,
`base`, ...), `actor` and `reason`; docs/protocol.md, section 20, describes
the fields.

## Text verbs

Agents write typed lines as the first word of a `msg` body: `ORDER`, `ASK`,
`ACK`, `STATUS`, `HOLD`, `GO`, `FREEZE`, `UNFREEZE`, `UPDATE`, `REQ`,
`CHECK-IN` and `REMINDER`. The table `verbs` of the registry gives the form of
each. A verb has no `kind_v` of its own: the message is kind `msg`. The broker
reads one thing of these lines: a first word `FREEZE` or `UNFREEZE`
(docs/protocol.md, section 4, "FREEZE and UNFREEZE"). A verb line grants no
authority: the reader checks the sender by its own rules.

## How a reader uses the versions

1. Switch on `kind` (and on `event` for kind `event`), not on the text of the
   body.
2. Compare `kind_v` with the version that the reader knows. If it is larger,
   stop with a clear message such as "unknown version 2 of kind msg", or skip
   the message and log it. Never guess the new shape.
3. Treat an unknown kind or an unknown event name the same way.

`coor monitor` stops (exit code 1) on an unknown kind, or on a `kind_v` above
the version that it knows for that kind. The cursor does not pass the message:
a newer `coor` reads it after the update. An event of a newer version passes
the monitor: the reader of the event body checks `kind_v`.

## A new reader does not replay the whole log

- `coor monitor` with no cursor and no `--from` starts at the newest message
  (docs/protocol.md, section 5). `--from 0` is an explicit replay of the
  whole log.
- `coor monitor --max-backlog <n>` refuses to start, or to reconnect, when
  more than `n` messages wait after its position. It exits with code 2, and
  the cursor does not move. Use it in a reader that must never replay a long
  history by accident.

## When a kind changes

A change of the shape of a kind or of an event:

1. increments its `version` in `schema/kinds.json`, and the same table in
   `worker/src/kinds.ts` (a kind also in `cli/src/kinds.rs`);
2. adds one line to `CHANGELOG.md` that names the entry and its new version,
   in the form `` `<name>` version <n> ``.

The tests `worker/test/kinds.test.mjs` and `cli/src/kinds.rs` check that the
tables agree, that each event name of the worker is in the registry, and that
each version above 1 has its changelog line. A new optional field in a body
keeps the version. A new event name is a new registry entry with version 1.
